use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use tempfile::tempdir;

use twilight_media::cue::CueRange;
use twilight_media::duplicates::{
    DuplicateCandidate, DuplicateDetectionOptions, DuplicateEvidenceKind, detect_duplicates,
};
use twilight_media::playlists::{
    PlaylistExportFormat, PlaylistExportOptions, PlaylistExportTrack, decode_playlist_bytes,
    export_playlist, parse_external_playlist_bytes, portable_or_relative_path,
    sanitize_playlist_filename,
};
use twilight_media::tag_writer::{
    ReplayGainTagWriteInput, ReplayGainTagWriteItem, TagFieldUpdate, TagOperationStatus,
    TagWriteEntryStatus, TagWriteInput, TagWriteItem, TagWriteJournal, TagWriteJournalEntry,
    TagWriteJournalState, clear_tag_backup, clear_tag_write_journal, read_tag_write_journal,
    recover_interrupted_tag_writes, restore_last_batch_from_journal, restore_tags_from_backup,
    tag_backup_path, tag_journal_path, validate_replaygain_tag_write_input,
    write_replaygain_tags_batch_with_rollback, write_tags_batch_with_rollback, write_tags_direct,
};
use twilight_media::tags::read_audio_metadata;

/// Builds a minimal valid FLAC container (silent metadata header + dummy sync marker).
fn build_minimal_flac_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    out.push(0x80); // last metadata block, type 0 (STREAMINFO)
    out.extend_from_slice(&[0x00, 0x00, 0x22]); // length 34
    let mut streaminfo = [0u8; 34];
    streaminfo[0..2].copy_from_slice(&4096u16.to_be_bytes());
    streaminfo[2..4].copy_from_slice(&4096u16.to_be_bytes());
    let sr_ch_bps: u32 = (44_100u32 << 12) | ((2 - 1) << 9) | ((16 - 1) << 4);
    streaminfo[10..14].copy_from_slice(&sr_ch_bps.to_be_bytes());
    out.extend_from_slice(&streaminfo);
    out.extend_from_slice(&[0xFF, 0xF8, 0x00, 0x00]);
    out
}

/// Builds a strictly SILENT (zero-filled) PCM RIFF WAV with optional LIST/INFO subchunks.
fn build_silent_wav_bytes(info_subchunks: &[(&[u8; 4], &[u8])]) -> (Vec<u8>, Vec<u8>) {
    let mut fmt_body = Vec::new();
    fmt_body.extend_from_slice(&1u16.to_le_bytes()); // PCM
    fmt_body.extend_from_slice(&2u16.to_le_bytes()); // 2 channels
    fmt_body.extend_from_slice(&44_100u32.to_le_bytes()); // 44.1 kHz
    fmt_body.extend_from_slice(&(44_100u32 * 4).to_le_bytes()); // byte rate
    fmt_body.extend_from_slice(&4u16.to_le_bytes()); // block align
    fmt_body.extend_from_slice(&16u16.to_le_bytes()); // 16-bit

    // 0.5 seconds of strictly zero-filled silent PCM frames.
    let silent_pcm = vec![0u8; 22_050 * 4];

    let mut chunks = Vec::new();
    chunks.extend_from_slice(b"WAVE");
    chunks.extend_from_slice(b"fmt ");
    chunks.extend_from_slice(&(fmt_body.len() as u32).to_le_bytes());
    chunks.extend_from_slice(&fmt_body);

    if !info_subchunks.is_empty() {
        let mut info_body = Vec::from(&b"INFO"[..]);
        for (id, payload) in info_subchunks {
            info_body.extend_from_slice(*id);
            info_body.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            info_body.extend_from_slice(payload);
            if payload.len() % 2 == 1 {
                info_body.push(0);
            }
        }
        chunks.extend_from_slice(b"LIST");
        chunks.extend_from_slice(&(info_body.len() as u32).to_le_bytes());
        chunks.extend_from_slice(&info_body);
    }

    chunks.extend_from_slice(b"data");
    chunks.extend_from_slice(&(silent_pcm.len() as u32).to_le_bytes());
    chunks.extend_from_slice(&silent_pcm);

    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    out.extend_from_slice(&chunks);
    (out, silent_pcm)
}

/// Extracts the raw `data` chunk payload from a RIFF/WAVE buffer to verify audio frame integrity.
fn extract_wav_data_chunk(wav_bytes: &[u8]) -> Option<&[u8]> {
    if wav_bytes.len() < 12 || &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    while pos + 8 <= wav_bytes.len() {
        let id = &wav_bytes[pos..pos + 4];
        let len = u32::from_le_bytes([
            wav_bytes[pos + 4],
            wav_bytes[pos + 5],
            wav_bytes[pos + 6],
            wav_bytes[pos + 7],
        ]) as usize;
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end > wav_bytes.len() {
            return None;
        }
        if id == b"data" {
            return Some(&wav_bytes[data_start..data_end]);
        }
        pos = data_end + (len % 2);
    }
    None
}

fn build_minimal_mp3_bytes() -> Vec<u8> {
    let mut out = Vec::with_capacity(417 * 4);
    for _ in 0..4 {
        let mut frame = [0u8; 417];
        frame[0] = 0xFF;
        frame[1] = 0xFB;
        frame[2] = 0x90;
        frame[3] = 0x00;
        out.extend_from_slice(&frame);
    }
    out
}

