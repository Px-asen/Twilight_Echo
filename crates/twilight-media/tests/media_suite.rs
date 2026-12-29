use std::fs;
use std::path::Path;

use aes::Aes128;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use cipher::block_padding::Pkcs7;
use cipher::{BlockModeEncrypt, KeyInit};
use serde_json::{Map, Value, json};
use tempfile::tempdir;

use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, backup_path_for, corrupt_path_for,
    is_json_nesting_within_limit, load_json_file_with_backup, write_json_value_atomic,
};
use twilight_media::audio_formats::{
    decode_ncm_comment_identity, decode_wave_text, read_mp4_alac_format, repair_mojibake_text,
};
use twilight_media::backup::{
    MergeConflictPolicy, PathMapping, empty_music_backup_records, merge_music_history_union,
    merge_personal_domain, personal_backup_path_roots, preview_personal_backup,
    redact_personal_backup_v2, remap_personal_paths, valid_personal_export_options,
    validate_music_personal_backup, validate_personal_backup,
};
use twilight_media::cue::{
    CueBaseTrackMetadata, CueDirectoryIndex, CueEncoding, decode_and_parse_cue,
    resolve_cue_audio_path, resolve_cue_tracks, stable_cue_track_id,
};
use twilight_media::duplicates::{
    DuplicateCandidate, DuplicateConfidence, DuplicateDetectionOptions, DuplicateEvidenceKind,
    detect_duplicates,
};
use twilight_media::lyrics::resolver::default_lyrics_management;
use twilight_media::lyrics::{
    LyricLayerSourceSelection, LyricLine, LyricSource, LyricSourcePreference, LyricTrackOverride,
    LyricVoiceLane, LyricVoiceMetadata, LyricVoiceRole, MAX_LYRICS_BYTES, ManagedLyricsProjection,
    ResolveLyricsInput, build_lyric_lines, decode_lyrics, decrypt_qrc_bytes, encrypt_qrc_bytes,
    load_local_companion_lyrics, load_local_lyrics, parse_amll_ttml, parse_qrc_lyrics,
    parse_timed_lrc, parse_yrc, project_lyric_display, project_managed_lyrics,
    resolve_lyrics_with_sources, serialize_enhanced_lrc, serialize_lyric_voice_tag,
    split_embedded_lyric_layers, validate_imported_lyrics, write_lyrics_atomically,
};
use twilight_media::playlists::{
    normalize_portable_library_path, parse_external_playlist_bytes, reverse_playlist_path,
};
use twilight_media::tag_writer::{
    TagCoverUpdate, TagFieldUpdate, TagOperationStatus, TagWriteEntryStatus, TagWriteInput,
    TagWriteItem, TagWriteJournal, TagWriteJournalEntry, TagWriteJournalState, clear_tag_backup,
    recover_interrupted_tag_writes, restore_tags_from_backup, tag_backup_path, tag_journal_path,
    validate_cover_image, validate_tag_write_input, write_tags_batch_with_rollback,
    write_tags_direct,
};
use twilight_media::tags::{
    AcousticFingerprint, AcousticFingerprintEvidence, ReplayGainTags, loudness_gain_values,
    normalize_gain_db, normalize_r128_gain_db, read_audio_metadata,
};

fn minimal_1x1_png() -> Vec<u8> {
    BASE64_STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4AWP4DwQACfsD/c8LaHIAAAAASUVORK5CYII=")
        .expect("valid png")
}

fn minimal_1x1_jpeg_header() -> Vec<u8> {
    vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00,
        0xFF, 0xD9,
    ]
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

fn build_riff_wav_with_info(info_subchunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut info_body = Vec::from(&b"INFO"[..]);
    for (id, payload) in info_subchunks {
        info_body.extend_from_slice(*id);
        info_body.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        info_body.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            info_body.push(0);
        }
    }

    let mut fmt_body = Vec::new();
    fmt_body.extend_from_slice(&1u16.to_le_bytes()); // PCM
    fmt_body.extend_from_slice(&2u16.to_le_bytes()); // 2 channels
    fmt_body.extend_from_slice(&44_100u32.to_le_bytes());
    fmt_body.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
    fmt_body.extend_from_slice(&4u16.to_le_bytes());
    fmt_body.extend_from_slice(&16u16.to_le_bytes());

    let pcm_data = vec![0u8; 44_100 * 4]; // 1 second PCM
    let mut chunks = Vec::new();
    chunks.extend_from_slice(b"WAVE");
    chunks.extend_from_slice(b"fmt ");
    chunks.extend_from_slice(&(fmt_body.len() as u32).to_le_bytes());
    chunks.extend_from_slice(&fmt_body);
    chunks.extend_from_slice(b"LIST");
    chunks.extend_from_slice(&(info_body.len() as u32).to_le_bytes());
    chunks.extend_from_slice(&info_body);
    chunks.extend_from_slice(b"data");
    chunks.extend_from_slice(&(pcm_data.len() as u32).to_le_bytes());
    chunks.extend_from_slice(&pcm_data);

    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    out.extend_from_slice(&chunks);
    out
}

fn build_minimal_dsf_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    let sample_rate: u32 = 2_822_400;
    let channels: u32 = 2;
    let sample_count: u64 = 2_822_400; // 1.0 sec
    let data_chunk_len: u64 = 12 + 4096;
    let total_len: u64 = 28 + 52 + data_chunk_len;

    out.extend_from_slice(b"DSD ");
    out.extend_from_slice(&28u64.to_le_bytes());
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes()); // metadata offset = 0 initially

    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&52u64.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&sample_count.to_le_bytes());
    out.extend_from_slice(&4096u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_chunk_len.to_le_bytes());
    out.extend_from_slice(&vec![0u8; 4096]);
    out
}

fn build_minimal_dff_bytes() -> Vec<u8> {
    let mut prop_sub = Vec::new();
    prop_sub.extend_from_slice(b"SND ");
    prop_sub.extend_from_slice(b"FS  ");
    prop_sub.extend_from_slice(&4u64.to_be_bytes());
    prop_sub.extend_from_slice(&5_644_800u32.to_be_bytes());
    prop_sub.extend_from_slice(b"CHNL");
    prop_sub.extend_from_slice(&2u64.to_be_bytes());
    prop_sub.extend_from_slice(&2u16.to_be_bytes());

    let audio_bytes = vec![0x69u8; 5_644_800 / 4]; // ~1s / 4 = 0.25s stereo DSD128
    let mut body = Vec::new();
    body.extend_from_slice(b"DSD ");
    body.extend_from_slice(b"PROP");
    body.extend_from_slice(&(prop_sub.len() as u64).to_be_bytes());
    body.extend_from_slice(&prop_sub);
    body.extend_from_slice(b"DSD ");
    body.extend_from_slice(&(audio_bytes.len() as u64).to_be_bytes());
    body.extend_from_slice(&audio_bytes);

    let mut out = Vec::new();
    out.extend_from_slice(b"FRM8");
    out.extend_from_slice(&(body.len() as u64).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

fn build_mp4_alac_fixture(bit_depth: u8, sample_rate: u32) -> Vec<u8> {
    let box_bytes = |fourcc: &[u8; 4], payload: &[u8]| -> Vec<u8> {
        let mut b = Vec::with_capacity(8 + payload.len());
        b.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        b.extend_from_slice(fourcc);
        b.extend_from_slice(payload);
        b
    };

    let mut cookie = vec![0u8; 28];
    cookie[9] = bit_depth;
    cookie[24..28].copy_from_slice(&sample_rate.to_be_bytes());
    let inner_alac = box_bytes(b"alac", &cookie);

    let mut sample_entry = vec![0u8; 28]; // 28-byte AudioSampleEntry body
    sample_entry.extend_from_slice(&inner_alac);
    let outer_alac = box_bytes(b"alac", &sample_entry);

    let mut stsd_payload = vec![0u8; 4]; // version+flags
    stsd_payload.extend_from_slice(&1u32.to_be_bytes()); // entry count
    stsd_payload.extend_from_slice(&outer_alac);

    let stsd = box_bytes(b"stsd", &stsd_payload);
    let stbl = box_bytes(b"stbl", &stsd);
    let minf = box_bytes(b"minf", &stbl);
    let mdia = box_bytes(b"mdia", &minf);
    let trak = box_bytes(b"trak", &mdia);
    box_bytes(b"moov", &trak)
}

#[test]
fn atomic_json_writes_recovers_and_enforces_nesting() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("state.json");
    let opts = JsonFileOptions {
        label: "Test State",
        max_bytes: 64 * 1024,
    };

    write_json_value_atomic(&file, &json!({ "ok": 1 }), opts, |v| v.is_object()).unwrap();
    assert!(backup_path_for(&file).exists());

    fs::write(&file, "{corrupted json").unwrap();
    let loaded = load_json_file_with_backup::<Value, _>(&file, opts, |v| v.is_object()).unwrap();
    match loaded {
        JsonFileLoadResult::Recovered {
            value,
            corrupt_copy_path,
            ..
        } => {
            assert_eq!(value, json!({ "ok": 1 }));
            assert!(corrupt_copy_path.unwrap().exists());
            assert!(corrupt_path_for(&file).exists());
        }
        other => panic!("expected recovery, got {other:?}"),
    }

    let too_deep = "[".repeat(65) + &"]".repeat(65);
    assert!(!is_json_nesting_within_limit(&too_deep));
    let safe_with_braces_in_string = r#"{"text":"{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{"}"#;
    assert!(is_json_nesting_within_limit(safe_with_braces_in_string));
}

#[test]
fn wav_alac_dsd_ncm_and_replaygain_metadata_work() {
    let dir = tempdir().unwrap();

    // 1. WAV GBK LIST/INFO + PCM reading
    let (gbk_title, _, _) = encoding_rs::GB18030.encode("晴天");
    let (gbk_artist, _, _) = encoding_rs::GB18030.encode("周杰伦");
    let wav_path = dir.path().join("sunny.wav");
    fs::write(
        &wav_path,
        build_riff_wav_with_info(&[
            (b"INAM", &gbk_title),
            (b"IART", &gbk_artist),
            (b"IPRD", b"Ye Hui Mei"),
            (b"ICRD", b"2003-07-31"),
            (b"ITRK", b"3"),
        ]),
    )
    .unwrap();
    let wav_meta = read_audio_metadata(&wav_path, false).unwrap();
    assert_eq!(wav_meta.title, "晴天");
    assert_eq!(wav_meta.artist, "周杰伦");
    assert_eq!(wav_meta.album, "Ye Hui Mei");
    assert_eq!(wav_meta.year, Some(2003));
    assert_eq!(wav_meta.track_number, Some(3));
    assert_eq!(wav_meta.bit_depth, Some(16));
    assert_eq!(wav_meta.sample_rate, Some(44_100));

    // Mojibake recovery + wave text decode
    let latin1_garble: String = gbk_title.iter().map(|&b| char::from(b)).collect();
    assert_eq!(repair_mojibake_text(&latin1_garble), "晴天");
    assert_eq!(decode_wave_text(&gbk_title).as_deref(), Some("晴天"));

    // 2. MP4/ALAC cookie
    let m4a_path = dir.path().join("alac.m4a");
    fs::write(&m4a_path, build_mp4_alac_fixture(24, 96_000)).unwrap();
    let alac = read_mp4_alac_format(&m4a_path).unwrap().unwrap();
    assert_eq!(alac.bit_depth, 24);
    assert_eq!(alac.sample_rate, 96_000);

    // 3. DSF + DFF ID3v2 round-trip
    for (name, bytes, expected_sr) in [
        ("track.dsf", build_minimal_dsf_bytes(), 2_822_400u32),
        ("track.dff", build_minimal_dff_bytes(), 5_644_800u32),
    ] {
        let p = dir.path().join(name);
        fs::write(&p, bytes).unwrap();
        let patch = TagWriteInput {
            title: TagFieldUpdate::Set("DSD Piece".into()),
            artists: TagFieldUpdate::Set(vec!["Artist A".into()]),
            composer: TagFieldUpdate::Set("Bach".into()),
            cover: TagCoverUpdate::Replace {
                data: minimal_1x1_png(),
                mime_type: Some("image/png".into()),
            },
            ..Default::default()
        };
        write_tags_direct(&p, &patch).unwrap();
        let meta = read_audio_metadata(&p, true).unwrap();
        assert_eq!(meta.title, "DSD Piece");
        assert_eq!(meta.artist, "Artist A");
        assert_eq!(meta.composer.as_deref(), Some("Bach"));
        assert_eq!(meta.sample_rate, Some(expected_sr));
        assert_eq!(meta.bit_depth, Some(1));
        assert!(
            meta.cover
                .as_ref()
                .is_some_and(|c| c.data == minimal_1x1_png())
        );
    }

    // 4. NetEase 163 key comment extraction + R128 Q7.8 heuristics
    let key: [u8; 16] = *b"#14ljk_!\\]&0U<'(";
    let payload = br#"music:{"musicId":185811,"albumId":18905,"musicName":"Seven Tears","album":"Seven","duration":240000,"artist":[["Haru",101]]}"#;
    let encrypted = ecb::Encryptor::<Aes128>::new(&key.into()).encrypt_padded_vec::<Pkcs7>(payload);
    let ncm_comment = format!(
        "163 key(Don't modify):{}",
        BASE64_STANDARD.encode(encrypted)
    );
    let parsed_ncm = decode_ncm_comment_identity(&ncm_comment).unwrap();
    assert_eq!(parsed_ncm.music_id, 185811);
    assert_eq!(parsed_ncm.artists[0].name, "Haru");

    // Verify NCM comment is recognized onto identityTags while stripped from public comment
    let mp3_path = dir.path().join("ncm_tagged.mp3");
    fs::write(&mp3_path, build_minimal_mp3_bytes()).unwrap();
    write_tags_direct(
        &mp3_path,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Seven Tears".into()),
            artists: TagFieldUpdate::Set(vec!["Haru".into()]),
            comment: TagFieldUpdate::Set(ncm_comment),
            ..Default::default()
        },
    )
    .unwrap();
    let mp3_meta = read_audio_metadata(&mp3_path, false).unwrap();
    assert!(
        mp3_meta.comment.is_none(),
        "raw 163 key must not leak as public comment"
    );

    assert_eq!(normalize_gain_db("-6.52 dB"), Some(-6.52));
    assert_eq!(normalize_r128_gain_db("-2304"), Some(-9.0));
    assert_eq!(normalize_r128_gain_db("-9"), Some(-9.0));
    let gains = loudness_gain_values(-14.0, -1.0);
    assert_eq!(gains.replay_gain2_db, -4.0);
    assert_eq!(gains.r128_db, -9.0);
    assert_eq!(gains.r128_q78, -2304);
}