#[test]
fn replaygain_and_r128_tags_write_readback_and_clear_on_flac_wav_and_mp3() {
    let dir = tempdir().unwrap();
    let backup_root = dir.path().join("rg-backups");

    // 1. FLAC: ReplayGain + R128 write, readback, and clear
    let flac_path = dir.path().join("track.flac");
    fs::write(&flac_path, build_minimal_flac_bytes()).unwrap();

    let rg_flac = ReplayGainTagWriteInput {
        replaygain_track_gain: TagFieldUpdate::Set("-6.42 dB".into()),
        replaygain_track_peak: TagFieldUpdate::Set("0.891251".into()),
        replaygain_album_gain: TagFieldUpdate::Set("-7.10 dB".into()),
        replaygain_album_peak: TagFieldUpdate::Set("0.954993".into()),
        r128_track_gain: TagFieldUpdate::Set("-1643".into()),
        r128_album_gain: TagFieldUpdate::Set("-1818".into()),
    };
    assert!(rg_flac.has_any_update());
    assert!(!ReplayGainTagWriteInput::default().has_any_update());

    let batch = write_replaygain_tags_batch_with_rollback(
        &backup_root,
        &[ReplayGainTagWriteItem {
            file_path: flac_path.clone(),
            tags: rg_flac,
        }],
    )
    .unwrap();
    assert!(!batch.rolled_back);
    assert_eq!(batch.state, TagWriteJournalState::Completed);
    assert_eq!(batch.results[0].status, TagOperationStatus::Success);

    let meta = read_audio_metadata(&flac_path, false).unwrap();
    assert_eq!(meta.replay_gain.replay_gain_track_gain_db, Some(-6.42));
    assert_eq!(meta.replay_gain.replay_gain_track_peak, Some(0.891251));
    assert_eq!(meta.replay_gain.replay_gain_album_gain_db, Some(-7.1));
    assert_eq!(meta.replay_gain.replay_gain_album_peak, Some(0.954993));
    assert_eq!(meta.replay_gain.r128_track_gain_db, Some(-6.42));
    assert_eq!(meta.replay_gain.r128_album_gain_db, Some(-7.1));

    // Clear all ReplayGain & R128 tags on FLAC
    let clear_batch = write_replaygain_tags_batch_with_rollback(
        &backup_root,
        &[ReplayGainTagWriteItem {
            file_path: flac_path.clone(),
            tags: ReplayGainTagWriteInput {
                replaygain_track_gain: TagFieldUpdate::Clear,
                replaygain_track_peak: TagFieldUpdate::Clear,
                replaygain_album_gain: TagFieldUpdate::Clear,
                replaygain_album_peak: TagFieldUpdate::Clear,
                r128_track_gain: TagFieldUpdate::Clear,
                r128_album_gain: TagFieldUpdate::Clear,
            },
        }],
    )
    .unwrap();
    assert!(!clear_batch.rolled_back);

    let cleared = read_audio_metadata(&flac_path, false).unwrap();
    assert_eq!(cleared.replay_gain.replay_gain_track_gain_db, None);
    assert_eq!(cleared.replay_gain.replay_gain_track_peak, None);
    assert_eq!(cleared.replay_gain.replay_gain_album_gain_db, None);
    assert_eq!(cleared.replay_gain.replay_gain_album_peak, None);
    assert_eq!(cleared.replay_gain.r128_track_gain_db, None);
    assert_eq!(cleared.replay_gain.r128_album_gain_db, None);

    // 2. Silent WAV: write ReplayGain via ID3v2 chunk, verify audio frames intact, readback & clear
    let wav_path = dir.path().join("silent.wav");
    let (wav_bytes, expected_pcm) =
        build_silent_wav_bytes(&[(b"INAM", b"Silent Piece"), (b"IART", b"Test Artist")]);
    fs::write(&wav_path, &wav_bytes).unwrap();

    let wav_batch = write_replaygain_tags_batch_with_rollback(
        &backup_root,
        &[ReplayGainTagWriteItem {
            file_path: wav_path.clone(),
            tags: ReplayGainTagWriteInput {
                replaygain_track_gain: TagFieldUpdate::Set("-4.25 dB".into()),
                replaygain_track_peak: TagFieldUpdate::Set("0.707946".into()),
                replaygain_album_gain: TagFieldUpdate::Set("-5.00 dB".into()),
                replaygain_album_peak: TagFieldUpdate::Set("0.891251".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert!(!wav_batch.rolled_back);

    let wav_meta = read_audio_metadata(&wav_path, false).unwrap();
    assert_eq!(wav_meta.title, "Silent Piece");
    assert_eq!(wav_meta.artist, "Test Artist");
    assert_eq!(wav_meta.sample_rate, Some(44_100));
    assert_eq!(wav_meta.bit_depth, Some(16));
    assert_eq!(wav_meta.replay_gain.replay_gain_track_gain_db, Some(-4.25));
    assert_eq!(wav_meta.replay_gain.replay_gain_track_peak, Some(0.707946));
    assert_eq!(wav_meta.replay_gain.replay_gain_album_gain_db, Some(-5.0));
    assert_eq!(wav_meta.replay_gain.replay_gain_album_peak, Some(0.891251));

    let after_wav_bytes = fs::read(&wav_path).unwrap();
    let after_pcm = extract_wav_data_chunk(&after_wav_bytes).expect("WAV data chunk preserved");
    assert_eq!(after_pcm, expected_pcm.as_slice());

    // Clear WAV ReplayGain tags
    write_replaygain_tags_batch_with_rollback(
        &backup_root,
        &[ReplayGainTagWriteItem {
            file_path: wav_path.clone(),
            tags: ReplayGainTagWriteInput {
                replaygain_track_gain: TagFieldUpdate::Clear,
                replaygain_track_peak: TagFieldUpdate::Clear,
                replaygain_album_gain: TagFieldUpdate::Clear,
                replaygain_album_peak: TagFieldUpdate::Clear,
                ..Default::default()
            },
        }],
    )
    .unwrap();
    let wav_cleared = read_audio_metadata(&wav_path, false).unwrap();
    assert_eq!(wav_cleared.replay_gain.replay_gain_track_gain_db, None);
    assert_eq!(wav_cleared.replay_gain.replay_gain_track_peak, None);
    assert_eq!(wav_cleared.replay_gain.replay_gain_album_gain_db, None);
    assert_eq!(wav_cleared.replay_gain.replay_gain_album_peak, None);
    assert_eq!(
        extract_wav_data_chunk(&fs::read(&wav_path).unwrap()).unwrap(),
        expected_pcm.as_slice()
    );

    // 3. MP3: ReplayGain write + readback
    let mp3_path = dir.path().join("track.mp3");
    fs::write(&mp3_path, build_minimal_mp3_bytes()).unwrap();
    write_replaygain_tags_batch_with_rollback(
        &backup_root,
        &[ReplayGainTagWriteItem {
            file_path: mp3_path.clone(),
            tags: ReplayGainTagWriteInput {
                replaygain_track_gain: TagFieldUpdate::Set("+1.25 dB".into()),
                replaygain_track_peak: TagFieldUpdate::Set("0.501187".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    let mp3_meta = read_audio_metadata(&mp3_path, false).unwrap();
    assert_eq!(mp3_meta.replay_gain.replay_gain_track_gain_db, Some(1.25));
    assert_eq!(mp3_meta.replay_gain.replay_gain_track_peak, Some(0.501187));

    // 4. Validation rejects NaN, Inf, out-of-range, NUL, and malformed R128 Q7.8
    assert!(
        validate_replaygain_tag_write_input(&ReplayGainTagWriteInput {
            replaygain_track_gain: TagFieldUpdate::Set("NaN dB".into()),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        validate_replaygain_tag_write_input(&ReplayGainTagWriteInput {
            replaygain_album_gain: TagFieldUpdate::Set("-inf dB".into()),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        validate_replaygain_tag_write_input(&ReplayGainTagWriteInput {
            replaygain_track_gain: TagFieldUpdate::Set("-500 dB".into()),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        validate_replaygain_tag_write_input(&ReplayGainTagWriteInput {
            replaygain_track_peak: TagFieldUpdate::Set("-0.1".into()),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        validate_replaygain_tag_write_input(&ReplayGainTagWriteInput {
            r128_track_gain: TagFieldUpdate::Set("99999".into()),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        validate_replaygain_tag_write_input(&ReplayGainTagWriteInput {
            replaygain_track_gain: TagFieldUpdate::Set("-3.0\0dB".into()),
            ..Default::default()
        })
        .is_err()
    );

    // Serde defaults missing ReplayGain fields cleanly to Keep
    let deserialized: ReplayGainTagWriteInput = serde_json::from_str("{}").unwrap();
    assert_eq!(deserialized, ReplayGainTagWriteInput::default());
}

#[test]
fn journal_summary_restore_last_batch_and_clear_lifecycle() {
    let dir = tempdir().unwrap();
    let backup_root = dir.path().join("journal-backups");

    // Empty backup root reports None
    assert!(read_tag_write_journal(&backup_root).unwrap().is_none());
    assert!(
        restore_last_batch_from_journal(&backup_root)
            .unwrap()
            .is_empty()
    );

    let f1 = dir.path().join("a.flac");
    let f2 = dir.path().join("b.wav");
    fs::write(&f1, build_minimal_flac_bytes()).unwrap();
    let (wav_bytes, _) = build_silent_wav_bytes(&[(b"INAM", b"Original Wav")]);
    fs::write(&f2, &wav_bytes).unwrap();

    write_tags_direct(
        &f1,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Original Flac".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let orig_f1 = fs::read(&f1).unwrap();
    let orig_f2 = fs::read(&f2).unwrap();

    // 1. Batch write completes cleanly
    let batch = write_tags_batch_with_rollback(
        &backup_root,
        &[
            TagWriteItem {
                file_path: f1.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Edited Flac".into()),
                    ..Default::default()
                },
            },
            TagWriteItem {
                file_path: f2.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Edited Wav".into()),
                    ..Default::default()
                },
            },
        ],
    )
    .unwrap();
    assert!(!batch.rolled_back);

    // CRITICAL compatibility: recover_interrupted_tag_writes returns None after clean completion
    assert!(
        recover_interrupted_tag_writes(&backup_root)
            .unwrap()
            .is_none()
    );

    // read_tag_write_journal reports completed batch with backups available
    let summary = read_tag_write_journal(&backup_root)
        .unwrap()
        .expect("completed journal summary present");
    assert_eq!(summary.batch_id, batch.batch_id);
    assert_eq!(summary.state, TagWriteJournalState::Completed);
    assert!(!summary.interrupted);
    assert!(summary.started_at_ms > 0);
    assert!(summary.completed_at_ms.is_some());
    assert_eq!(summary.entry_count, 2);
    assert_eq!(summary.written_paths, vec![f1.clone(), f2.clone()]);
    assert!(summary.backup_available);

    // 2. Restore last batch restores both files byte-for-byte and clears journal
    let restored = restore_last_batch_from_journal(&backup_root).unwrap();
    assert_eq!(restored.len(), 2);
    assert!(
        restored
            .iter()
            .all(|r| r.status == TagOperationStatus::RolledBack)
    );
    assert_eq!(fs::read(&f1).unwrap(), orig_f1);
    assert_eq!(fs::read(&f2).unwrap(), orig_f2);
    assert_eq!(
        read_audio_metadata(&f1, false).unwrap().title,
        "Original Flac"
    );
    assert_eq!(
        read_audio_metadata(&f2, false).unwrap().title,
        "Original Wav"
    );
    assert!(read_tag_write_journal(&backup_root).unwrap().is_none());

    // 3. Clearing individual backup via clear_tag_backup cleans completed journal when last .bak is removed
    write_replaygain_tags_batch_with_rollback(
        &backup_root,
        &[ReplayGainTagWriteItem {
            file_path: f1.clone(),
            tags: ReplayGainTagWriteInput {
                replaygain_track_gain: TagFieldUpdate::Set("-3.50 dB".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert!(read_tag_write_journal(&backup_root).unwrap().is_some());
    clear_tag_backup(&backup_root, &f1).unwrap();
    assert!(!tag_backup_path(&backup_root, &f1).exists());
    assert!(read_tag_write_journal(&backup_root).unwrap().is_none());

    // 4. clear_tag_write_journal clears journal + all backups in one call
    write_tags_batch_with_rollback(
        &backup_root,
        &[TagWriteItem {
            file_path: f1.clone(),
            tags: TagWriteInput {
                title: TagFieldUpdate::Set("Another Edit".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert!(tag_backup_path(&backup_root, &f1).exists());
    clear_tag_write_journal(&backup_root).unwrap();
    assert!(!tag_backup_path(&backup_root, &f1).exists());
    assert!(read_tag_write_journal(&backup_root).unwrap().is_none());

    // 5. Interrupted journal surfaces interrupted == true and blocks restore_last_batch/clear
    let bak_f1 = tag_backup_path(&backup_root, &f1);
    fs::write(&bak_f1, &orig_f1).unwrap();
    let crash_journal = TagWriteJournal {
        version: 2,
        batch_id: "interrupted-test".into(),
        state: TagWriteJournalState::Writing,
        created_at: "2026-11-22T18:00:00Z".into(),
        updated_at: "2026-11-22T18:00:01Z".into(),
        entries: vec![TagWriteJournalEntry {
            file_path: f1.to_string_lossy().to_string(),
            backup_path: bak_f1.to_string_lossy().to_string(),
            status: TagWriteEntryStatus::Written,
            error: None,
        }],
    };
    fs::write(
        tag_journal_path(&backup_root),
        serde_json::to_string(&crash_journal).unwrap(),
    )
    .unwrap();

    let interrupted_summary = read_tag_write_journal(&backup_root).unwrap().unwrap();
    assert!(interrupted_summary.interrupted);
    assert!(interrupted_summary.completed_at_ms.is_none());
    assert!(interrupted_summary.backup_available);
    assert!(restore_last_batch_from_journal(&backup_root).is_err());
    assert!(clear_tag_write_journal(&backup_root).is_err());

    let recovered = recover_interrupted_tag_writes(&backup_root)
        .unwrap()
        .unwrap();
    assert!(recovered.rolled_back);
    assert_eq!(fs::read(&f1).unwrap(), orig_f1);
}

#[test]
fn missing_file_aborts_upfront_without_partial_writes() {
    let dir = tempdir().unwrap();
    let backup_root = dir.path().join("upfront-backups");
    let valid = dir.path().join("valid.flac");
    let missing = dir.path().join("missing.flac");

    fs::write(&valid, build_minimal_flac_bytes()).unwrap();
    let orig_bytes = fs::read(&valid).unwrap();

    let err = write_tags_batch_with_rollback(
        &backup_root,
        &[
            TagWriteItem {
                file_path: valid.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Should Never Write".into()),
                    ..Default::default()
                },
            },
            TagWriteItem {
                file_path: missing.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Missing".into()),
                    ..Default::default()
                },
            },
        ],
    );
    assert!(err.is_err());
    assert_eq!(fs::read(&valid).unwrap(), orig_bytes);
    assert!(read_tag_write_journal(&backup_root).unwrap().is_none());

    // ReplayGain batch also aborts upfront with zero partial writes
    let rg_err = write_replaygain_tags_batch_with_rollback(
        &backup_root,
        &[
            ReplayGainTagWriteItem {
                file_path: valid.clone(),
                tags: ReplayGainTagWriteInput {
                    replaygain_track_gain: TagFieldUpdate::Set("-2.00 dB".into()),
                    ..Default::default()
                },
            },
            ReplayGainTagWriteItem {
                file_path: missing,
                tags: ReplayGainTagWriteInput {
                    replaygain_track_gain: TagFieldUpdate::Set("-2.00 dB".into()),
                    ..Default::default()
                },
            },
        ],
    );
    assert!(rg_err.is_err());
    assert_eq!(fs::read(&valid).unwrap(), orig_bytes);
}

#[test]
fn readonly_file_fails_cleanly_and_rolls_back_earlier_written_file() {
    let dir = tempdir().unwrap();
    let backup_root = dir.path().join("ro-backups");
    let writable = dir.path().join("writable.flac");
    let readonly = dir.path().join("readonly.wav");

    fs::write(&writable, build_minimal_flac_bytes()).unwrap();
    let (wav_bytes, _) = build_silent_wav_bytes(&[(b"INAM", b"Locked Wav")]);
    fs::write(&readonly, &wav_bytes).unwrap();

    write_tags_direct(
        &writable,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Before Batch".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let writable_orig = fs::read(&writable).unwrap();
    let readonly_orig = fs::read(&readonly).unwrap();

    // Mark second file read-only (save original permissions for clean restore)
    let original_perms = fs::metadata(&readonly).unwrap().permissions();
    let mut ro_perms = original_perms.clone();
    ro_perms.set_readonly(true);
    fs::set_permissions(&readonly, ro_perms).unwrap();

    let res = write_tags_batch_with_rollback(
        &backup_root,
        &[
            TagWriteItem {
                file_path: writable.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Must Roll Back".into()),
                    ..Default::default()
                },
            },
            TagWriteItem {
                file_path: readonly.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Cannot Write".into()),
                    ..Default::default()
                },
            },
        ],
    );

    // Always restore original permissions before assertions/cleanup so TempDir drops cleanly on Windows
    fs::set_permissions(&readonly, original_perms).unwrap();

    let batch = res.expect("read-only failure returns structured rolled-back batch");
    assert!(batch.rolled_back);
    assert_eq!(batch.state, TagWriteJournalState::RolledBack);
    assert_eq!(batch.results.len(), 2);
    assert_eq!(batch.results[0].status, TagOperationStatus::RolledBack);
    assert_eq!(batch.results[1].status, TagOperationStatus::Failed);
    assert!(
        batch.results[1]
            .message
            .as_deref()
            .is_some_and(|m| !m.trim().is_empty())
    );
    assert_eq!(fs::read(&writable).unwrap(), writable_orig);
    assert_eq!(fs::read(&readonly).unwrap(), readonly_orig);
    assert_eq!(
        read_audio_metadata(&writable, false).unwrap().title,
        "Before Batch"
    );
}

#[test]
fn playlist_export_roundtrip_all_five_formats_and_parser_hardening() {
    // 1. Format parsing & filename sanitization
    assert_eq!(
        PlaylistExportFormat::from_str_lossy("M3U"),
        Some(PlaylistExportFormat::M3u)
    );
    assert_eq!(
        PlaylistExportFormat::from_str_lossy(".m3u8"),
        Some(PlaylistExportFormat::M3u8)
    );
    assert_eq!(
        PlaylistExportFormat::from_str_lossy(" pls "),
        Some(PlaylistExportFormat::Pls)
    );
    assert_eq!(
        PlaylistExportFormat::from_str_lossy("XSPF"),
        Some(PlaylistExportFormat::Xspf)
    );
    assert_eq!(
        PlaylistExportFormat::from_str_lossy("csv"),
        Some(PlaylistExportFormat::Csv)
    );
    assert_eq!(PlaylistExportFormat::from_str_lossy("fpl"), None);

    assert_eq!(
        sanitize_playlist_filename("My: Fav/List?*\"<>|", PlaylistExportFormat::M3u8),
        "My_ Fav_List______.m3u8"
    );
    assert_eq!(
        sanitize_playlist_filename("   ", PlaylistExportFormat::Csv),
        "playlist.csv"
    );
    assert_eq!(
        sanitize_playlist_filename("夜曲精选", PlaylistExportFormat::Xspf),
        "夜曲精选.xspf"
    );

    // 2. Relative vs cross-drive Windows & POSIX paths
    assert_eq!(
        portable_or_relative_path(
            r"D:\Music\Album\01 晴天.flac",
            Some(Path::new(r"d:\music\Playlists"))
        ),
        "../Album/01 晴天.flac"
    );
    assert_eq!(
        portable_or_relative_path(
            r"C:\OtherDrive\Song.flac",
            Some(Path::new(r"D:\Music\Playlists"))
        ),
        "C:/OtherDrive/Song.flac"
    );
    assert_eq!(
        portable_or_relative_path("/mnt/music/a/01.flac", Some(Path::new("/mnt/music/lists"))),
        "../a/01.flac"
    );
    assert_eq!(
        portable_or_relative_path(
            "https://example.com/stream?a=1&b=2",
            Some(Path::new(r"D:\Music\Playlists"))
        ),
        "https://example.com/stream?a=1&b=2"
    );

    let tracks = vec![
        PlaylistExportTrack {
            title: "晴天 & 雨 <Live> \"Special\" 'Cut'".into(),
            artist: "周杰伦 & Friends".into(),
            album: "叶惠美, \"Deluxe\"".into(),
            duration_sec: 269.4,
            file_path: r"D:\Music\Album\01 晴天 & 雨.flac".into(),
            source: "local".into(),
        },
        PlaylistExportTrack {
            title: "Line 1\nLine 2".into(),
            artist: "Cross\r\nDrive".into(),
            album: "Other".into(),
            duration_sec: 185.6,
            file_path: r"C:\Archive\cross drive.mp3".into(),
            source: "local".into(),
        },
        PlaylistExportTrack {
            title: "Streaming Only, \"No Path\"".into(),
            artist: "NetEase Artist".into(),
            album: "Cloud Album".into(),
            duration_sec: 210.0,
            file_path: "".into(),
            source: "ncm".into(),
        },
        PlaylistExportTrack {
            title: "Remote Stream".into(),
            artist: "Radio".into(),
            album: "".into(),
            duration_sec: 0.0,
            file_path: "https://example.com/audio?id=1&fmt=flac".into(),
            source: "network".into(),
        },
    ];

    let base_dir = PathBuf::from(r"D:\Music\Playlists");
    let playlist_file = |ext: &str| PathBuf::from(format!(r"D:\Music\Playlists\export.{ext}"));

    // 3. M3U & M3U8 export + BOM + CRLF + round-trip
    for (fmt, bom) in [
        (PlaylistExportFormat::M3u, false),
        (PlaylistExportFormat::M3u8, true),
    ] {
        let opts = PlaylistExportOptions {
            playlist_name: "夜曲 & Rock".into(),
            relative_to: Some(base_dir.clone()),
            include_utf8_bom: bom,
        };
        let exported = export_playlist(fmt, &tracks, &opts).unwrap();
        assert_eq!(exported.starts_with('\u{FEFF}'), bom);
        assert!(exported.contains("#EXTM3U\r\n"));
        assert!(exported.ends_with("\r\n"));
        // CR/LF inside title/artist must be sanitized into single spaces
        assert!(exported.contains("#EXTINF:186,Cross Drive - Line 1 Line 2\r\n"));
        assert!(exported.contains("../Album/01 晴天 & 雨.flac\r\n"));
        assert!(exported.contains("C:/Archive/cross drive.mp3\r\n"));

        let pf = playlist_file(fmt.extension());
        let parsed = parse_external_playlist_bytes(
            exported.as_bytes(),
            &format!("export.{}", fmt.extension()),
            Some(&pf),
        )
        .unwrap();
        // Empty-path streaming track skipped for M3U/M3U8 -> 3 songs
        assert_eq!(parsed.songs.len(), 3);
        assert_eq!(
            parsed.songs[0].title.as_deref(),
            Some("晴天 & 雨 <Live> \"Special\" 'Cut'")
        );
        assert_eq!(parsed.songs[0].artist.as_deref(), Some("周杰伦 & Friends"));
        assert_eq!(parsed.songs[0].duration, Some(269.0));
        assert_eq!(parsed.songs[0].locations[0], r"D:\Music\Album\01 晴天 & 雨.flac");
        assert_eq!(parsed.songs[1].locations[0], "C:/Archive/cross drive.mp3");
        assert_eq!(
            parsed.songs[2].locations[0],
            "https://example.com/audio?id=1&fmt=flac"
        );
    }

    // 4. PLS export + CRLF + round-trip
    let pls_opts = PlaylistExportOptions {
        playlist_name: "PLS Mix".into(),
        relative_to: Some(base_dir.clone()),
        include_utf8_bom: false,
    };
    let pls_text = export_playlist(PlaylistExportFormat::Pls, &tracks, &pls_opts).unwrap();
    assert!(pls_text.starts_with("[playlist]\r\n"));
    assert!(pls_text.contains("NumberOfEntries=3\r\nVersion=2\r\n"));
    assert!(pls_text.contains("File1=../Album/01 晴天 & 雨.flac\r\n"));
    assert!(pls_text.contains("File2=C:/Archive/cross drive.mp3\r\n"));
    let pls_pf = playlist_file("pls");
    let pls_doc =
        parse_external_playlist_bytes(pls_text.as_bytes(), "export.pls", Some(&pls_pf)).unwrap();
    assert_eq!(pls_doc.songs.len(), 3);
    assert_eq!(pls_doc.songs[0].duration, Some(269.0));
    assert_eq!(
        pls_doc.songs[0].locations[0],
        r"D:\Music\Album\01 晴天 & 雨.flac"
    );
    assert_eq!(pls_doc.songs[1].title.as_deref(), Some("Line 1 Line 2"));

    // 5. XSPF export (absolute file:/// AND relative URI) + XML entity round-trip
    let xspf_abs_opts = PlaylistExportOptions {
        playlist_name: "Rock & Roll <2026> \"A's\"\x07".into(),
        relative_to: None,
        include_utf8_bom: false,
    };
    let xspf_abs = export_playlist(PlaylistExportFormat::Xspf, &tracks, &xspf_abs_opts).unwrap();
    assert!(xspf_abs.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"));
    assert!(xspf_abs.contains("xmlns=\"http://xspf.org/ns/0/\""));
    assert!(!xspf_abs.contains('\x07'), "invalid XML control char stripped");
    assert!(xspf_abs.contains("file:///D:/Music/Album/01%20%E6%99%B4%E5%A4%A9%20&amp;%20%E9%9B%A8.flac"));
    assert!(xspf_abs.contains("<duration>269400</duration>"));
    assert!(xspf_abs.contains("<meta rel=\"https://twilight-echo.app/source\">ncm</meta>"));

    let xspf_doc =
        parse_external_playlist_bytes(xspf_abs.as_bytes(), "export.xspf", None).unwrap();
    assert_eq!(xspf_doc.name, "Rock & Roll <2026> \"A's\"");
    assert_eq!(xspf_doc.songs.len(), 4);
    assert_eq!(
        xspf_doc.songs[0].title.as_deref(),
        Some("晴天 & 雨 <Live> \"Special\" 'Cut'")
    );
    assert_eq!(
        xspf_doc.songs[0].artist.as_deref(),
        Some("周杰伦 & Friends")
    );
    assert_eq!(
        xspf_doc.songs[0].album.as_deref(),
        Some("叶惠美, \"Deluxe\"")
    );
    assert_eq!(
        xspf_doc.songs[0].locations[0],
        r"D:\Music\Album\01 晴天 & 雨.flac"
    );
    assert!((xspf_doc.songs[0].duration.unwrap() - 269.4).abs() < 1e-6);
    assert_eq!(
        xspf_doc.songs[3].locations[0],
        "https://example.com/audio?id=1&fmt=flac"
    );

    // XSPF with relative_to resolves back to exact path on round-trip
    let xspf_rel_opts = PlaylistExportOptions {
        playlist_name: "Relative XSPF".into(),
        relative_to: Some(base_dir.clone()),
        include_utf8_bom: false,
    };
    let xspf_rel = export_playlist(PlaylistExportFormat::Xspf, &tracks, &xspf_rel_opts).unwrap();
    let xspf_pf = playlist_file("xspf");
    let xspf_rel_doc =
        parse_external_playlist_bytes(xspf_rel.as_bytes(), "export.xspf", Some(&xspf_pf)).unwrap();
    assert_eq!(
        xspf_rel_doc.songs[0].locations[0],
        r"D:\Music\Album\01 晴天 & 雨.flac"
    );

    // 6. CSV export (RFC 4180 + BOM + CRLF + keeps streaming rows) + round-trip
    let csv_opts = PlaylistExportOptions {
        playlist_name: "Catalog".into(),
        relative_to: Some(base_dir),
        include_utf8_bom: true,
    };
    let csv_text = export_playlist(PlaylistExportFormat::Csv, &tracks, &csv_opts).unwrap();
    assert!(csv_text.starts_with("\u{FEFF}Title,Artist,Album,Duration,Path,Source\r\n"));
    assert!(csv_text.ends_with("\r\n"));
    assert!(csv_text.contains("\"Streaming Only, \"\"No Path\"\"\",NetEase Artist,Cloud Album,210,,ncm\r\n"));

    let csv_pf = playlist_file("csv");
    let csv_doc =
        parse_external_playlist_bytes(csv_text.as_bytes(), "export.csv", Some(&csv_pf)).unwrap();
    // CSV preserves ALL 4 rows including streaming-only track without local path
    assert_eq!(csv_doc.songs.len(), 4);
    assert_eq!(
        csv_doc.songs[0].album.as_deref(),
        Some("叶惠美, \"Deluxe\"")
    );
    assert_eq!(csv_doc.songs[1].title.as_deref(), Some("Line 1\nLine 2"));
    assert_eq!(
        csv_doc.songs[2].title.as_deref(),
        Some("Streaming Only, \"No Path\"")
    );
    assert!(csv_doc.songs[2].locations.is_empty());

    // 7. Parser hardening: .fpl / .fplite explicit rejection (including binary payload!)
    for name in ["favorites.fpl", "playlist.FPLITE"] {
        let err = parse_external_playlist_bytes(b"FPL\x00\x01\x02binary", name, None).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Playlist error: FPL / FPLite 暂不支持直接解析，请使用歌单文件桥接插件或导出为 M3U8"
        );
    }

    // 8. Parser hardening: binary / NUL-byte rejection while allowing valid UTF-16 BOM payloads
    assert!(decode_playlist_bytes(b"\x00\x01\x02\x03", "m3u").is_err());
    assert!(decode_playlist_bytes(b"MZ\x90\x00\x03\x00\x04\x00", "m3u8").is_err());
    assert!(parse_external_playlist_bytes(b"#EXTM3U\ntrack\x00.mp3\n", "bad.m3u", None).is_err());

    let mut utf16le = vec![0xFF, 0xFE];
    for unit in "#EXTM3U\r\n#EXTINF:120,周杰伦 - 晴天\r\nsunny.flac\r\n".encode_utf16() {
        utf16le.extend_from_slice(&unit.to_le_bytes());
    }
    let utf16_doc = parse_external_playlist_bytes(&utf16le, "utf16.m3u8", None).unwrap();
    assert_eq!(utf16_doc.songs.len(), 1);
    assert_eq!(utf16_doc.songs[0].title.as_deref(), Some("晴天"));
    assert_eq!(utf16_doc.songs[0].artist.as_deref(), Some("周杰伦"));

    // UTF-16 BOM containing an actual NUL code unit is still rejected
    let utf16_with_nul = vec![0xFF, 0xFE, b'a', 0x00, 0x00, 0x00, b'b', 0x00];
    assert!(decode_playlist_bytes(&utf16_with_nul, "m3u8").is_err());

    // 9. Parser hardening: KGL extended tags (<SongName>, <SingerName>, <AlbumName>, <FilePath>, <FileName>, <Duration>)
    let kgl_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<List ListName="酷狗精选">
  <File>
    <SongName>晴天 &amp; 雨</SongName>
    <SingerName>周杰伦</SingerName>
    <AlbumName>叶惠美</AlbumName>
    <FilePath>D:\Music\Jay\</FilePath>
    <FileName>01.flac</FileName>
    <Duration>269000</Duration>
  </File>
  <File>
    <FilePath>D:\Music\Artist B - Song B - Album B.mp3</FilePath>
    <Duration>03:20</Duration>
  </File>
</List>"#;
    let kgl_doc = parse_external_playlist_bytes(kgl_xml.as_bytes(), "kugou.kgl", None).unwrap();
    assert_eq!(kgl_doc.name, "酷狗精选");
    assert_eq!(kgl_doc.songs.len(), 2);
    assert_eq!(kgl_doc.songs[0].title.as_deref(), Some("晴天 & 雨"));
    assert_eq!(kgl_doc.songs[0].artist.as_deref(), Some("周杰伦"));
    assert_eq!(kgl_doc.songs[0].album.as_deref(), Some("叶惠美"));
    assert_eq!(kgl_doc.songs[0].locations[0], r"D:\Music\Jay\01.flac");
    assert_eq!(kgl_doc.songs[0].duration, Some(269.0));
    assert_eq!(kgl_doc.songs[1].artist.as_deref(), Some("Artist B"));
    assert_eq!(kgl_doc.songs[1].title.as_deref(), Some("Song B"));
    assert_eq!(kgl_doc.songs[1].album.as_deref(), Some("Album B"));
    assert_eq!(kgl_doc.songs[1].duration, Some(200.0));

    // 10. PLS NumberOfEntries mismatch emits warning
    let mismatch_pls =
        parse_external_playlist_bytes(b"[playlist]\nFile1=a.mp3\nNumberOfEntries=5\n", "m.pls", None)
            .unwrap();
    assert_eq!(mismatch_pls.songs.len(), 1);
    assert!(!mismatch_pls.warnings.is_empty());

    // 11. Empty playlists & non-finite durations & POSIX XSPF file:/// URI round-trip
    let empty_opts = PlaylistExportOptions::default();
    assert_eq!(
        export_playlist(PlaylistExportFormat::M3u8, &[], &empty_opts).unwrap(),
        "#EXTM3U\r\n"
    );
    assert_eq!(
        export_playlist(PlaylistExportFormat::Pls, &[], &empty_opts).unwrap(),
        "[playlist]\r\nNumberOfEntries=0\r\nVersion=2\r\n"
    );
    assert_eq!(
        export_playlist(PlaylistExportFormat::Csv, &[], &empty_opts).unwrap(),
        "Title,Artist,Album,Duration,Path,Source\r\n"
    );

    let edge_tracks = vec![PlaylistExportTrack {
        title: "POSIX 中文".into(),
        artist: "A".into(),
        album: "B".into(),
        duration_sec: f64::NAN,
        file_path: "/music/中文 曲目.flac".into(),
        source: "local".into(),
    }];
    let posix_xspf = export_playlist(
        PlaylistExportFormat::Xspf,
        &edge_tracks,
        &PlaylistExportOptions {
            playlist_name: "POSIX".into(),
            relative_to: None,
            include_utf8_bom: false,
        },
    )
    .unwrap();
    assert!(posix_xspf.contains("file:///music/%E4%B8%AD%E6%96%87%20%E6%9B%B2%E7%9B%AE.flac"));
    assert!(!posix_xspf.contains("<duration>"));
    assert!(!posix_xspf.contains("NaN"));
    let posix_doc =
        parse_external_playlist_bytes(posix_xspf.as_bytes(), "posix.xspf", None).unwrap();
    assert_eq!(posix_doc.songs[0].locations[0], "/music/中文 曲目.flac");
    assert_eq!(posix_doc.songs[0].duration, None);
}

#[test]
fn duplicate_file_path_in_tag_batch_rejected_upfront_without_mutation() {
    let dir = tempdir().unwrap();
    let backup_root = dir.path().join("dup-backups");
    let f1 = dir.path().join("song.flac");
    fs::write(&f1, build_minimal_flac_bytes()).unwrap();
    write_tags_direct(
        &f1,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Original Title".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let orig_bytes = fs::read(&f1).unwrap();

    // 1. Exact duplicate path rejected upfront before creating journal or .bak
    let err = write_tags_batch_with_rollback(
        &backup_root,
        &[
            TagWriteItem {
                file_path: f1.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("First Edit".into()),
                    ..Default::default()
                },
            },
            TagWriteItem {
                file_path: f1.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Second Edit".into()),
                    ..Default::default()
                },
            },
        ],
    );
    assert!(err.is_err());
    assert_eq!(fs::read(&f1).unwrap(), orig_bytes);
    assert!(!backup_root.exists());

    // 2. Normalized path variant (forward slashes / case on Windows) also rejected for ReplayGain
    let alt_path = PathBuf::from(f1.to_string_lossy().replace('\\', "/").to_uppercase());
    if alt_path.is_file() {
        let rg_err = write_replaygain_tags_batch_with_rollback(
            &backup_root,
            &[
                ReplayGainTagWriteItem {
                    file_path: f1.clone(),
                    tags: ReplayGainTagWriteInput {
                        replaygain_track_gain: TagFieldUpdate::Set("-3.00 dB".into()),
                        ..Default::default()
                    },
                },
                ReplayGainTagWriteItem {
                    file_path: alt_path,
                    tags: ReplayGainTagWriteInput {
                        replaygain_track_gain: TagFieldUpdate::Set("-4.00 dB".into()),
                        ..Default::default()
                    },
                },
            ],
        );
        assert!(rg_err.is_err());
        assert_eq!(fs::read(&f1).unwrap(), orig_bytes);
        assert!(read_tag_write_journal(&backup_root).unwrap().is_none());
    }
}

#[test]
fn long_cjk_path_backup_uses_68_char_sha256_filename_and_legacy_fallback_works() {
    let dir = tempdir().unwrap();
    let backup_root = dir.path().join("long-cjk-backups");

    // Create a deep CJK path whose UTF-8 byte length exceeds 200 bytes (would overflow 255-char Base64 .bak!)
    let deep_dir = dir
        .path()
        .join("经典古典音乐收藏合集_第一辑_无损母带重制版")
        .join("交响乐团现场录音精选专辑_第二乐章_高解析度母带");
    fs::create_dir_all(&deep_dir).unwrap();
    let long_file = deep_dir.join("夜曲与月光奏鸣曲_完整典藏纪念版_二十四比特高解析.flac");
    assert!(
        long_file.to_string_lossy().len() > 200,
        "test path should exceed 200 UTF-8 bytes: {}",
        long_file.to_string_lossy().len()
    );
    fs::write(&long_file, build_minimal_flac_bytes()).unwrap();
    write_tags_direct(
        &long_file,
        &TagWriteInput {
            title: TagFieldUpdate::Set("原始标题".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let orig_bytes = fs::read(&long_file).unwrap();

    // Backup filename must be fixed-length 68 chars (`<64-hex>.bak`).
    let bak_path = tag_backup_path(&backup_root, &long_file);
    let bak_name = bak_path.file_name().unwrap().to_string_lossy();
    assert_eq!(bak_name.len(), 68);
    assert!(bak_name.ends_with(".bak"));
    assert!(bak_name[..64].bytes().all(|b| b.is_ascii_hexdigit()));

    let batch = write_tags_batch_with_rollback(
        &backup_root,
        &[TagWriteItem {
            file_path: long_file.clone(),
            tags: TagWriteInput {
                title: TagFieldUpdate::Set("修改后标题".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert!(!batch.rolled_back);
    assert!(bak_path.is_file());

    let summary = read_tag_write_journal(&backup_root)
        .unwrap()
        .expect("journal summary present");
    assert!(summary.backup_available);
    assert_eq!(summary.written_paths, vec![long_file.clone()]);

    let restored = restore_last_batch_from_journal(&backup_root).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].status, TagOperationStatus::RolledBack);
    assert_eq!(fs::read(&long_file).unwrap(), orig_bytes);
    assert_eq!(
        read_audio_metadata(&long_file, false).unwrap().title,
        "原始标题"
    );

    // Legacy Base64 .bak fallback: restore_tags_from_backup & clear_tag_backup still honor legacy .bak
    let short_file = dir.path().join("legacy.flac");
    fs::write(&short_file, build_minimal_flac_bytes()).unwrap();
    let short_orig = fs::read(&short_file).unwrap();
    write_tags_direct(
        &short_file,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Modified".into()),
            ..Default::default()
        },
    )
    .unwrap();
    fs::create_dir_all(&backup_root).unwrap();
    let legacy_name = format!(
        "{}.bak",
        URL_SAFE_NO_PAD.encode(short_file.to_string_lossy().as_bytes())
    );
    let legacy_path = backup_root.join(legacy_name);
    fs::write(&legacy_path, &short_orig).unwrap();

    let legacy_restored =
        restore_tags_from_backup(&backup_root, std::slice::from_ref(&short_file)).unwrap();
    assert_eq!(legacy_restored[0].status, TagOperationStatus::RolledBack);
    assert_eq!(fs::read(&short_file).unwrap(), short_orig);

    clear_tag_backup(&backup_root, &short_file).unwrap();
    assert!(!legacy_path.exists());
}

#[test]
fn cue_equal_duration_subtracks_never_false_collide_in_pass4_or_pass5_and_preserve_logical_dup() {
    let make_cand = |id: &str,
                     file_path: &str,
                     sub_track: Option<&str>,
                     cue_range: Option<(f64, f64)>,
                     title: &str,
                     artist: &str,
                     album: &str,
                     duration: f64,
                     size: u64,
                     format: &str| DuplicateCandidate {
        id: id.into(),
        file_path: file_path.into(),
        sub_track: sub_track.map(str::to_string),
        cue_range: cue_range.map(|(start_seconds, end)| CueRange {
            start_seconds,
            end_seconds: Some(end),
            pregap_seconds: 0.0,
            source_pregap_seconds: 0.0,
            virtual_pregap_seconds: 0.0,
        }),
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        duration,
        size,
        sample_rate: Some(44_100),
        bitrate: Some(1_411),
        format: Some(format.into()),
        content_hash: None,
        audio_fingerprint: None,
    };

    let opts = DuplicateDetectionOptions {
        hash_concurrency: 2,
        compute_missing_hashes: false,
    };

    // 1. Two equal-duration CUE sub-tracks of disc.wav alone -> 0 groups (even with identical metadata!)
    let cue_1_same_meta = make_cand(
        "cue-1",
        r"D:\Music\disc.wav",
        Some("1"),
        Some((0.0, 180.0)),
        "Interlude",
        "Band",
        "Live",
        180.0,
        50_000_000,
        "WAV",
    );
    let cue_2_same_meta = make_cand(
        "cue-2",
        r"D:\Music\disc.wav",
        Some("2"),
        Some((180.0, 360.0)),
        "Interlude",
        "Band",
        "Live",
        180.0,
        50_000_000,
        "WAV",
    );
    let res_alone = detect_duplicates(&[cue_1_same_meta.clone(), cue_2_same_meta.clone()], opts);
    assert!(
        res_alone.groups.is_empty(),
        "two distinct CUE sub-tracks of same physical file must never collide in Pass 4 or Pass 5: {:?}",
        res_alone.groups
    );

    // 2. Two equal-duration CUE sub-tracks alongside an external other.wav with identical
    //    size/duration/format AND a real cross-file logical duplicate of Track 01!
    let cue_1 = make_cand(
        "cue-1",
        r"D:\Music\disc.wav",
        Some("1"),
        Some((0.0, 180.0)),
        "Opening",
        "Band",
        "Live",
        180.0,
        50_000_000,
        "WAV",
    );
    let cue_2 = make_cand(
        "cue-2",
        r"D:\Music\disc.wav",
        Some("2"),
        Some((180.0, 360.0)),
        "Finale",
        "Band",
        "Live",
        180.0,
        50_000_000,
        "WAV",
    );
    let external_same_tech = make_cand(
        "other-wav",
        r"D:\Music\other.wav",
        None,
        None,
        "Unrelated",
        "Other Artist",
        "Other Album",
        180.0,
        50_000_000,
        "WAV",
    );
    let logical_dup_of_t1 = make_cand(
        "copy-t1",
        r"D:\Music\opening_copy.flac",
        None,
        None,
        "Opening",
        "Band",
        "Live",
        180.0,
        22_000_000,
        "FLAC",
    );

    let res_mixed = detect_duplicates(
        &[cue_1, cue_2, external_same_tech, logical_dup_of_t1],
        opts,
    );
    assert_eq!(
        res_mixed.groups.len(),
        1,
        "expected only the real cross-file logical duplicate of Track 01: {:?}",
        res_mixed.groups
    );
    assert_eq!(res_mixed.groups[0].kind, DuplicateEvidenceKind::LogicalTrack);
    let ids: Vec<&str> = res_mixed.groups[0]
        .items
        .iter()
        .map(|i| i.id.as_str())
        .collect();
    assert_eq!(ids, vec!["cue-1", "copy-t1"]);

    // 3. Same-metadata CUE sub-tracks alongside external same-metadata file -> CUE sub-tracks STILL never grouped together
    let ext_same_meta = make_cand(
        "ext-interlude",
        r"D:\Music\ext_interlude.flac",
        None,
        None,
        "Interlude",
        "Band",
        "Live",
        180.0,
        15_000_000,
        "FLAC",
    );
    let res_pass5_guard =
        detect_duplicates(&[cue_1_same_meta, cue_2_same_meta, ext_same_meta], opts);
    assert!(
        res_pass5_guard.groups.iter().all(|g| {
            let has_c1 = g.items.iter().any(|i| i.id == "cue-1");
            let has_c2 = g.items.iter().any(|i| i.id == "cue-2");
            !(has_c1 && has_c2)
        }),
        "cue-1 and cue-2 must never share a duplicate group"
    );
}

#[test]
fn xspf_unc_and_uppercase_file_uri_roundtrip_without_relative_joining() {
    let tracks = vec![PlaylistExportTrack {
        title: "NAS Track".into(),
        artist: "Share Artist".into(),
        album: "Network Album".into(),
        duration_sec: 195.0,
        file_path: r"\\NAS\Music\a b\c#1.flac".into(),
        source: "local".into(),
    }];
    let base_dir = PathBuf::from(r"D:\Playlists");
    let xspf = export_playlist(
        PlaylistExportFormat::Xspf,
        &tracks,
        &PlaylistExportOptions {
            playlist_name: "UNC Mix".into(),
            relative_to: Some(base_dir),
            include_utf8_bom: false,
        },
    )
    .unwrap();
    assert!(
        xspf.contains("<location>file://NAS/Music/a%20b/c%231.flac</location>"),
        "unexpected XSPF UNC output: {xspf}"
    );

    let base_file = PathBuf::from(r"D:\Playlists\mix.xspf");
    let parsed_unc =
        parse_external_playlist_bytes(xspf.as_bytes(), "mix.xspf", Some(&base_file)).unwrap();
    assert_eq!(parsed_unc.songs.len(), 1);
    assert_eq!(
        parsed_unc.songs[0].locations[0],
        "//NAS/Music/a b/c#1.flac"
    );

    // Uppercase FILE:/// Windows drive URI with %20 and %23 round-trips cleanly
    let upper_xspf = r#"<?xml version="1.0" encoding="UTF-8"?>
<playlist version="1" xmlns="http://xspf.org/ns/0/">
  <trackList>
    <track>
      <location>FILE:///C:/a%20b/c%231.flac</location>
      <title>Upper Scheme</title>
    </track>
    <track>
      <location>FILE://NAS/Music/a%20b/c%231.flac</location>
      <title>Upper UNC</title>
    </track>
  </trackList>
</playlist>"#;
    let parsed_upper =
        parse_external_playlist_bytes(upper_xspf.as_bytes(), "upper.xspf", Some(&base_file))
            .unwrap();
    assert_eq!(parsed_upper.songs.len(), 2);
    assert_eq!(parsed_upper.songs[0].locations[0], r"C:\a b\c#1.flac");
    assert_eq!(
        parsed_upper.songs[1].locations[0],
        "//NAS/Music/a b/c#1.flac"
    );
}