#[test]
fn tag_writer_commits_rolls_back_and_recovers_crash_journal() {
    let dir = tempdir().unwrap();
    let backup_root = dir.path().join("tag-backups");
    let f1 = dir.path().join("one.mp3");
    let f2 = dir.path().join("two.mp3");
    fs::write(&f1, build_minimal_mp3_bytes()).unwrap();
    fs::write(&f2, build_minimal_mp3_bytes()).unwrap();

    // Seed initial tags on f1
    write_tags_direct(
        &f1,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Original One".into()),
            artists: TagFieldUpdate::Set(vec!["Initial Artist".into()]),
            ..Default::default()
        },
    )
    .unwrap();
    let f1_original_bytes = fs::read(&f1).unwrap();

    // 1. Successful batch + undo
    let res = write_tags_batch_with_rollback(
        &backup_root,
        &[
            TagWriteItem {
                file_path: f1.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Updated One".into()),
                    artists: TagFieldUpdate::Set(vec!["A1".into(), "A2".into()]),
                    album: TagFieldUpdate::Set("Shared Album".into()),
                    album_artists: TagFieldUpdate::Set(vec!["Album Artist".into()]),
                    track_number: TagFieldUpdate::Set(4),
                    disc_number: TagFieldUpdate::Set(2),
                    year: TagFieldUpdate::Set(2025),
                    genres: TagFieldUpdate::Set(vec!["Ambient".into(), "Electronic".into()]),
                    composer: TagFieldUpdate::Set("Composer X".into()),
                    conductor: TagFieldUpdate::Set("Conductor Y".into()),
                    comment: TagFieldUpdate::Set("Clean note".into()),
                    bpm: TagFieldUpdate::Set(128.0),
                    initial_key: TagFieldUpdate::Set("Am".into()),
                    isrc: TagFieldUpdate::Set("USABC2500001".into()),
                    lyricist: TagFieldUpdate::Set("Lyricist Z".into()),
                    work: TagFieldUpdate::Set("Symphony".into()),
                    movement: TagFieldUpdate::Set("Allegro".into()),
                    disc_subtitle: TagFieldUpdate::Set("Bonus Disc".into()),
                    cover: TagCoverUpdate::Replace {
                        data: minimal_1x1_png(),
                        mime_type: Some("image/png".into()),
                    },
                },
            },
            TagWriteItem {
                file_path: f2.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Updated Two".into()),
                    ..Default::default()
                },
            },
        ],
    )
    .unwrap();
    assert!(!res.rolled_back);
    assert_eq!(res.state, TagWriteJournalState::Completed);

    let read_f1 = read_audio_metadata(&f1, true).unwrap();
    assert_eq!(read_f1.title, "Updated One");
    assert_eq!(read_f1.composer.as_deref(), Some("Composer X"));
    assert_eq!(read_f1.initial_key.as_deref(), Some("Am"));
    assert_eq!(read_f1.isrc.as_deref(), Some("USABC2500001"));
    assert_eq!(read_f1.lyricist.as_deref(), Some("Lyricist Z"));
    assert_eq!(read_f1.disc_subtitle.as_deref(), Some("Bonus Disc"));
    assert_eq!(read_f1.movement.as_deref(), Some("Allegro"));
    assert_eq!(read_f1.bpm, Some(128.0));
    assert!(read_f1.cover.is_some());

    // Explicit undo restores original bytes
    let undone = restore_tags_from_backup(&backup_root, std::slice::from_ref(&f1)).unwrap();
    assert_eq!(undone[0].status, TagOperationStatus::RolledBack);
    assert_eq!(fs::read(&f1).unwrap(), f1_original_bytes);

    // 2. Mid-batch failure triggers reverse-order rollback
    let bad_file = dir.path().join("corrupt.mp3");
    fs::write(&bad_file, b"not an mp3 audio file").unwrap();
    let rollback_res = write_tags_batch_with_rollback(
        &backup_root,
        &[
            TagWriteItem {
                file_path: f1.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Should Be Rolled Back".into()),
                    ..Default::default()
                },
            },
            TagWriteItem {
                file_path: bad_file.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Fails".into()),
                    ..Default::default()
                },
            },
        ],
    )
    .unwrap();
    assert!(rollback_res.rolled_back);
    assert_eq!(rollback_res.state, TagWriteJournalState::RolledBack);
    assert_eq!(fs::read(&f1).unwrap(), f1_original_bytes);

    // 3. Simulated crash while state == Writing triggers startup recovery
    let crashed_backup = tag_backup_path(&backup_root, &f1);
    fs::write(&crashed_backup, &f1_original_bytes).unwrap();
    write_tags_direct(
        &f1,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Dirty Uncommitted".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let crash_journal = TagWriteJournal {
        version: 2,
        batch_id: "crashed-batch".into(),
        state: TagWriteJournalState::Writing,
        created_at: "2026-11-18T00:00:00Z".into(),
        updated_at: "2026-11-18T00:00:00Z".into(),
        entries: vec![TagWriteJournalEntry {
            file_path: f1.to_string_lossy().to_string(),
            backup_path: crashed_backup.to_string_lossy().to_string(),
            status: TagWriteEntryStatus::Written,
            error: None,
        }],
    };
    fs::write(
        tag_journal_path(&backup_root),
        serde_json::to_string(&crash_journal).unwrap(),
    )
    .unwrap();

    // New batch must be refused until crash recovery runs
    assert!(
        write_tags_batch_with_rollback(
            &backup_root,
            &[TagWriteItem {
                file_path: f2.clone(),
                tags: TagWriteInput::default(),
            }]
        )
        .is_err()
    );

    let recovered = recover_interrupted_tag_writes(&backup_root)
        .unwrap()
        .unwrap();
    assert!(recovered.rolled_back);
    assert_eq!(fs::read(&f1).unwrap(), f1_original_bytes);

    // 4. Input & cover validation bounds
    assert!(validate_cover_image(&minimal_1x1_jpeg_header(), Some("image/jpeg")).is_ok());
    assert!(validate_cover_image(b"not-an-image", None).is_err());
    assert!(
        validate_tag_write_input(&TagWriteInput {
            bpm: TagFieldUpdate::Set(1000.0),
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn cue_decoding_pregap_security_and_directory_index_work() {
    let mut gb_cue = Vec::from(b"TITLE \"".as_slice());
    gb_cue.extend_from_slice(&[0x94, 0x39, 0xFC, 0x36]); // GB18030 4-byte emoji 😀
    gb_cue.extend_from_slice(
        b"\"\nREM DISCSUBTITLE \"Disc One\"\nREM DATE 2004\nREM GENRE \"Classical\"\nREM REPLAYGAIN_ALBUM_GAIN -5.50 dB\nFILE \"disc.flac\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nPREGAP 00:02:00\nINDEX 01 01:00:00\n",
    );

    let parsed = decode_and_parse_cue(&gb_cue).unwrap();
    assert_eq!(parsed.encoding, CueEncoding::Gb18030);
    assert_eq!(parsed.title.as_deref(), Some("😀"));
    assert_eq!(parsed.disc_subtitle.as_deref(), Some("Disc One"));
    assert_eq!(parsed.replay_gain.replay_gain_album_gain_db, Some(-5.5));

    let dir = tempdir().unwrap();
    let audio = dir.path().join("disc.flac");
    let cue = dir.path().join("disc.cue");
    fs::write(&audio, b"fixture").unwrap();
    fs::write(&cue, &gb_cue).unwrap();

    let tracks = resolve_cue_tracks(
        &parsed,
        &cue,
        &audio,
        120.0,
        &CueBaseTrackMetadata {
            title: None,
            artist: Some("Artist".into()),
            album: None,
            album_artist: None,
            disc_subtitle: None,
            date: None,
            genre: None,
            replay_gain: ReplayGainTags {
                r128_album_gain_db: Some(-6.0),
                ..Default::default()
            },
        },
    );
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[1].cue_range.pregap_seconds, 2.0);
    assert_eq!(tracks[1].cue_range.virtual_pregap_seconds, 2.0);
    assert_eq!(tracks[1].cue_range.source_pregap_seconds, 0.0);
    assert_eq!(tracks[1].duration_seconds, 62.0);
    assert_eq!(tracks[1].source_duration_seconds, 60.0);
    assert_eq!(tracks[1].replay_gain.replay_gain_album_gain_db, Some(-5.5));
    assert_eq!(tracks[1].replay_gain.r128_album_gain_db, Some(-6.0));
    assert_eq!(
        stable_cue_track_id(&audio, &cue, 1),
        stable_cue_track_id(&audio, &cue, 1)
    );
    assert!(tracks[0].id.starts_with("local:cue:"));

    // Security containment
    assert!(resolve_cue_audio_path(dir.path(), "../outside.flac", &[".flac"]).is_err());
    assert!(resolve_cue_audio_path(dir.path(), "inside.txt", &[".flac"]).is_err());
    assert!(resolve_cue_audio_path(dir.path(), "disc.flac", &[".flac"]).is_ok());

    // Directory index memoization across multiple tracks
    let idx_dir = tempdir().unwrap();
    for i in 0..8 {
        fs::write(idx_dir.path().join(format!("{i}.flac")), b"f").unwrap();
        fs::write(
            idx_dir.path().join(format!("{i}.cue")),
            format!(
                "FILE \"{i}.flac\" WAVE\nTRACK 01 AUDIO\nTITLE \"T {i}\"\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 00 00:59:00\nINDEX 01 01:00:00\n"
            ),
        )
        .unwrap();
    }
    let mut index = CueDirectoryIndex::new(&[".flac"]);
    for i in 0..8 {
        let ap = idx_dir.path().join(format!("{i}.flac"));
        let derived = index
            .derive(
                &ap,
                120.0,
                &CueBaseTrackMetadata {
                    title: None,
                    artist: None,
                    album: None,
                    album_artist: None,
                    disc_subtitle: None,
                    date: None,
                    genre: None,
                    replay_gain: ReplayGainTags::default(),
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(derived[1].cue_range.source_pregap_seconds, 1.0);
    }
    assert_eq!(index.metrics.directory_reads, 1);
    assert_eq!(index.metrics.cue_reads, 8);
}

#[test]
fn external_playlist_formats_and_portable_paths_work() {
    assert_eq!(
        normalize_portable_library_path("D://Music\\\\Album/One.flac"),
        r"d:\music\album\one.flac"
    );
    assert_eq!(
        normalize_portable_library_path("/Music/Case/One.flac"),
        r"\Music\Case\One.flac"
    );
    assert_eq!(reverse_playlist_path("emoji-🌙.flac"), "calf.🌙-ijome");

    // M3U8 rejects invalid UTF-8 & HLS manifests
    assert!(parse_external_playlist_bytes(&[0xFF, 0xFE, 0x00, 0xD8], "bad.m3u8", None).is_ok());
    assert!(parse_external_playlist_bytes(&[0xC3, 0x28], "bad.m3u8", None).is_err());
    assert!(
        parse_external_playlist_bytes(b"#EXTM3U\n#EXT-X-VERSION:3\nchunk.ts\n", "hls.m3u8", None)
            .is_err()
    );

    let m3u = parse_external_playlist_bytes(
        b"#EXTM3U\n#PLAYLIST:Evening\n#EXTINF:215,Artist A - Song B\nsub/track.flac\n",
        "list.m3u",
        Some(Path::new("C:/Music/list.m3u")),
    )
    .unwrap();
    assert_eq!(m3u.name, "Evening");
    assert_eq!(m3u.songs[0].artist.as_deref(), Some("Artist A"));
    assert_eq!(m3u.songs[0].title.as_deref(), Some("Song B"));
    assert_eq!(m3u.songs[0].locations[0], r"C:\Music\sub\track.flac");

    // PLS
    let pls = parse_external_playlist_bytes(
        b"[playlist]\nFile1=song.mp3\nTitle1=A - B\nLength1=180\nNumberOfEntries=1\n",
        "mix.pls",
        None,
    )
    .unwrap();
    assert_eq!(pls.songs[0].duration, Some(180.0));

    // XSPF + security check
    assert!(
        parse_external_playlist_bytes(
            br#"<!DOCTYPE foo [<!ENTITY x SYSTEM "file:///c:/boot.ini">]><playlist/>"#,
            "bad.xspf",
            None,
        )
        .is_err()
    );
    let xspf = parse_external_playlist_bytes(
        br#"<playlist><title>X</title><trackList><track><location>a.flac</location><title>S</title><creator>C</creator><duration>120000</duration></track></trackList></playlist>"#,
        "ok.xspf",
        None,
    )
    .unwrap();
    assert_eq!(xspf.songs[0].duration, Some(120.0));

    // WPL smart query rejection vs normal seq
    assert!(
        parse_external_playlist_bytes(
            br#"<smil><body><seq><querySet/></body></smil>"#,
            "q.wpl",
            None
        )
        .is_err()
    );
    let wpl = parse_external_playlist_bytes(
        br#"<smil><head><title>W</title></head><body><seq><media src="a.mp3"/></seq></body></smil>"#,
        "ok.wpl",
        None,
    )
    .unwrap();
    assert_eq!(wpl.songs.len(), 1);

    // KGL (Kugou) + CSV Chinese aliases + Spotify URI
    let kgl = parse_external_playlist_bytes(
        br#"<List ListName="Kugou"><File><FileName>Jay - Sunny.flac</FileName><FilePath>D:\Music\</FilePath><Duration>210000</Duration></File></List>"#,
        "kg.kgl",
        None,
    )
    .unwrap();
    assert_eq!(kgl.songs[0].title.as_deref(), Some("Sunny"));

    let csv = parse_external_playlist_bytes(
        "歌名,歌手,时长,路径\n\"Hello, World\",Singer,03:30,https://open.spotify.com/track/123456\n"
            .as_bytes(),
        "list.csv",
        None,
    )
    .unwrap();
    assert_eq!(csv.songs[0].title.as_deref(), Some("Hello, World"));
    assert_eq!(csv.songs[0].duration, Some(210.0));
    assert_eq!(csv.songs[0].platform_id.as_deref(), Some("123456"));
}

#[test]
fn five_pass_exclusive_duplicate_waterfall_and_plans_work() {
    let dir = tempdir().unwrap();
    let f_a = dir.path().join("hash1.bin");
    let f_b = dir.path().join("hash2.bin");
    let f_c = dir.path().join("diff.bin");
    fs::write(&f_a, b"identical-audio-content-123456").unwrap();
    fs::write(&f_b, b"identical-audio-content-123456").unwrap();
    fs::write(&f_c, b"different-audio-content-999999").unwrap();

    let base = |id: &str, file_path: String| DuplicateCandidate {
        id: id.into(),
        file_path,
        sub_track: None,
        cue_range: None,
        title: "Unique".into(),
        artist: "Nobody".into(),
        album: "None".into(),
        duration: 180.0,
        size: 30,
        sample_rate: Some(44100),
        bitrate: Some(320_000),
        format: Some("FLAC".into()),
        content_hash: None,
        audio_fingerprint: None,
    };

    let candidates = vec![
        // Tier 1: Path
        DuplicateCandidate {
            title: "Shared Title".into(),
            artist: "Shared Artist".into(),
            album: "Shared Album".into(),
            ..base("p1", r"C:\Music\Same.flac".into())
        },
        DuplicateCandidate {
            title: "Shared Title".into(),
            artist: "Shared Artist".into(),
            album: "Shared Album".into(),
            ..base("p2", "c:/music/Same.flac".into())
        },
        // Tier 2: ContentHash
        base("h1", f_a.to_string_lossy().into()),
        base("h2", f_b.to_string_lossy().into()),
        // Tier 3: Verified acoustic fingerprint
        DuplicateCandidate {
            size: 123,
            audio_fingerprint: Some(AcousticFingerprint {
                algorithm: "chromaprint-v1".into(),
                value: "fp-verified".into(),
                evidence: Some(AcousticFingerprintEvidence::VerifiedAcoustic),
            }),
            ..base("a1", r"C:\x1.flac".into())
        },
        DuplicateCandidate {
            size: 456,
            audio_fingerprint: Some(AcousticFingerprint {
                algorithm: "chromaprint-v1".into(),
                value: "fp-verified".into(),
                evidence: Some(AcousticFingerprintEvidence::VerifiedAcoustic),
            }),
            ..base("a2", r"C:\x2.flac".into())
        },
        // Tier 4: MetadataCandidate (0.5s quantized)
        DuplicateCandidate {
            duration: 200.1,
            size: 5_000_000,
            ..base("m1", r"C:\m1.flac".into())
        },
        DuplicateCandidate {
            duration: 200.2,
            size: 5_000_000,
            ..base("m2", r"C:\m2.flac".into())
        },
        // Tier 5: LogicalTrack
        DuplicateCandidate {
            duration: 150.1,
            size: 1000,
            format: Some("MP3".into()),
            title: "  My   Song  ".into(),
            artist: "Jay Chou".into(),
            album: "Album X".into(),
            ..base("l1", r"C:\l1.mp3".into())
        },
        DuplicateCandidate {
            duration: 150.2,
            size: 2000,
            format: Some("FLAC".into()),
            title: "my song".into(),
            artist: "jay chou".into(),
            album: "album x".into(),
            ..base("l2", r"C:\l2.flac".into())
        },
    ];

    let result = detect_duplicates(&candidates, DuplicateDetectionOptions::default());
    assert_eq!(result.groups.len(), 5);
    assert_eq!(result.groups[0].kind, DuplicateEvidenceKind::Path);
    assert_eq!(result.groups[0].confidence, DuplicateConfidence::Exact);
    assert_eq!(result.groups[1].kind, DuplicateEvidenceKind::ContentHash);
    assert_eq!(
        result.groups[2].kind,
        DuplicateEvidenceKind::AudioFingerprint
    );
    assert_eq!(result.groups[2].confidence, DuplicateConfidence::Probable);
    assert_eq!(
        result.groups[3].kind,
        DuplicateEvidenceKind::MetadataCandidate
    );
    assert_eq!(result.groups[4].kind, DuplicateEvidenceKind::LogicalTrack);
    assert_eq!(result.groups[4].confidence, DuplicateConfidence::Possible);

    for plan in &result.suggestions {
        assert_eq!(plan.keep_id, None);
        assert!(plan.affected_ids.is_empty());
        assert!(plan.requires_confirmation);
        assert!(!plan.destructive);
    }
}

#[test]
fn lyrics_local_square_word_timestamps_preserve_first_word_and_explicit_ends() {
    let dir = tempdir().unwrap();
    let audio = dir.path().join("song.mp3");
    fs::write(
        audio.with_extension("lrc"),
        "[tool:LDDC]\r\n[offset:0]\r\n\r\n\
         [00:31.254]甲[00:31.445]乙[00:34.131]丙[00:34.698]\r\n\
         [00:34.898]丁[00:35.121]\r\n",
    )
    .unwrap();
    let raw = load_local_lyrics(&audio).unwrap();
    let lines = build_lyric_lines(Some(&raw), None, None);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].text, "甲乙丙");
    assert_eq!(lines[0].time, Some(31.254));
    assert_eq!(lines[0].end_time, Some(34.698));
    let words = lines[0].words.as_ref().unwrap();
    assert_eq!(
        words
            .iter()
            .map(|w| (w.text.as_str(), w.time, w.end_time))
            .collect::<Vec<_>>(),
        [
            ("甲", 31.254, Some(31.445)),
            ("乙", 31.445, Some(34.131)),
            ("丙", 34.131, Some(34.698)),
        ]
    );
    assert_eq!(lines[1].words.as_ref().unwrap().len(), 1);
    assert_eq!(lines[1].end_time, Some(35.121));
    let plain = twilight_media::lyrics::parse_plain_lyric_lines(&raw);
    assert_eq!(plain[0].text, "甲乙丙");
    let untimed = twilight_media::lyrics::parse_plain_lyric_lines("Meet at [12:34]");
    assert_eq!(untimed[0].text, "Meet at [12:34]");
}

#[test]
fn lyrics_inline_word_times_are_distinct_from_repeated_line_prefixes() {
    let lines = parse_timed_lrc(
        "[00:01][00:12]Chorus [live]\n\
         [00:08]<00:08.1>One <00:08.50>two<00:09>\n\
         [00:05]Blue [00:05.50]sky\n\
         [00:05]蓝天",
    );
    assert_eq!(lines.len(), 5);
    for i in [0, 4] {
        assert_eq!(lines[i].text, "Chorus [live]");
        assert!(lines[i].words.is_none());
    }
    assert_eq!((lines[0].time, lines[4].time), (1.0, 12.0));
    assert_eq!(lines[1].text, "Blue sky");
    let words = lines[1].words.as_ref().unwrap();
    assert_eq!(words[0].text, "Blue ");
    assert_eq!((words[1].time, words[1].end_time), (5.5, Some(8.0)));
    assert_eq!(lines[3].text, "One two");
    let words = lines[3].words.as_ref().unwrap();
    assert_eq!(words.len(), 2);
    assert_eq!((words[0].time, words[1].end_time), (8.1, Some(9.0)));
}

#[test]
fn lyrics_netease_untimed_credits_preserve_the_song_and_layer_alignment() {
    let credit = r#"{"c":[{"tx":"作曲: "},{"tx":"Paperman","li":"cover.jpg","or":"orpheus://artist"}]}"#;
    let raw = format!("{credit}\n{}\nFirst line\n{{chorus}}", credit.replace("作曲", "编曲"));
    let lines = build_lyric_lines(Some(&raw), Some("曲\n编\n第一行\n副歌"), None);
    assert!(lines.iter().all(|line| !line.timed && line.time.is_none()));
    assert_eq!(
        lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(),
        ["作曲: Paperman", "编曲: Paperman", "First line", "{chorus}"]
    );
    assert_eq!(lines[2].translation.as_deref(), Some("第一行"));

    let timed = parse_timed_lrc(&format!("[00:02.50]{credit}\n[00:04]Verse"));
    assert_eq!(timed[0].text, "作曲: Paperman");
    assert_eq!(timed[0].time, 2.5);
}

#[test]
fn lyrics_multi_format_ttml_qrc_yrc_alignment_and_resolver_work() {
    // 1. Encoding cascade
    assert!(decode_lyrics(&vec![b'a'; MAX_LYRICS_BYTES + 1]).is_err());
    let mut gb_lrc = Vec::from(b"[00:01.00]".as_slice());
    gb_lrc.extend_from_slice(&[0x94, 0x39, 0xFC, 0x36]);
    assert_eq!(decode_lyrics(&gb_lrc).unwrap().text, "[00:01.00]😀");

    // 2. Voice tag & YRC + NetEase JSON credit
    let vtag = serialize_lyric_voice_tag(&LyricVoiceMetadata {
        role: LyricVoiceRole::Lead,
        lane: Some(LyricVoiceLane::Right),
        speaker: Some("Singer B".into()),
        group: Some("duet:1".into()),
    });
    assert!(vtag.contains("lane=right"));

    let yrc_raw =
        "{\"t\":-1,\"c\":[{\"tx\":\"作词: Vincent\"}]}\n[1000,2000](1000,500,0)你(1500,500,0)好\n";
    let yrc_lines = parse_yrc(yrc_raw);
    assert_eq!(yrc_lines.len(), 2);
    assert_eq!(yrc_lines[0].time, 0.0);
    assert_eq!(yrc_lines[0].text, "作词: Vincent");
    assert_eq!(yrc_lines[1].words.as_ref().unwrap().len(), 2);

    // 3. QQ QRC TripleDES + zlib + XML
    let qrc_xml = r#"<QrcInfos><Lyric_1 LyricType="1" LyricContent="[1000,1500]夜(1000,500)曲(1500,500)"/></QrcInfos>"#;
    let encrypted = encrypt_qrc_bytes(qrc_xml).unwrap();
    let hex: String = encrypted.iter().map(|b| format!("{b:02X}")).collect();
    let decrypted = decrypt_qrc_bytes(hex.as_bytes()).unwrap();
    let qrc_entries = parse_qrc_lyrics(&decrypted).unwrap();
    assert_eq!(qrc_entries[0].text, "夜曲");
    assert_eq!(qrc_entries[0].words.as_ref().unwrap()[1].time, 1.5);

    // 4. AMLL TTML (duet lanes + x-bg + translation + Latin word spaces)
    let ttml = r#"
    <tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal">
      <head><metadata><ttm:agent xml:id="v1" type="person"/><ttm:agent xml:id="v2" type="person"/></metadata></head>
      <body><div>
        <p begin="1.0s" end="3.0s" ttm:agent="v1" itunes:key="L1">
          <span begin="1.0s" end="1.5s">Hello</span><span begin="1.5s" end="2.5s">world</span>
          <span ttm:role="x-bg"><span begin="2.5s" end="3.0s">echo</span></span>
          <span ttm:role="x-translation">你好世界</span>
          <span ttm:role="x-roman">nihao shijie</span>
        </p>
        <p begin="1.15s" end="3.1s" ttm:agent="v2" itunes:key="L2">
          <span begin="1.15s" end="2.0s">Together</span>
        </p>
      </div></body>
    </tt>"#;
    let parsed_ttml = parse_amll_ttml(ttml).unwrap();
    assert_eq!(parsed_ttml.lines.len(), 2);
    assert_eq!(parsed_ttml.lines[0].text, "Hello world");
    assert_eq!(
        parsed_ttml.lines[0].translation.as_deref(),
        Some("你好世界")
    );
    assert_eq!(
        parsed_ttml.lines[0].romanization.as_deref(),
        Some("nihao shijie")
    );
    let v0 = parsed_ttml.lines[0].voices.as_ref().unwrap();
    assert_eq!(v0[0].lane, Some(LyricVoiceLane::Left));
    assert_eq!(v0[1].role, LyricVoiceRole::Background);
    let v1 = parsed_ttml.lines[1].voices.as_ref().unwrap();
    assert_eq!(v1[0].lane, Some(LyricVoiceLane::Right));
    assert_eq!(v0[0].group, v1[0].group); // Paired within 0.2s duet window

    // Enhanced LRC serialization round-trip
    let enhanced = serialize_enhanced_lrc(&[LyricLine {
        time: Some(1.0),
        end_time: None,
        text: "Hello world".into(),
        translation: None,
        romanization: None,
        timed: true,
        words: parsed_ttml.lines[0].words.clone(),
        row_key: None,
        voices: None,
    }]);
    let reparsed_enhanced = parse_timed_lrc(&enhanced);
    assert_eq!(reparsed_enhanced[0].words.as_ref().unwrap().len(), 2);

    // 5. Bilingual splitting + 1,500ms alignment
    let embedded = "[00:01.00]こんにちは\n[00:01.00]你好\n[00:05.00]さようなら\n[00:05.00]再见";
    let split = split_embedded_lyric_layers(&parse_timed_lrc(embedded));
    assert_eq!(split.original.len(), 2);
    assert_eq!(split.translation[0].text, "你好");

    let aligned = build_lyric_lines(
        Some("[00:10.00]First\n[00:20.00]Second"),
        Some("[00:11.40]第一行\n[00:21.60]超出容差"),
        None,
    );
    assert_eq!(aligned[0].translation.as_deref(), Some("第一行"));
    assert_eq!(aligned[1].translation, None);

    // 6. Sidecar atomic write + priority resolver
    let dir = tempdir().unwrap();
    let lrc_path = dir.path().join("song.lrc");
    fs::write(&lrc_path, "[00:01.00]Old").unwrap();
    let saved = write_lyrics_atomically(&lrc_path, "[00:01.00]New").unwrap();
    assert!(saved.backup_path.unwrap().exists());

    let resolved = resolve_lyrics_with_sources(ResolveLyricsInput {
        existing_lyrics: Some("[00:01.00]Manual".into()),
        existing_lyrics_source: Some(LyricSource::Manual),
        local_lyrics: Some("[00:01.00]Local".into()),
        amll_ttml: Some("<tt/>".into()),
        provider_lyrics: Some("Provider".into()),
        original_selection: Some(LyricLayerSourceSelection::Automatic),
        ..Default::default()
    });
    assert_eq!(resolved.lyrics.as_deref(), Some("[00:01.00]Manual"));
    assert_eq!(resolved.lyrics_source, Some(LyricSource::Manual));
}

#[test]
fn personal_backup_v1_v2_redaction_validation_and_merge_work() {
    assert!(valid_personal_export_options(
        &json!({ "domains": ["music", "playlists"] })
    ));
    assert!(!valid_personal_export_options(
        &json!({ "domains": ["music", "music"] })
    ));

    let mut music_doc = json!({
        "version": 1,
        "origin": "origin-a",
        "dictionaryVersion": 1,
        "records": Value::Object(empty_music_backup_records()),
    });
    assert!(validate_music_personal_backup(&music_doc));

    // Reject unknown privateCache field
    music_doc["records"]["privateCache"] = json!([]);
    assert!(!validate_music_personal_backup(&music_doc));
    music_doc["records"]
        .as_object_mut()
        .unwrap()
        .remove("privateCache");

    // Reject cyclic genre DAG
    music_doc["records"]["genres"] = json!([
        { "id": "g1", "parent_id": "g2" },
        { "id": "g2", "parent_id": "g1" }
    ]);
    assert!(!validate_music_personal_backup(&music_doc));
    music_doc["records"]["genres"] = json!([
        { "id": "g1", "parent_id": null },
        { "id": "g2", "parent_id": "g1" }
    ]);
    assert!(validate_music_personal_backup(&music_doc));

    // Redaction
    let redacted = redact_personal_backup_v2(&json!({
        "cover": "cover://cached",
        "coverSmall": "data:image/png;base64,AA==",
        "coverSource": "https://secret.test/img",
        "token": "abc",
        "title": "cover://song title"
    }));
    assert_eq!(redacted["cover"], Value::Null);
    assert_eq!(redacted["coverSmall"], "data:image/png;base64,AA==");
    assert!(redacted.get("coverSource").is_none());
    assert!(redacted.get("token").is_none());
    assert_eq!(redacted["title"], "cover://song title");

    // V2 envelope + playlists isDefault rules
    let v2_envelope = json!({
        "format": "twilight-personal-data",
        "version": 2,
        "createdAt": "2026-11-18T00:00:00Z",
        "data": {
            "music": music_doc,
            "playlists": [{ "id": "fav", "name": "收藏", "isDefault": true, "trackIds": [] }]
        }
    });
    assert!(validate_personal_backup(&v2_envelope));
    let mut bad_v2 = v2_envelope.clone();
    bad_v2["data"]["playlists"] = json!([{ "id": "fav", "isDefault": true, "trackIds": ["t1"] }]);
    assert!(!validate_personal_backup(&bad_v2));

    // Path roots & remapping
    let roots_doc = json!({
        "format": "twilight-personal-data",
        "version": 2,
        "createdAt": "2026-11-18T00:00:00Z",
        "data": {
            "music": {
                "version": 1,
                "origin": "o",
                "dictionaryVersion": 1,
                "records": {
                    "sources": [
                        { "id": "1", "source_key": "[\"local\",\"C:/Music/Album/a.flac\"]" },
                        { "id": "2", "source_key": "[\"local\",\"c:/music/Other/b.flac\"]" }
                    ]
                }
            }
        }
    });
    let roots = personal_backup_path_roots(&roots_doc);
    assert_eq!(roots.roots, vec!["C:/Music"]);

    let remapped = remap_personal_paths(
        &json!({ "filePath": r"C:\Music\Album\a.flac" }),
        &[PathMapping {
            from: "C:/Music".into(),
            to: "D:/Audio".into(),
        }],
    );
    assert_eq!(remapped["filePath"], "D:/Audio/Album/a.flac");

    // Preview + keep-local vs use-backup merge + history union
    let local_pl = json!([{ "id": "p1", "name": "Local Name" }]);
    let backup_pl = json!([{ "id": "p1", "name": "Backup Name" }, { "id": "p2", "name": "New" }]);
    let merged_keep = merge_personal_domain(
        "playlists",
        Some(&local_pl),
        &backup_pl,
        MergeConflictPolicy::KeepLocal,
    )
    .unwrap();
    assert_eq!(merged_keep[0]["name"], "Local Name");
    assert_eq!(merged_keep.as_array().unwrap().len(), 2);

    let merged_use = merge_personal_domain(
        "playlists",
        Some(&local_pl),
        &backup_pl,
        MergeConflictPolicy::UseBackup,
    )
    .unwrap();
    assert_eq!(merged_use[0]["name"], "Backup Name");

    let h_union = merge_music_history_union(
        &[json!({ "event_id": "[\"a\",\"ratingHistory\",1]" })],
        &[
            json!({ "event_id": "[\"a\",\"ratingHistory\",1]" }),
            json!({ "event_id": "[\"b\",\"ratingHistory\",1]" }),
        ],
    );
    assert_eq!(h_union.len(), 2);

    let mut local_map = Map::new();
    local_map.insert("playlists".into(), local_pl);
    let preview = preview_personal_backup(&v2_envelope, &local_map).unwrap();
    assert_eq!(preview.version, 2);
}

fn build_minimal_flac_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    // Metadata block header: last block (0x80) + STREAMINFO (0), length = 34
    out.push(0x80);
    out.extend_from_slice(&[0x00, 0x00, 0x22]);
    let mut streaminfo = [0u8; 34];
    // min_block_size = 4096, max_block_size = 4096
    streaminfo[0..2].copy_from_slice(&4096u16.to_be_bytes());
    streaminfo[2..4].copy_from_slice(&4096u16.to_be_bytes());
    // sample rate 44100 (20 bits), 2 channels (1 << 1..), 16 bps -> bits 12..14
    let sr_ch_bps: u32 = (44_100u32 << 12) | ((2 - 1) << 9) | ((16 - 1) << 4);
    let packed = sr_ch_bps.to_be_bytes();
    streaminfo[10..14].copy_from_slice(&packed);
    out.extend_from_slice(&streaminfo);
    // Minimal dummy audio frame marker
    out.extend_from_slice(&[0xFF, 0xF8, 0x00, 0x00]);
    out
}

#[test]
fn flac_utf8_tags_keep_latin_accents() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("accents.flac");
    fs::write(&path, build_minimal_flac_bytes()).unwrap();
    let res = write_tags_batch_with_rollback(
        &dir.path().join("bak"),
        &[TagWriteItem {
            file_path: path.clone(),
            tags: TagWriteInput {
                title: TagFieldUpdate::Set("Über den Dächern".into()),
                artists: TagFieldUpdate::Set(vec!["Björk".into(), "João Gilberto".into()]),
                album: TagFieldUpdate::Set("Été à Málaga".into()),
                album_artists: TagFieldUpdate::Set(vec!["Müller".into()]),
                genres: TagFieldUpdate::Set(vec!["Música latina".into(), "Électro".into()]),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert_eq!(res.state, TagWriteJournalState::Completed);
    let meta = read_audio_metadata(&path, false).unwrap();
    assert_eq!(meta.title, "Über den Dächern");
    assert_eq!(meta.artists, ["Björk", "João Gilberto"]);
    assert_eq!(meta.artist, "Björk; João Gilberto");
    assert_eq!(meta.album, "Été à Málaga");
    assert_eq!(meta.album_artists, ["Müller"]);
    assert_eq!(meta.genres, ["Música latina", "Électro"]);
    assert_eq!(meta.genre.as_deref(), Some("Música latina"));
}

#[test]
fn flac_vorbis_fractional_bpm_clear_and_utf16_wav_work() {
    let dir = tempdir().unwrap();
    let backup_root = dir.path().join("bak");
    let flac_path = dir.path().join("demo.flac");
    fs::write(&flac_path, build_minimal_flac_bytes()).unwrap();

    let res = write_tags_batch_with_rollback(
        &backup_root,
        &[TagWriteItem {
            file_path: flac_path.clone(),
            tags: TagWriteInput {
                title: TagFieldUpdate::Set("FLAC Piece".into()),
                artists: TagFieldUpdate::Set(vec!["Singer 1".into(), "Singer 2".into()]),
                genres: TagFieldUpdate::Set(vec!["Jazz".into(), "Fusion".into()]),
                bpm: TagFieldUpdate::Set(124.5),
                cover: TagCoverUpdate::Replace {
                    data: minimal_1x1_png(),
                    mime_type: Some("image/png".into()),
                },
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert_eq!(res.state, TagWriteJournalState::Completed);

    let meta = read_audio_metadata(&flac_path, true).unwrap();
    assert_eq!(meta.title, "FLAC Piece");
    assert_eq!(meta.artists, vec!["Singer 1", "Singer 2"]);
    assert_eq!(meta.genres, vec!["Jazz", "Fusion"]);
    assert_eq!(meta.bpm, Some(124.5));
    assert!(meta.cover.is_some());

    // Clear fields & remove backup
    write_tags_direct(
        &flac_path,
        &TagWriteInput {
            bpm: TagFieldUpdate::Clear,
            cover: TagCoverUpdate::Clear,
            ..Default::default()
        },
    )
    .unwrap();
    let cleared = read_audio_metadata(&flac_path, true).unwrap();
    assert_eq!(cleared.bpm, None);
    assert!(cleared.cover.is_none());

    assert!(tag_backup_path(&backup_root, &flac_path).exists());
    clear_tag_backup(&backup_root, &flac_path).unwrap();
    assert!(!tag_backup_path(&backup_root, &flac_path).exists());

    // UTF-16LE BOM WAV text decode
    let mut utf16 = vec![0xFF, 0xFE];
    for unit in "夜曲".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    assert_eq!(decode_wave_text(&utf16).as_deref(), Some("夜曲"));
}

#[test]
fn apple_plist_asx_txt_and_sidecar_lyrics_projection_work() {
    let plist_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>Tracks</key><dict>
    <key>1</key><dict>
      <key>Name</key><string>First Track</string>
      <key>Artist</key><string>Artist One</string>
      <key>Total Time</key><integer>180000</integer>
      <key>Location</key><string>file:///C:/Music/one.flac</string>
    </dict>
  </dict>
  <key>Playlists</key><array>
    <dict><key>Name</key><string>Library</string><key>Master</key><true/></dict>
    <dict><key>Name</key><string>Favorites</string><key>Playlist Items</key><array>
      <dict><key>Track ID</key><integer>1</integer></dict>
    </array></dict>
  </array>
</dict></plist>"#;
    let plist_doc = parse_external_playlist_bytes(plist_xml, "Library.xml", None).unwrap();
    assert_eq!(plist_doc.name, "Favorites");
    assert_eq!(plist_doc.playlists.as_ref().unwrap().len(), 1);
    assert_eq!(plist_doc.songs[0].locations[0], r"C:\Music\one.flac");

    assert!(
        parse_external_playlist_bytes(
            br#"<asx><entryref href="nested.asx"/></asx>"#,
            "bad.asx",
            None
        )
        .is_err()
    );
    let asx = parse_external_playlist_bytes(
        br#"<asx><title>Stream</title><entry><title>Song</title><author>Band</author><ref href="track.mp3"/></entry></asx>"#,
        "ok.asx",
        None,
    )
    .unwrap();
    assert_eq!(asx.songs[0].artist.as_deref(), Some("Band"));

    let txt = parse_external_playlist_bytes(b"# comment\ntrack1.mp3\n", "raw.txt", None).unwrap();
    assert_eq!(txt.songs.len(), 1);

    let dir = tempdir().unwrap();
    let audio = dir.path().join("theme.flac");
    fs::write(&audio, b"stub").unwrap();
    fs::write(dir.path().join("theme.lrc"), "[00:01.00]Orig").unwrap();
    fs::write(dir.path().join("theme_trans.lrc"), "[00:01.00]翻译").unwrap();
    fs::write(dir.path().join("theme_roma.lrc"), "[00:01.00]roma").unwrap();
    assert_eq!(load_local_lyrics(&audio).as_deref(), Some("[00:01.00]Orig"));
    assert_eq!(
        load_local_companion_lyrics(&audio, "_trans").as_deref(),
        Some("[00:01.00]翻译")
    );
    assert_eq!(
        load_local_companion_lyrics(&audio, "_roma").as_deref(),
        Some("[00:01.00]roma")
    );

    assert!(validate_imported_lyrics(Path::new("bad.wav"), "[00:01.00]hi").is_err());
    assert!(validate_imported_lyrics(Path::new("no_ts.lrc"), "just plain text").is_err());
    assert!(validate_imported_lyrics(Path::new("ok.lrc"), "\u{FEFF}[00:01.00]hi").is_ok());

    let mut mgmt: twilight_media::lyrics::LyricsManagementDocument = default_lyrics_management();
    mgmt.show_translation = false;
    let line = LyricLine {
        time: Some(1.0),
        end_time: None,
        text: "Original".into(),
        translation: Some("Hidden".into()),
        romanization: Some("Romaji".into()),
        timed: true,
        words: None,
        row_key: None,
        voices: None,
    };
    let disp = project_lyric_display(&line, &mgmt);
    assert_eq!(disp.text, "Original");
    assert_eq!(disp.translation, None);
    assert_eq!(disp.romanization, None);

    let projected = project_managed_lyrics(
        ManagedLyricsProjection {
            original: Some("Auto".into()),
            translation: Some("AutoTr".into()),
            romanization: None,
            original_source: Some(LyricSource::Amll),
            translation_source: Some(LyricSource::Provider),
            romanization_source: None,
        },
        Some(&LyricTrackOverride {
            offset_ms: 0,
            source: LyricSourcePreference::Manual,
            original_selection: None,
            translation_selection: Some(LyricLayerSourceSelection::Automatic),
            romanization_selection: None,
            original: Some("Manual Text".into()),
            translation: None,
            romanization: None,
            updated_at: "2026-11-18T00:00:00Z".into(),
        }),
    );
    assert_eq!(projected.original.as_deref(), Some("Manual Text"));
    assert_eq!(projected.original_source, Some(LyricSource::Manual));
    assert_eq!(projected.translation.as_deref(), Some("AutoTr"));
}

#[test]
fn backup_v1_rejects_music_and_invalid_artwork_urls() {
    let mut records = empty_music_backup_records();
    records.insert(
        "entities".into(),
        json!([{ "id": "ent-1", "kind": "recording", "identity": "manual" }]),
    );
    records.insert(
        "artworkOverrides".into(),
        json!([{
            "entity_id": "ent-1",
            "payload": r#"{"mode":"value","dataUrl":"https://remote.invalid/cover.png"}"#
        }]),
    );
    let bad_music = json!({
        "version": 1,
        "origin": "o",
        "dictionaryVersion": 1,
        "records": records
    });
    assert!(!validate_music_personal_backup(&bad_music));

    let v1_with_music = json!({
        "format": "twilight-personal-data",
        "version": 1,
        "createdAt": "2026-11-18T00:00:00Z",
        "data": {
            "music": {
                "version": 1,
                "origin": "o",
                "dictionaryVersion": 1,
                "records": Value::Object(empty_music_backup_records())
            }
        }
    });
    assert!(!validate_personal_backup(&v1_with_music));
}

#[test]
fn sidecar_limits_apply_to_original_and_companions_without_masking_empty_fallback() {
    use twilight_media::lyrics::encoding::MAX_LYRICS_BYTES;
    use twilight_media::lyrics::resolver::{load_local_lyrics,load_local_companion_lyrics};
    let dir=tempfile::tempdir().unwrap();
    let song=dir.path().join("song.wav");
    for suffix in ["","_trans","_roma"]{
        let path=dir.path().join(format!("song{suffix}.lrc"));
        std::fs::write(&path, vec![b'x';MAX_LYRICS_BYTES+1]).unwrap();
        let read=||if suffix.is_empty(){load_local_lyrics(&song)}else{load_local_companion_lyrics(&song,suffix)};
        assert!(read().is_none());
        std::fs::write(path,"[00:00]content").unwrap();assert_eq!(read().as_deref(),Some("[00:00]content"));
    }
}

#[test]
fn secondary_tags_never_merge_into_the_primary_and_follow_tag_edits() {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::tag::{Accessor, ItemKey, Tag, TagExt, TagType};
    use twilight_media::audio_formats::read_wave_metadata;

    let dir = tempdir().unwrap();
    // A WAV whose RIFF INFO was written lossily by another tool beside a good ID3v2 tag.
    let wav = dir.path().join("cinema.wav");
    fs::write(
        &wav,
        build_riff_wav_with_info(&[(b"INAM", b"???"), (b"IART", b"???"), (b"IPRD", b"???/???")]),
    )
    .unwrap();
    let mut id3 = Tag::new(TagType::Id3v2);
    id3.set_title("シネマ".into());
    id3.set_artist("Vivid BAD SQUAD".into());
    id3.set_album("RAD DOGS/シネマ".into());
    id3.save_to_path(&wav, WriteOptions::default()).unwrap();

    let meta = read_audio_metadata(&wav, false).unwrap();
    assert_eq!(meta.title, "シネマ");
    assert_eq!(meta.artist, "Vivid BAD SQUAD");
    assert_eq!(meta.album, "RAD DOGS/シネマ");

    write_tags_direct(
        &wav,
        &TagWriteInput {
            title: TagFieldUpdate::Set("シネマ (2024)".into()),
            artists: TagFieldUpdate::Set(vec!["Vivid BAD SQUAD".into()]),
            ..Default::default()
        },
    )
    .unwrap();
    let meta = read_audio_metadata(&wav, false).unwrap();
    assert_eq!(meta.title, "シネマ (2024)");
    assert_eq!(meta.artist, "Vivid BAD SQUAD");
    let info = read_wave_metadata(&wav).unwrap().unwrap();
    assert_eq!(info.title.as_deref(), Some("シネマ (2024)"), "RIFF INFO follows the edit");
    assert_eq!(info.artist.as_deref(), Some("Vivid BAD SQUAD"));
    assert_eq!(info.album.as_deref(), Some("???/???"), "untouched fields stay as they were");

    // ID3v1 holds Latin-1 only: a stale value it cannot represent is cleared, never "???".
    let mp3 = dir.path().join("v1.mp3");
    let mut bytes = build_minimal_mp3_bytes();
    let mut v1 = [0u8; 128];
    v1[..3].copy_from_slice(b"TAG");
    v1[3..6].copy_from_slice(b"Old");
    v1[33..36].copy_from_slice(b"Old");
    v1[127] = 255;
    bytes.extend_from_slice(&v1);
    fs::write(&mp3, bytes).unwrap();
    write_tags_direct(
        &mp3,
        &TagWriteInput {
            title: TagFieldUpdate::Set("シネマ".into()),
            artists: TagFieldUpdate::Set(vec!["Haru".into()]),
            ..Default::default()
        },
    )
    .unwrap();
    let file = lofty::read_from_path(&mp3).unwrap();
    let v1 = file.tag(TagType::Id3v1).expect("ID3v1 kept");
    assert_eq!(v1.get_string(ItemKey::TrackTitle), None);
    assert_eq!(v1.get_string(ItemKey::TrackArtist), Some("Haru"));
    let meta = read_audio_metadata(&mp3, false).unwrap();
    assert_eq!(meta.title, "シネマ");
    assert_eq!(meta.artist, "Haru");
}
