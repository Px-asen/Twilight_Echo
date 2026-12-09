//! Milestone M1c integration test suite for `twilight-core`:
//! - F9: `stop_all_metadata_enrichment` & auto-scheduler helpers
//! - F10: Offline EBU R128 Library Loudness (+ ReplayGain tag write, silent/short NaN safety, cancel),
//!        5-pass Duplicate Detection (+ CUE sub-track isolation & non-destructive exclusion),
//!        Library Health (+ missing file cleanup),
//!        Library Inbox (4 kinds, decision persistence, revision guard, fingerprint reset),
//!        Batch Tag Writer + DB resync + Rollback Journal + Undo + read-only rollback,
//!        Playlist Repair (missing folder preservation + scratch-DB folder relocation + atomic commit)
//! - F11: Pure-Rust 5-format `export_playlist` + pure-Rust `import_playlist_file_native`
//!
//! Audio safety: All library/playable fixtures are 100% silent PCM. The isolated non-zero
//! 440 Hz tone WAV lives strictly under `tempdir/offline-loudness/` and is NEVER played.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::json;
use twilight_core::external_import::ExternalImports;
use twilight_core::maintenance::{
    HealthCategory, LoudnessItemStatus, LoudnessScanMode, batch_set_inbox_decisions,
    batch_write_tags_with_resync, build_inbox_snapshot, clear_ignored_inbox,
    clear_loudness_cache, clear_tag_write_journal, commit_playlist_repair_plan,
    duplicate_group_inbox_fingerprint, duplicate_group_inbox_issue_key,
    exclude_duplicate_track, inspect_tag_write_journal, list_repairable_playlists,
    prepare_loudness_plan, preview_playlist_repair_folder, repair_health_missing_files,
    run_loudness_scan, scan_duplicates, scan_library_health, set_inbox_decision,
    tag_backup_root, undo_last_tag_write_batch,
};
use twilight_core::twilight_db::identity::normalize_portable_library_path;
use twilight_core::twilight_db::inbox_store::{InboxDecisionUpsert, InboxKind, InboxStatus};
use twilight_core::twilight_db::library::{
    PhysicalFileInput, TrackInput, TrackPatch, TrackRecord, get_track_by_id,
    list_tracks_for_batch_tags, list_tracks_for_loudness, patch_track, upsert_physical_files,
    upsert_tracks,
};
use twilight_core::twilight_db::music_preferences::exclusions::list_exclusions;
use twilight_core::twilight_db::personal::{
    PlaylistItemInput, get_playlist_items, upsert_playlist,
};
use twilight_core::twilight_db::{DbError, TwilightDb};
use twilight_core::twilight_media::duplicates::{
    DuplicateDetectionOptions, DuplicateEvidenceKind,
};
use twilight_core::twilight_media::playlists::parse_external_playlist_file;
use twilight_core::twilight_media::tag_writer::{
    TagFieldUpdate, TagOperationStatus, TagWriteEntryStatus, TagWriteInput, TagWriteItem,
    TagWriteJournal, TagWriteJournalEntry, TagWriteJournalState, tag_backup_path, tag_journal_path,
    write_tags_direct,
};
use twilight_core::twilight_media::tags::read_audio_metadata;
use twilight_core::{
    AppCore, AppCorePaths, CoreError, ScanMode, TwilightRuntime, TwilightRuntimeConfig,
};

fn build_pcm16_wav_bytes(
    sample_rate: u32,
    channels: u16,
    duration_sec: f64,
    freq_hz: f64,
    amplitude: f64,
) -> Vec<u8> {
    let total_frames = (f64::from(sample_rate) * duration_sec).round() as usize;
    let data_bytes = total_frames * usize::from(channels) * 2;
    let riff_size = (36 + data_bytes) as u32;
    let byte_rate = sample_rate * u32::from(channels) * 2;
    let block_align = channels * 2;

    let mut out = Vec::with_capacity(44 + data_bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_bytes as u32).to_le_bytes());

    for frame in 0..total_frames {
        let sample = if amplitude <= 0.0 {
            0i16
        } else {
            let t = frame as f64 / f64::from(sample_rate);
            let val = (2.0 * std::f64::consts::PI * freq_hz * t).sin() * amplitude;
            (val.clamp(-1.0, 1.0) * 32_767.0).round() as i16
        };
        for _ in 0..channels {
            out.extend_from_slice(&sample.to_le_bytes());
        }
    }
    out
}

fn build_silent_wav_bytes(duration_sec: f64) -> Vec<u8> {
    build_pcm16_wav_bytes(44_100, 2, duration_sec, 440.0, 0.0)
}

fn build_minimal_flac_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    out.push(0x80);
    out.extend_from_slice(&[0x00, 0x00, 0x22]);
    let mut streaminfo = [0u8; 34];
    streaminfo[0..2].copy_from_slice(&4096u16.to_be_bytes());
    streaminfo[2..4].copy_from_slice(&4096u16.to_be_bytes());
    let sr_ch_bps: u32 = (44_100u32 << 12) | ((2 - 1) << 9) | ((16 - 1) << 4);
    streaminfo[10..14].copy_from_slice(&sr_ch_bps.to_be_bytes());
    // Set total samples = 44100 (1 second) in the low 36 bits of streaminfo[13..18].
    let total_samples: u64 = 44_100;
    streaminfo[13] |= ((total_samples >> 32) & 0x0F) as u8;
    streaminfo[14..18].copy_from_slice(&(total_samples as u32).to_be_bytes());
    out.extend_from_slice(&streaminfo);
    out.extend_from_slice(&[0xFF, 0xF8, 0x00, 0x00]);
    out
}

fn bootstrap_isolated_core(dir: &tempfile::TempDir) -> Arc<AppCore> {
    let paths = AppCorePaths::isolated(dir.path().join("profile"));
    AppCore::bootstrap(paths, None, false).expect("bootstrap isolated AppCore")
}

fn all_local_tracks(db: &TwilightDb) -> Vec<TrackRecord> {
    list_tracks_for_batch_tags(db, None, 1000)
        .unwrap()
        .into_iter()
        .filter_map(|summary| get_track_by_id(db, &summary.id).unwrap())
        .collect()
}

// =========================================================================
// 1. Offline EBU R128 Library Loudness Scan (+ ReplayGain, NaN safety, Cancel)
// =========================================================================

#[test]
fn offline_loudness_scan_measures_tone_skips_silence_and_ultrashort_and_cancels() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);

    // Strictly isolated offline-loudness/ directory — NEVER played through any audio output!
    let offline_dir = tmp.path().join("offline-loudness");
    fs::create_dir_all(&offline_dir).unwrap();

    let loud_a = offline_dir.join("loud.wav");
    let loud_b = offline_dir.join("loud-2.wav");
    let silent = offline_dir.join("silent.wav");
    let ultrashort = offline_dir.join("ultrashort.wav");

    fs::write(&loud_a, build_pcm16_wav_bytes(44_100, 2, 1.5, 440.0, 0.5)).unwrap();
    fs::write(&loud_b, build_pcm16_wav_bytes(44_100, 2, 1.2, 440.0, 0.25)).unwrap();
    fs::write(&silent, build_silent_wav_bytes(1.0)).unwrap();
    fs::write(
        &ultrashort,
        build_pcm16_wav_bytes(44_100, 2, 0.15, 440.0, 0.2),
    )
    .unwrap();

    // Tag loud_a and loud_b into the same album so we can exercise Track + Album modes.
    for (path, title) in [(&loud_a, "Loud Tone A"), (&loud_b, "Loud Tone B")] {
        write_tags_direct(
            path,
            &TagWriteInput {
                title: TagFieldUpdate::Set(title.into()),
                artists: TagFieldUpdate::Set(vec!["Offline Test".into()]),
                album: TagFieldUpdate::Set("Offline Loudness Album".into()),
                ..Default::default()
            },
        )
        .unwrap();
    }

    core.scan_directory(vec![offline_dir.clone()], ScanMode::Full)
        .unwrap();

    let rows = list_tracks_for_loudness(core.db(), None).unwrap();
    assert_eq!(rows.len(), 4);

    let find_id = |needle: &str| -> String {
        rows.iter()
            .find(|r| r.file_path.to_lowercase().ends_with(needle))
            .unwrap()
            .track_id
            .clone()
    };
    let loud_a_id = find_id("loud.wav");
    let loud_b_id = find_id("loud-2.wav");
    let silent_id = find_id("silent.wav");
    let short_id = find_id("ultrashort.wav");

    // A) Track mode over loud.wav + silent.wav + ultrashort.wav with write_tags = true.
    let plan = prepare_loudness_plan(
        &core,
        Some(&[loud_a_id.clone(), silent_id.clone(), short_id.clone()]),
        LoudnessScanMode::Track,
    )
    .unwrap();
    assert_eq!(plan.total_tracks, 3);
    assert_eq!(plan.cached_tracks, 0);
    assert_eq!(plan.pending_tracks, 3);

    let progress_calls = Arc::new(AtomicUsize::new(0));
    let progress_counter = Arc::clone(&progress_calls);
    let cancel = Arc::new(AtomicBool::new(false));
    let summary = run_loudness_scan(&core, &plan, true, cancel, move |p| {
        progress_counter.fetch_add(1, Ordering::Relaxed);
        assert!(p.completed <= p.total);
    })
    .unwrap();

    assert!(!summary.cancelled);
    assert_eq!(summary.total, 3);
    assert_eq!(summary.measured, 1);
    assert_eq!(summary.skipped, 2);
    assert_eq!(summary.failed, 0);
    assert_eq!(progress_calls.load(Ordering::Relaxed), 3);
    assert_eq!(summary.tags_written, 1);
    assert!(summary.tag_write_error.is_none());

    let loud_item = summary
        .items
        .iter()
        .find(|i| i.track_id == loud_a_id)
        .unwrap();
    assert_eq!(loud_item.status, LoudnessItemStatus::Measured);
    let lufs = loud_item.integrated_lufs.unwrap();
    let peak = loud_item.true_peak_dbtp.unwrap();
    let rg_track = loud_item.replaygain_track_db.unwrap();
    assert!(lufs.is_finite() && (-10.0..=-3.0).contains(&lufs), "lufs={lufs}");
    assert!(peak.is_finite() && (-7.5..=-4.5).contains(&peak), "peak={peak}");
    assert!(rg_track.is_finite() && (rg_track - (-18.0 - lufs)).abs() < 1e-6);

    for skipped_id in [&silent_id, &short_id] {
        let item = summary
            .items
            .iter()
            .find(|i| &i.track_id == skipped_id)
            .unwrap();
        assert_eq!(item.status, LoudnessItemStatus::Skipped);
        assert!(item.integrated_lufs.is_none());
        assert!(item.true_peak_dbtp.is_none());
        assert!(item.replaygain_track_db.is_none());
        assert!(item.reason.as_deref().is_some_and(|r| !r.is_empty()));
    }

    // Verify ReplayGain tags persisted on disk for loud.wav!
    let meta = read_audio_metadata(&loud_a, false).unwrap();
    let rg = &meta.replay_gain;
    assert!(rg.replay_gain_track_gain_db.is_some_and(f64::is_finite));
    assert!(rg.replay_gain_track_peak.is_some_and(|p| p.is_finite() && p > 0.0));

    // Verify SQLite updated for loud.wav and untouched for silent/ultrashort.
    let after_rows = list_tracks_for_loudness(core.db(), None).unwrap();
    let db_loud = after_rows.iter().find(|r| r.track_id == loud_a_id).unwrap();
    assert!(db_loud.lufs_integrated.is_some_and(f64::is_finite));
    assert!(db_loud.true_peak_db.is_some_and(f64::is_finite));
    assert!(db_loud.replaygain_track_db.is_some_and(f64::is_finite));
    let db_silent = after_rows.iter().find(|r| r.track_id == silent_id).unwrap();
    assert!(db_silent.lufs_integrated.is_none());
    let db_short = after_rows.iter().find(|r| r.track_id == short_id).unwrap();
    assert!(db_short.lufs_integrated.is_none());

    // B) Second Track-mode plan recognizes loud.wav as cached.
    let cached_plan =
        prepare_loudness_plan(&core, Some(std::slice::from_ref(&loud_a_id)), LoudnessScanMode::Track)
            .unwrap();
    assert_eq!(cached_plan.cached_tracks, 1);
    assert_eq!(cached_plan.pending_tracks, 0);

    // C) Album mode over loud_a + loud_b computes finite album gain & persists.
    let album_plan = prepare_loudness_plan(
        &core,
        Some(&[loud_a_id.clone(), loud_b_id.clone()]),
        LoudnessScanMode::Album,
    )
    .unwrap();
    assert_eq!(album_plan.groups.len(), 1);
    let album_summary = run_loudness_scan(
        &core,
        &album_plan,
        false,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert_eq!(album_summary.measured, 2);
    for item in &album_summary.items {
        assert!(item.replaygain_album_db.is_some_and(f64::is_finite));
    }

    // D) Clear loudness cache and test mid-batch cancellation.
    let cleared = clear_loudness_cache(&core, None).unwrap();
    assert!(cleared >= 2);
    let cancel_plan = prepare_loudness_plan(
        &core,
        Some(&[loud_a_id, loud_b_id, silent_id, short_id]),
        LoudnessScanMode::Track,
    )
    .unwrap();
    assert_eq!(cancel_plan.pending_tracks, 4);

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_hook = Arc::clone(&cancel_flag);
    let cancelled_summary = run_loudness_scan(&core, &cancel_plan, false, cancel_flag, move |p| {
        if p.completed >= 1 {
            cancel_hook.store(true, Ordering::Release);
        }
    })
    .unwrap();
    assert!(cancelled_summary.cancelled);
    assert!(cancelled_summary.items.len() < cancel_plan.total_tracks);
}

// =========================================================================
// 2. Duplicate Detection + CUE Isolation + Non-Destructive Exclusion
// =========================================================================

#[test]
fn duplicate_detection_finds_exact_wavs_isolates_cue_subtracks_and_excludes_non_destructively() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);
    let music_dir = tmp.path().join("music");
    fs::create_dir_all(&music_dir).unwrap();

    // Two byte-identical silent WAVs (distinct duration from disc.wav).
    let dup_bytes = build_silent_wav_bytes(1.0);
    let dup_a = music_dir.join("dup-a.wav");
    let dup_b = music_dir.join("dup-b.wav");
    fs::write(&dup_a, &dup_bytes).unwrap();
    fs::write(&dup_b, &dup_bytes).unwrap();

    // One multi-track CUE sheet referencing a 2.0s silent WAV (2 CUE sub-tracks).
    let disc_wav = music_dir.join("disc.wav");
    fs::write(&disc_wav, build_silent_wav_bytes(2.0)).unwrap();
    let cue_path = music_dir.join("album.cue");
    fs::write(
        &cue_path,
        concat!(
            "PERFORMER \"Cue Artist\"\n",
            "TITLE \"Cue Album\"\n",
            "FILE \"disc.wav\" WAVE\n",
            "  TRACK 01 AUDIO\n",
            "    TITLE \"Opening\"\n",
            "    PERFORMER \"Cue Artist\"\n",
            "    INDEX 01 00:00:00\n",
            "  TRACK 02 AUDIO\n",
            "    TITLE \"Finale\"\n",
            "    PERFORMER \"Cue Artist\"\n",
            "    INDEX 01 00:01:00\n",
        ),
    )
    .unwrap();

    core.scan_directory(vec![music_dir.clone()], ScanMode::Full)
        .unwrap();

    let report = scan_duplicates(&core, DuplicateDetectionOptions::default()).unwrap();
    assert_eq!(report.total_tracks, 4, "2 wavs + 2 CUE virtual tracks");
    assert_eq!(report.group_count, 1, "only dup-a & dup-b collide; CUE tracks must not collide");
    assert_eq!(report.duplicate_track_count, 2);
    assert_eq!(report.hashed_count, 2);

    let group = &report.result.groups[0];
    assert_eq!(group.kind, DuplicateEvidenceKind::ContentHash);
    assert_eq!(group.items.len(), 2);
    assert!(group.items.iter().all(|i| i.sub_track.is_none()));

    // Non-destructive action plan verification.
    assert_eq!(report.plans.len(), 1);
    assert!(report.plans[0].keep_id.is_none());
    assert!(report.plans[0].requires_confirmation);
    assert!(!report.plans[0].destructive);

    // Persisted SHA-256 hashes enable instant ContentHash detection with compute_missing_hashes=false.
    let cached_report = scan_duplicates(
        &core,
        DuplicateDetectionOptions {
            hash_concurrency: 2,
            compute_missing_hashes: false,
        },
    )
    .unwrap();
    assert_eq!(cached_report.hashed_count, 0);
    assert_eq!(cached_report.group_count, 1);
    assert_eq!(
        cached_report.result.groups[0].kind,
        DuplicateEvidenceKind::ContentHash
    );

    // Exclude dup-b non-destructively: DB row removed + exclusion added, disk file preserved!
    let dup_b_item = group
        .items
        .iter()
        .find(|i| i.file_path.to_lowercase().ends_with("dup-b.wav"))
        .unwrap();
    exclude_duplicate_track(&core, &dup_b_item.id, &dup_b_item.file_path).unwrap();

    assert!(dup_b.is_file(), "exclude_duplicate_track MUST NOT delete file on disk");
    let exclusions = list_exclusions(core.db()).unwrap();
    let expected_norm = normalize_portable_library_path(&dup_b_item.file_path);
    assert!(
        exclusions
            .iter()
            .any(|e| e.path.eq_ignore_ascii_case(&expected_norm))
    );
    let after_dup = scan_duplicates(&core, DuplicateDetectionOptions::default()).unwrap();
    assert_eq!(after_dup.total_tracks, 3);
    assert_eq!(after_dup.group_count, 0);
}

// =========================================================================
// 3. Library Health Scan & Missing-File Cleanup
// =========================================================================

#[test]
fn library_health_detects_missing_files_and_tag_gaps_and_repairs_missing_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);
    let music_dir = tmp.path().join("music");
    fs::create_dir_all(&music_dir).unwrap();

    let healthy_flac = music_dir.join("healthy.flac");
    let gap_flac = music_dir.join("tag-gap.flac");
    let doomed_wav = music_dir.join("deleted.wav");

    fs::write(&healthy_flac, build_minimal_flac_bytes()).unwrap();
    fs::write(&gap_flac, build_minimal_flac_bytes()).unwrap();
    fs::write(&doomed_wav, build_silent_wav_bytes(1.0)).unwrap();

    write_tags_direct(
        &healthy_flac,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Complete Track".into()),
            artists: TagFieldUpdate::Set(vec!["Complete Artist".into()]),
            album: TagFieldUpdate::Set("Complete Album".into()),
            genres: TagFieldUpdate::Set(vec!["Ambient".into()]),
            ..Default::default()
        },
    )
    .unwrap();

    core.scan_directory(vec![music_dir.clone()], ScanMode::Full)
        .unwrap();

    // Remove doomed.wav on disk without rescanning so health check detects MissingFile.
    fs::remove_file(&doomed_wav).unwrap();

    let report = scan_library_health(&core).unwrap();
    assert_eq!(report.total_tracks, 3);
    assert_eq!(report.missing_file_count, 1);
    assert!(report.tag_gap_count >= 1);
    assert!(report.cover_gap_count >= 1);
    assert!(report.genre_gap_count >= 1);
    assert!(report.counts_by_category.get("missing_file") == Some(&1));

    let missing_finding = report
        .findings
        .iter()
        .find(|f| f.category == HealthCategory::MissingFile)
        .unwrap();
    assert!(
        missing_finding
            .file_path
            .as_deref()
            .unwrap()
            .to_lowercase()
            .ends_with("deleted.wav")
    );

    let removed = repair_health_missing_files(&core, &[missing_finding.entity_id.clone()]).unwrap();
    assert_eq!(removed, 1);

    let after = scan_library_health(&core).unwrap();
    assert_eq!(after.total_tracks, 2);
    assert_eq!(after.missing_file_count, 0);
}

// =========================================================================
// 4. Library Inbox (4 Kinds, Revision Guard, Clear Ignored, Fingerprint Reset)
// =========================================================================

#[test]
fn library_inbox_aggregates_all_four_kinds_persists_decisions_and_resets_on_fingerprint_change() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);
    let music_dir = tmp.path().join("music");
    fs::create_dir_all(&music_dir).unwrap();

    // Two identical silent WAVs (triggers Cover, Tags, Duplicate).
    let wav_bytes = build_silent_wav_bytes(1.0);
    fs::write(music_dir.join("inbox-1.wav"), &wav_bytes).unwrap();
    fs::write(music_dir.join("inbox-2.wav"), &wav_bytes).unwrap();

    core.scan_directory(vec![music_dir.clone()], ScanMode::Full)
        .unwrap();
    // Run full duplicate scan once so SHA-256 content hashes are cached too.
    let _ = scan_duplicates(&core, DuplicateDetectionOptions::default()).unwrap();

    let tracks = all_local_tracks(core.db());
    assert_eq!(tracks.len(), 2);
    let t1_id = tracks[0].id.clone();

    // Seed an active catalog entity with an unresolved identity candidate for InboxKind::Enrichment.
    core.db()
        .write(|tx| {
            tx.execute_batch(&format!(
                "INSERT OR IGNORE INTO catalog_entities(id, kind, title, artist, identity) VALUES
                    ('ent-inbox-artist', 'artist', 'Mystery Artist', '', 'source');
                 INSERT OR IGNORE INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability) VALUES
                    ('src-inbox-1', 'sk-inbox-1', 'local', '{t1_id}', 'rec-inbox-1', 'rel-inbox-1', 'ak-inbox-1', '{{\"title\":\"Inbox Song\",\"album\":\"Inbox Album\"}}', 'indexed');
                 INSERT OR IGNORE INTO catalog_source_artists(source_id, artist_id) VALUES
                    ('src-inbox-1', 'ent-inbox-artist');
                 INSERT OR IGNORE INTO catalog_memberships(owner, source_id) VALUES
                    ('lib', 'src-inbox-1');
                 INSERT OR IGNORE INTO metadata_identity_candidates(id, entity_id, kind, candidate_key, state, revision, payload) VALUES
                    ('cand-inbox-1', 'ent-inbox-artist', 'artist', 'mbid:test-1', 'candidate', 1, '{{}}');"
            ))?;
            Ok(())
        })
        .unwrap();

    let snap = build_inbox_snapshot(&core).unwrap();
    assert!(snap.counts_by_kind.cover >= 1, "missing Cover issues");
    assert!(snap.counts_by_kind.tags >= 1, "missing Tags issues");
    assert!(snap.counts_by_kind.enrichment >= 1, "missing Enrichment issues");
    assert!(snap.counts_by_kind.duplicate >= 1, "missing Duplicate issues");
    assert_eq!(snap.pending_total, snap.items.len());

    let tags_item = snap
        .items
        .iter()
        .find(|i| i.kind == InboxKind::Tags && i.entity_id == t1_id)
        .unwrap()
        .clone();
    let cover_item = snap
        .items
        .iter()
        .find(|i| i.kind == InboxKind::Cover && i.entity_id == t1_id)
        .unwrap()
        .clone();

    // Mark cover issue Ignored with optimistic revision guard.
    let rev_state = set_inbox_decision(
        &core,
        Some(snap.revision),
        cover_item.issue_key.clone(),
        cover_item.fingerprint.clone(),
        InboxStatus::Ignored,
    )
    .unwrap();
    assert!(rev_state.revision > snap.revision);

    // Passing stale revision fails cleanly with StaleRevision.
    let stale_err = set_inbox_decision(
        &core,
        Some(snap.revision),
        tags_item.issue_key.clone(),
        tags_item.fingerprint.clone(),
        InboxStatus::Done,
    );
    assert!(matches!(
        stale_err,
        Err(CoreError::Db(DbError::StaleRevision { .. }))
    ));

    // Batch-mark tags issue Done using the fresh revision.
    let rev_state2 = batch_set_inbox_decisions(
        &core,
        Some(rev_state.revision),
        &[InboxDecisionUpsert {
            issue_key: tags_item.issue_key.clone(),
            fingerprint: tags_item.fingerprint.clone(),
            status: InboxStatus::Done,
            order_seq: 99,
        }],
    )
    .unwrap();

    let snap2 = build_inbox_snapshot(&core).unwrap();
    assert_eq!(snap2.ignored_total, 1);
    assert_eq!(snap2.done_total, 1);
    assert_eq!(
        snap2
            .items
            .iter()
            .find(|i| i.issue_key == cover_item.issue_key)
            .unwrap()
            .status,
        InboxStatus::Ignored
    );
    assert_eq!(
        snap2
            .items
            .iter()
            .find(|i| i.issue_key == tags_item.issue_key)
            .unwrap()
            .status,
        InboxStatus::Done
    );

    // Clear ignored resets Ignored -> Pending while preserving Done.
    let _ = clear_ignored_inbox(&core, Some(rev_state2.revision)).unwrap();
    let snap3 = build_inbox_snapshot(&core).unwrap();
    assert_eq!(snap3.ignored_total, 0);
    assert_eq!(snap3.done_total, 1);

    // Mutate track title (still missing artist/album/genre so Tags issue remains,
    // but its content fingerprint changes!) -> Done decision MUST reset to Pending!
    patch_track(
        core.db(),
        &t1_id,
        &TrackPatch {
            title: Some("Edited Partial Title".into()),
            ..Default::default()
        },
    )
    .unwrap();

    let snap4 = build_inbox_snapshot(&core).unwrap();
    let updated_tags_item = snap4
        .items
        .iter()
        .find(|i| i.issue_key == tags_item.issue_key)
        .unwrap();
    assert_ne!(updated_tags_item.fingerprint, tags_item.fingerprint);
    assert_eq!(updated_tags_item.status, InboxStatus::Pending);
    assert_eq!(snap4.done_total, 0);
}

// =========================================================================
// 5. Batch Tag Write + DB Resync + Journal + Undo + Read-Only Rollback
// =========================================================================

#[test]
fn batch_tag_write_resyncs_db_supports_undo_and_rolls_back_readonly_files() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);
    let music_dir = tmp.path().join("music");
    fs::create_dir_all(&music_dir).unwrap();

    let f1 = music_dir.join("batch-1.flac");
    let f2 = music_dir.join("batch-2.flac");
    fs::write(&f1, build_minimal_flac_bytes()).unwrap();
    fs::write(&f2, build_minimal_flac_bytes()).unwrap();

    for (path, title) in [(&f1, "Orig One"), (&f2, "Orig Two")] {
        write_tags_direct(
            path,
            &TagWriteInput {
                title: TagFieldUpdate::Set(title.into()),
                artists: TagFieldUpdate::Set(vec!["Orig Artist".into()]),
                album: TagFieldUpdate::Set("Orig Album".into()),
                genres: TagFieldUpdate::Set(vec!["Jazz".into()]),
                ..Default::default()
            },
        )
        .unwrap();
    }

    core.scan_directory(vec![music_dir.clone()], ScanMode::Full)
        .unwrap();

    // Batch update both files & resync DB.
    let receipt = batch_write_tags_with_resync(
        &core,
        &[
            TagWriteItem {
                file_path: f1.clone(),
                tags: TagWriteInput {
                    artists: TagFieldUpdate::Set(vec!["Updated Artist".into()]),
                    album: TagFieldUpdate::Set("Updated Album".into()),
                    genres: TagFieldUpdate::Set(vec!["Electronic".into()]),
                    ..Default::default()
                },
            },
            TagWriteItem {
                file_path: f2.clone(),
                tags: TagWriteInput {
                    artists: TagFieldUpdate::Set(vec!["Updated Artist".into()]),
                    album: TagFieldUpdate::Set("Updated Album".into()),
                    genres: TagFieldUpdate::Set(vec!["Electronic".into()]),
                    ..Default::default()
                },
            },
        ],
    )
    .unwrap();

    assert!(!receipt.batch.rolled_back);
    assert_eq!(receipt.resynced_dirs, 1);
    let journal = receipt
        .journal
        .expect("completed batch should expose restorable journal");
    assert!(journal.backup_available);
    assert_eq!(journal.written_paths.len(), 2);

    // Inspect journal independently.
    let inspected = inspect_tag_write_journal(&core).unwrap().unwrap();
    assert_eq!(inspected.batch_id, journal.batch_id);

    // Verify DB & disk both reflect updated tags.
    let updated_tracks = all_local_tracks(core.db());
    assert_eq!(updated_tracks.len(), 2);
    assert!(updated_tracks.iter().all(|t| t.artist == "Updated Artist"));
    assert!(updated_tracks.iter().all(|t| t.album == "Updated Album"));
    assert!(updated_tracks.iter().all(|t| t.genre == "Electronic"));

    // Undo last batch -> restores BOTH disk tags and SQLite DB metadata!
    let undo_results = undo_last_tag_write_batch(&core).unwrap();
    assert_eq!(undo_results.len(), 2);
    assert!(
        undo_results
            .iter()
            .all(|r| r.status == TagOperationStatus::RolledBack)
    );
    assert!(inspect_tag_write_journal(&core).unwrap().is_none());

    assert_eq!(
        read_audio_metadata(&f1, false).unwrap().artist.as_str(),
        "Orig Artist"
    );
    let restored_tracks = all_local_tracks(core.db());
    assert!(restored_tracks.iter().all(|t| t.artist == "Orig Artist"));
    assert!(restored_tracks.iter().all(|t| t.album == "Orig Album"));
    assert!(restored_tracks.iter().all(|t| t.genre == "Jazz"));

    // Read-only failure test: f2 is read-only -> f1 rolls back cleanly & DB stays consistent.
    let mut perms = fs::metadata(&f2).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&f2, perms).unwrap();

    let ro_receipt = batch_write_tags_with_resync(
        &core,
        &[
            TagWriteItem {
                file_path: f1.clone(),
                tags: TagWriteInput {
                    artists: TagFieldUpdate::Set(vec!["Should Rollback".into()]),
                    ..Default::default()
                },
            },
            TagWriteItem {
                file_path: f2.clone(),
                tags: TagWriteInput {
                    artists: TagFieldUpdate::Set(vec!["Should Rollback".into()]),
                    ..Default::default()
                },
            },
        ],
    )
    .unwrap();

    // Restore writable permission before assertions/drop on Windows.
    let mut restore_perms = fs::metadata(&f2).unwrap().permissions();
    restore_perms.set_readonly(false);
    fs::set_permissions(&f2, restore_perms).unwrap();

    assert!(ro_receipt.batch.rolled_back);
    assert_eq!(ro_receipt.resynced_dirs, 0);
    assert_eq!(
        read_audio_metadata(&f1, false).unwrap().artist.as_str(),
        "Orig Artist"
    );
    let db_after_ro = all_local_tracks(core.db());
    assert!(db_after_ro.iter().all(|t| t.artist == "Orig Artist"));

    clear_tag_write_journal(&core).unwrap();
    assert!(inspect_tag_write_journal(&core).unwrap().is_none());
}

// =========================================================================
// 6. Playlist Repair (Missing Folder Preservation + Scratch-DB Folder Scan)
// =========================================================================

#[test]
fn playlist_repair_preserves_unresolved_on_missing_folder_and_relocates_via_scratch_db() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);

    let orig_dir = tmp.path().join("orig");
    let moved_dir = tmp.path().join("moved");
    fs::create_dir_all(&orig_dir).unwrap();
    fs::create_dir_all(&moved_dir).unwrap();

    let song_a = orig_dir.join("song-a.flac");
    let song_b = orig_dir.join("song-b.flac");
    fs::write(&song_a, build_minimal_flac_bytes()).unwrap();
    fs::write(&song_b, build_minimal_flac_bytes()).unwrap();

    for (path, title) in [(&song_a, "Alpha"), (&song_b, "Beta")] {
        write_tags_direct(
            path,
            &TagWriteInput {
                title: TagFieldUpdate::Set(title.into()),
                artists: TagFieldUpdate::Set(vec!["Repair Artist".into()]),
                album: TagFieldUpdate::Set("Repair Album".into()),
                ..Default::default()
            },
        )
        .unwrap();
    }

    core.scan_directory(vec![orig_dir.clone()], ScanMode::Full)
        .unwrap();

    let main_tracks_before = all_local_tracks(core.db());
    assert_eq!(main_tracks_before.len(), 2);
    let track_a = main_tracks_before
        .iter()
        .find(|t| t.title == "Alpha")
        .unwrap()
        .clone();
    let track_b = main_tracks_before
        .iter()
        .find(|t| t.title == "Beta")
        .unwrap()
        .clone();

    // Create a manual playlist referencing song-a + song-b.
    upsert_playlist(
        core.db(),
        "pl-manual-repair",
        "Manual Repair List",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[
            PlaylistItemInput {
                entry_id: Some("entry-a".into()),
                track_id: track_a.id.clone(),
                source: "local".into(),
                file_path: track_a.portable_path.clone(),
                snapshot_json: Some(
                    json!({
                        "id": track_a.id,
                        "title": track_a.title,
                        "artist": track_a.artist,
                        "album": track_a.album,
                        "duration": track_a.duration,
                        "filePath": track_a.portable_path,
                        "source": "local",
                    })
                    .to_string(),
                ),
                added_at: 1000,
            },
            PlaylistItemInput {
                entry_id: Some("entry-b".into()),
                track_id: track_b.id.clone(),
                source: "local".into(),
                file_path: track_b.portable_path.clone(),
                snapshot_json: Some(
                    json!({
                        "id": track_b.id,
                        "title": track_b.title,
                        "artist": track_b.artist,
                        "album": track_b.album,
                        "duration": track_b.duration,
                        "filePath": track_b.portable_path,
                        "source": "local",
                    })
                    .to_string(),
                ),
                added_at: 1001,
            },
        ],
    )
    .unwrap();

    // Create an imported playlist referencing song-a as missing.
    upsert_playlist(
        core.db(),
        "pl-imported-repair",
        "Imported Repair List",
        "imported",
        "",
        None,
        false,
        None,
        None,
        &[],
    )
    .unwrap();
    core.db()
        .write(|tx| {
            let ext_entry = json!({
                "entryId": "imp-entry-a",
                "position": 0,
                "raw": {
                    "title": "Alpha",
                    "artist": "Repair Artist",
                    "filePath": track_a.portable_path,
                    "fileName": "song-a.flac"
                },
                "resolution": {
                    "state": "missing",
                    "trackId": null,
                    "providerId": null
                }
            });
            tx.execute(
                "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, external_entry_json, added_at)
                 VALUES (?1, 0, 'imp-entry-a', '', 'playlist-import', ?2, '', NULL, ?3, 1000)",
                rusqlite::params![
                    "pl-imported-repair",
                    track_a.portable_path,
                    ext_entry.to_string(),
                ],
            )?;
            Ok(())
        })
        .unwrap();

    // Move song-a to moved_dir, delete song-b completely so song-b remains unresolved!
    let moved_a = moved_dir.join("song-a.flac");
    fs::rename(&song_a, &moved_a).unwrap();
    fs::remove_file(&song_b).unwrap();

    // Repairable playlists list detects both playlists.
    let repairable = list_repairable_playlists(&core).unwrap();
    assert_eq!(repairable.len(), 2);

    // F10-T2-04: Non-existent folder -> scanned_files == 0, relocations empty, all missing preserved in unresolved!
    let absent_folder = tmp.path().join("does-not-exist-folder");
    let absent_plan =
        preview_playlist_repair_folder(&core, "pl-manual-repair", &absent_folder).unwrap();
    assert_eq!(absent_plan.scanned_files, 0);
    assert_eq!(absent_plan.missing_count, 2);
    assert!(absent_plan.relocations.is_empty());
    assert_eq!(absent_plan.unresolved.len(), 2);
    assert_eq!(
        commit_playlist_repair_plan(&core, &absent_plan).unwrap(),
        0
    );
    assert_eq!(
        get_playlist_items(core.db(), "pl-manual-repair").unwrap().len(),
        2,
        "unresolved entries must never be silently deleted"
    );

    // Valid replacement folder: scratch DB scans moved_dir WITHOUT mutating main DB `tracks`!
    let manual_plan =
        preview_playlist_repair_folder(&core, "pl-manual-repair", &moved_dir).unwrap();
    assert_eq!(manual_plan.scanned_files, 1);
    assert_eq!(manual_plan.relocations.len(), 1);
    assert_eq!(manual_plan.unresolved.len(), 1);
    assert_eq!(manual_plan.relocations[0].entry_id, "entry-a");

    // Verify main DB `tracks` table was completely untouched by the scratch scan!
    let main_tracks_after_preview = all_local_tracks(core.db());
    assert_eq!(main_tracks_after_preview.len(), main_tracks_before.len());
    assert_eq!(
        main_tracks_after_preview
            .iter()
            .find(|t| t.title == "Alpha")
            .unwrap()
            .portable_path,
        track_a.portable_path
    );

    let rev_before = read_playlist_revision(core.db(), "pl-manual-repair");
    let repaired_manual = commit_playlist_repair_plan(&core, &manual_plan).unwrap();
    assert_eq!(repaired_manual, 1);
    let rev_after = read_playlist_revision(core.db(), "pl-manual-repair");
    assert_eq!(rev_after, rev_before + 1);

    let manual_items = get_playlist_items(core.db(), "pl-manual-repair").unwrap();
    assert_eq!(manual_items.len(), 2, "unresolved song-b stays intact");
    let expected_moved_norm = normalize_portable_library_path(&moved_a.to_string_lossy());
    assert_eq!(manual_items[0].portable_path, expected_moved_norm);

    // Imported playlist repair updates `external_entry_json.resolution` and bumps revision!
    let imp_plan =
        preview_playlist_repair_folder(&core, "pl-imported-repair", &moved_dir).unwrap();
    assert_eq!(imp_plan.relocations.len(), 1);
    let imp_rev_before = read_playlist_revision(core.db(), "pl-imported-repair");
    let repaired_imp = commit_playlist_repair_plan(&core, &imp_plan).unwrap();
    assert_eq!(repaired_imp, 1);
    assert_eq!(
        read_playlist_revision(core.db(), "pl-imported-repair"),
        imp_rev_before + 1
    );
    let ext_state: String = core
        .db()
        .read(|conn| {
            Ok(conn.query_row(
                "SELECT json_extract(external_entry_json, '$.resolution.state')
                 FROM playlist_items
                 WHERE playlist_id = 'pl-imported-repair' AND entry_id = 'imp-entry-a'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(ext_state, "local");
}

fn read_playlist_revision(db: &TwilightDb, playlist_id: &str) -> i64 {
    db.read(|conn| {
        Ok(conn.query_row(
            "SELECT revision FROM playlists WHERE id = ?1",
            [playlist_id],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

// =========================================================================
// 7. F11 5-Format `export_playlist` + Native Import + F9 Stop All Enrichment
// =========================================================================

#[test]
fn external_imports_exports_five_formats_imports_natively_and_runtime_stops_enrichment() {
    let rt_exec = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap();

    rt_exec.block_on(async {
        let tmp = tempfile::tempdir().unwrap();
        let mut config = TwilightRuntimeConfig::isolated(tmp.path().join("runtime"), None);
        config.bundled_plugins_dir = Some(tmp.path().join("no-bundled"));
        config.auto_activate_bundled_providers = false;
        let rt = TwilightRuntime::bootstrap(config).await.unwrap();
        let imports = ExternalImports::new(&rt);

        let music_dir = tmp.path().join("library");
        fs::create_dir_all(&music_dir).unwrap();
        let track1 = music_dir.join("echo-1.flac");
        let track2 = music_dir.join("echo-2.flac");
        fs::write(&track1, build_minimal_flac_bytes()).unwrap();
        fs::write(&track2, build_minimal_flac_bytes()).unwrap();

        write_tags_direct(
            &track1,
            &TagWriteInput {
                title: TagFieldUpdate::Set("Twilight & Echo".into()),
                artists: TagFieldUpdate::Set(vec!["Artist, One".into()]),
                album: TagFieldUpdate::Set("Album <1>".into()),
                ..Default::default()
            },
        )
        .unwrap();
        write_tags_direct(
            &track2,
            &TagWriteInput {
                title: TagFieldUpdate::Set("Second Song".into()),
                artists: TagFieldUpdate::Set(vec!["Artist Two".into()]),
                album: TagFieldUpdate::Set("Album 2".into()),
                ..Default::default()
            },
        )
        .unwrap();

        rt.app()
            .scan_directory(vec![music_dir.clone()], ScanMode::Full)
            .unwrap();
        let tracks = all_local_tracks(rt.app().db());
        assert_eq!(tracks.len(), 2);

        let items: Vec<PlaylistItemInput> = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| PlaylistItemInput {
                entry_id: Some(format!("exp-e-{i}")),
                track_id: t.id.clone(),
                source: "local".into(),
                file_path: t.portable_path.clone(),
                snapshot_json: Some(
                    json!({
                        "id": t.id,
                        "title": t.title,
                        "artist": t.artist,
                        "album": t.album,
                        "duration": t.duration,
                        "filePath": t.portable_path,
                        "source": "local",
                    })
                    .to_string(),
                ),
                added_at: 1000 + i as i64,
            })
            .collect();

        upsert_playlist(
            rt.app().db(),
            "pl-export-src",
            "My Export Mix",
            "manual",
            "",
            None,
            false,
            None,
            None,
            &items,
        )
        .unwrap();

        let export_dir = tmp.path().join("exports");
        fs::create_dir_all(&export_dir).unwrap();

        for (fmt, expected_header) in [
            ("m3u", "#EXTM3U"),
            ("m3u8", "#EXTM3U"),
            ("pls", "[playlist]"),
            ("xspf", "http://xspf.org/ns/0/"),
            ("csv", "Title,Artist,Album,Duration,Path,Source"),
        ] {
            let dest = export_dir.join(format!("mix.{fmt}"));
            let msg = imports
                .export_playlist("pl-export-src".into(), fmt.into(), dest.clone(), false)
                .await
                .unwrap();
            assert!(msg.contains("2 首"), "unexpected message for {fmt}: {msg}");
            let raw = fs::read_to_string(&dest).unwrap();
            assert!(
                raw.contains(expected_header),
                "format {fmt} missing expected header {expected_header}"
            );
            if fmt == "csv" {
                assert!(raw.starts_with('\u{FEFF}'), "CSV should include UTF-8 BOM");
            }
            let reparsed = parse_external_playlist_file(&dest).unwrap();
            assert_eq!(reparsed.songs.len(), 2, "round-trip count mismatch for {fmt}");
        }

        // Relative path export sanity check.
        let rel_dest = music_dir.join("relative.m3u8");
        imports
            .export_playlist("pl-export-src".into(), "m3u8".into(), rel_dest.clone(), true)
            .await
            .unwrap();
        let rel_raw = fs::read_to_string(&rel_dest).unwrap();
        assert!(rel_raw.contains("echo-1.flac"));
        assert!(!rel_raw.contains(&music_dir.to_string_lossy().replace('\\', "/")));

        // Pure-Rust native import from exported XSPF into a fresh manual playlist (no QuickJS needed!).
        upsert_playlist(
            rt.app().db(),
            "pl-import-dst",
            "Native Import Target",
            "manual",
            "",
            None,
            false,
            None,
            None,
            &[],
        )
        .unwrap();
        let xspf_path: PathBuf = export_dir.join("mix.xspf");
        let imp_msg = imports
            .import_playlist_file_native(
                "pl-import-dst".into(),
                "Native Import Target".into(),
                xspf_path,
            )
            .await
            .unwrap();
        assert!(imp_msg.contains("已导入 2 首"), "unexpected import msg: {imp_msg}");
        assert_eq!(
            get_playlist_items(rt.app().db(), "pl-import-dst").unwrap().len(),
            2
        );

        // ExternalImports repair wrappers return empty when no missing files.
        assert!(imports.list_repairable_playlists().await.unwrap().is_empty());

        // F9 auto-enrichment status + flag toggle + stop_all_metadata_enrichment.
        let status_on = rt
            .set_auto_enrichment_flags(Some(true), Some(true))
            .await
            .unwrap();
        assert!(status_on.new_imports);
        assert!(status_on.history);

        let stop_report = rt.stop_all_metadata_enrichment(true).await.unwrap();
        assert!(stop_report.paused_automatic);
        assert_eq!(stop_report.failed_demands, 0);

        let status_off = rt.auto_enrichment_status().unwrap();
        assert!(!status_off.new_imports);
        assert!(!status_off.history);

        rt.shutdown_async().await.unwrap();
    });
}

#[test]
fn undo_last_tag_write_batch_recovers_interrupted_writing_journal_without_deadlock() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);
    let music_dir = tmp.path().join("music");
    fs::create_dir_all(&music_dir).unwrap();

    let f1 = music_dir.join("crash-target.flac");
    fs::write(&f1, build_minimal_flac_bytes()).unwrap();
    write_tags_direct(
        &f1,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Safe Original".into()),
            artists: TagFieldUpdate::Set(vec!["Safe Artist".into()]),
            album: TagFieldUpdate::Set("Safe Album".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let orig_bytes = fs::read(&f1).unwrap();
    core.scan_directory(vec![music_dir.clone()], ScanMode::Full)
        .unwrap();

    // Simulate a crash mid-write: dirty file on disk + .bak + state == Writing journal.
    let backup_root = tag_backup_root(&core);
    fs::create_dir_all(&backup_root).unwrap();
    let bak_path = tag_backup_path(&backup_root, &f1);
    fs::write(&bak_path, &orig_bytes).unwrap();
    write_tags_direct(
        &f1,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Dirty Half-Written".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let crash_journal = TagWriteJournal {
        version: 2,
        batch_id: "crashed-mid-batch".into(),
        state: TagWriteJournalState::Writing,
        created_at: "2026-11-23T01:00:00Z".into(),
        updated_at: "2026-11-23T01:00:01Z".into(),
        entries: vec![TagWriteJournalEntry {
            file_path: f1.to_string_lossy().to_string(),
            backup_path: bak_path.to_string_lossy().to_string(),
            status: TagWriteEntryStatus::Written,
            error: None,
        }],
    };
    fs::write(
        tag_journal_path(&backup_root),
        serde_json::to_string(&crash_journal).unwrap(),
    )
    .unwrap();

    let inspected = inspect_tag_write_journal(&core).unwrap().unwrap();
    assert!(inspected.interrupted);
    assert!(inspected.backup_available);

    // undo_last_tag_write_batch MUST recover the interrupted journal cleanly (no deadlock!).
    let results = undo_last_tag_write_batch(&core).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, TagOperationStatus::RolledBack);
    assert_eq!(fs::read(&f1).unwrap(), orig_bytes);
    assert_eq!(
        read_audio_metadata(&f1, false).unwrap().title,
        "Safe Original"
    );
    let tracks = all_local_tracks(core.db());
    assert_eq!(tracks[0].title, "Safe Original");

    // Subsequent batch write succeeds cleanly now that the interrupted journal is recovered!
    let next_receipt = batch_write_tags_with_resync(
        &core,
        &[TagWriteItem {
            file_path: f1.clone(),
            tags: TagWriteInput {
                title: TagFieldUpdate::Set("Post-Recovery Edit".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert!(!next_receipt.batch.rolled_back);
    assert_eq!(
        read_audio_metadata(&f1, false).unwrap().title,
        "Post-Recovery Edit"
    );
}

#[test]
fn undo_last_tag_write_batch_unblocks_all_pending_and_missing_bak_interrupted_journals() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);
    let music_dir = tmp.path().join("music");
    fs::create_dir_all(&music_dir).unwrap();

    let f1 = music_dir.join("pending-crash.flac");
    fs::write(&f1, build_minimal_flac_bytes()).unwrap();
    write_tags_direct(
        &f1,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Untouched Original".into()),
            ..Default::default()
        },
    )
    .unwrap();
    core.scan_directory(vec![music_dir.clone()], ScanMode::Full)
        .unwrap();

    let backup_root = tag_backup_root(&core);
    fs::create_dir_all(&backup_root).unwrap();
    let bak_path = tag_backup_path(&backup_root, &f1);

    // Case 1: Crash during file #0 backup copy (all entries Pending, no .bak created).
    let pending_journal = TagWriteJournal {
        version: 2,
        batch_id: "crashed-all-pending".into(),
        state: TagWriteJournalState::Writing,
        created_at: "2026-11-23T01:00:00Z".into(),
        updated_at: "2026-11-23T01:00:01Z".into(),
        entries: vec![TagWriteJournalEntry {
            file_path: f1.to_string_lossy().to_string(),
            backup_path: bak_path.to_string_lossy().to_string(),
            status: TagWriteEntryStatus::Pending,
            error: None,
        }],
    };
    fs::write(
        tag_journal_path(&backup_root),
        serde_json::to_string(&pending_journal).unwrap(),
    )
    .unwrap();

    let summary = inspect_tag_write_journal(&core).unwrap().unwrap();
    assert!(summary.interrupted);
    assert!(!summary.backup_available);
    assert_eq!(summary.entry_count, 1);

    let res = undo_last_tag_write_batch(&core).unwrap();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].status, TagOperationStatus::NotAttempted);
    assert!(inspect_tag_write_journal(&core).unwrap().is_none());

    // Subsequent batch write is unblocked cleanly.
    let after_pending = batch_write_tags_with_resync(
        &core,
        &[TagWriteItem {
            file_path: f1.clone(),
            tags: TagWriteInput {
                title: TagFieldUpdate::Set("After Pending Recovery".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert!(!after_pending.batch.rolled_back);

    // Case 2: Crash mid-write with Written entry whose .bak was manually deleted.
    let _ = fs::remove_file(&bak_path);
    let missing_bak_journal = TagWriteJournal {
        version: 2,
        batch_id: "crashed-missing-bak".into(),
        state: TagWriteJournalState::Writing,
        created_at: "2026-11-23T01:05:00Z".into(),
        updated_at: "2026-11-23T01:05:01Z".into(),
        entries: vec![TagWriteJournalEntry {
            file_path: f1.to_string_lossy().to_string(),
            backup_path: bak_path.to_string_lossy().to_string(),
            status: TagWriteEntryStatus::Written,
            error: None,
        }],
    };
    fs::write(
        tag_journal_path(&backup_root),
        serde_json::to_string(&missing_bak_journal).unwrap(),
    )
    .unwrap();

    let summary2 = inspect_tag_write_journal(&core).unwrap().unwrap();
    assert!(summary2.interrupted);
    assert!(!summary2.backup_available);

    let res2 = undo_last_tag_write_batch(&core).unwrap();
    assert_eq!(res2.len(), 1);
    assert_eq!(res2[0].status, TagOperationStatus::Failed);
    assert!(
        res2[0]
            .message
            .as_deref()
            .unwrap_or("")
            .contains("Backup file is missing")
    );
    assert!(
        inspect_tag_write_journal(&core)
            .unwrap()
            .is_none_or(|s| !s.interrupted)
    );

    // Subsequent batch write is unblocked cleanly after missing-.bak recovery too!
    let after_missing = batch_write_tags_with_resync(
        &core,
        &[TagWriteItem {
            file_path: f1.clone(),
            tags: TagWriteInput {
                title: TagFieldUpdate::Set("After Missing Bak Recovery".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert!(!after_missing.batch.rolled_back);
    assert_eq!(
        read_audio_metadata(&f1, false).unwrap().title,
        "After Missing Bak Recovery"
    );
}

#[test]
fn playlist_repair_converges_to_zero_missing_after_scratch_db_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);

    let orig_dir = tmp.path().join("orig");
    let moved_dir = tmp.path().join("moved");
    fs::create_dir_all(&orig_dir).unwrap();
    fs::create_dir_all(&moved_dir).unwrap();

    let song_a = orig_dir.join("converge-a.flac");
    fs::write(&song_a, build_minimal_flac_bytes()).unwrap();
    write_tags_direct(
        &song_a,
        &TagWriteInput {
            title: TagFieldUpdate::Set("Converge Song".into()),
            artists: TagFieldUpdate::Set(vec!["Converge Artist".into()]),
            album: TagFieldUpdate::Set("Converge Album".into()),
            ..Default::default()
        },
    )
    .unwrap();

    core.scan_directory(vec![orig_dir.clone()], ScanMode::Full)
        .unwrap();
    let track_a = all_local_tracks(core.db()).into_iter().next().unwrap();

    upsert_playlist(
        core.db(),
        "pl-conv-manual",
        "Conv Manual",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[PlaylistItemInput {
            entry_id: Some("cm-1".into()),
            track_id: track_a.id.clone(),
            source: "local".into(),
            file_path: track_a.portable_path.clone(),
            snapshot_json: Some(
                json!({
                    "id": track_a.id,
                    "title": track_a.title,
                    "artist": track_a.artist,
                    "filePath": track_a.portable_path,
                    "duration": track_a.duration,
                })
                .to_string(),
            ),
            added_at: 1000,
        }],
    )
    .unwrap();

    upsert_playlist(
        core.db(),
        "pl-conv-imported",
        "Conv Imported",
        "imported",
        "",
        None,
        false,
        None,
        None,
        &[],
    )
    .unwrap();
    core.db()
        .write(|tx| {
            let ext = json!({
                "entryId": "ci-1",
                "revision": 1,
                "position": 0,
                "raw": {
                    "title": "Converge Song",
                    "artist": "Converge Artist",
                    "filePath": track_a.portable_path
                },
                "resolution": {"state": "missing"}
            });
            tx.execute(
                "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, external_entry_json, added_at)
                 VALUES ('pl-conv-imported', 0, 'ci-1', '', 'playlist-import', ?1, '', NULL, ?2, 1000)",
                rusqlite::params![track_a.portable_path, ext.to_string()],
            )?;
            Ok(())
        })
        .unwrap();

    // Move file to moved_dir without rescanning main DB.
    fs::rename(&song_a, moved_dir.join("converge-a.flac")).unwrap();
    assert_eq!(list_repairable_playlists(&core).unwrap().len(), 2);

    // Commit both manual and imported repair plans.
    for pid in ["pl-conv-manual", "pl-conv-imported"] {
        let plan = preview_playlist_repair_folder(&core, pid, &moved_dir).unwrap();
        assert_eq!(plan.relocations.len(), 1);
        assert_eq!(commit_playlist_repair_plan(&core, &plan).unwrap(), 1);
    }

    // Post-commit convergence: list_repairable_playlists MUST return 0 missing AND re-preview 0 relocations!
    assert!(list_repairable_playlists(&core).unwrap().is_empty());
    for pid in ["pl-conv-manual", "pl-conv-imported"] {
        let again = preview_playlist_repair_folder(&core, pid, &moved_dir).unwrap();
        assert_eq!(again.missing_count, 0);
        assert!(again.relocations.is_empty());
    }
}

#[test]
fn loudness_writes_tags_on_cached_tracks_propagates_album_gain_and_fails_corrupt_non_wav() {
    let tmp = tempfile::tempdir().unwrap();
    let core = bootstrap_isolated_core(&tmp);
    let offline_dir = tmp.path().join("offline-loudness");
    fs::create_dir_all(&offline_dir).unwrap();

    let wav_a = offline_dir.join("cached-tag-a.wav");
    let wav_b = offline_dir.join("cached-tag-b.wav");
    fs::write(&wav_a, build_pcm16_wav_bytes(44_100, 2, 1.2, 440.0, 0.5)).unwrap();
    fs::write(&wav_b, build_pcm16_wav_bytes(44_100, 2, 1.2, 440.0, 0.25)).unwrap();

    for (p, title) in [(&wav_a, "Cached Track A"), (&wav_b, "Cached Track B")] {
        write_tags_direct(
            p,
            &TagWriteInput {
                title: TagFieldUpdate::Set(title.into()),
                artists: TagFieldUpdate::Set(vec!["Loud Artist".into()]),
                album: TagFieldUpdate::Set("Shared Album".into()),
                ..Default::default()
            },
        )
        .unwrap();
    }

    // Also add a corrupt non-WAV .flac (valid minimal header for scanner? No, insert a corrupt file directly
    // into DB tracks + disk with invalid FLAC bytes so TAE decode fails cleanly).
    let corrupt_flac = offline_dir.join("corrupt.flac");
    fs::write(&corrupt_flac, b"NOT_A_VALID_FLAC_PAYLOAD_CORRUPT_DATA_1234567890").unwrap();

    core.scan_directory(vec![offline_dir.clone()], ScanMode::Full)
        .unwrap();

    // Seed corrupt_flac into SQLite tracks so TAE decode fails cleanly on corrupt non-WAV.
    let corrupt_id = "corrupt-flac-track".to_string();
    let corrupt_path_str = corrupt_flac.to_string_lossy().to_string();
    upsert_physical_files(
        core.db(),
        &[PhysicalFileInput {
            file_key: "fk-corrupt-flac".into(),
            abs_path: corrupt_path_str.clone(),
            size: 46,
            mtime_ms: 1000,
            ..Default::default()
        }],
    )
    .unwrap();
    upsert_tracks(
        core.db(),
        &[TrackInput {
            id: corrupt_id.clone(),
            file_key: "fk-corrupt-flac".into(),
            source: "local".into(),
            title: "Corrupt Flac".into(),
            artist: "Broken".into(),
            album: "Broken Alb".into(),
            album_artist: "Broken".into(),
            duration: 10.0,
            codec: "FLAC".into(),
            file_path: corrupt_path_str,
            ..Default::default()
        }],
    )
    .unwrap();

    let rows = list_tracks_for_loudness(core.db(), None).unwrap();
    let id_a = rows
        .iter()
        .find(|r| r.file_path.to_lowercase().ends_with("cached-tag-a.wav"))
        .unwrap()
        .track_id
        .clone();
    let id_b = rows
        .iter()
        .find(|r| r.file_path.to_lowercase().ends_with("cached-tag-b.wav"))
        .unwrap()
        .track_id
        .clone();

    // 1. Measure Track A in Track mode with write_tags = false (caches in DB, no file tag yet).
    let plan1 = prepare_loudness_plan(&core, Some(std::slice::from_ref(&id_a)), LoudnessScanMode::Track).unwrap();
    let s1 = run_loudness_scan(&core, &plan1, false, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
    assert_eq!(s1.measured, 1);
    assert_eq!(s1.tags_written, 0);
    assert_eq!(
        read_audio_metadata(&wav_a, false).unwrap().replay_gain.replay_gain_track_gain_db,
        None
    );

    // 2. Re-run Track A (now CACHED!) with write_tags = true -> MUST still write ReplayGain tags to disk!
    let plan2 = prepare_loudness_plan(&core, Some(std::slice::from_ref(&id_a)), LoudnessScanMode::Track).unwrap();
    assert_eq!(plan2.cached_tracks, 1);
    assert_eq!(plan2.pending_tracks, 0);
    let s2 = run_loudness_scan(&core, &plan2, true, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
    assert_eq!(s2.cached, 1);
    assert_eq!(s2.measured, 0);
    assert_eq!(s2.tags_written, 1);
    assert!(s2.tag_write_error.is_none());
    assert!(
        read_audio_metadata(&wav_a, false)
            .unwrap()
            .replay_gain
            .replay_gain_track_gain_db
            .is_some_and(f64::is_finite)
    );

    // 3. Album mode: give Track A a cached album gain first, then scan Album [A (cached) + B (new)] ->
    //    recomputed album_rg_db MUST propagate to SQLite for cached sibling A too!
    let plan_a_album = prepare_loudness_plan(&core, Some(std::slice::from_ref(&id_a)), LoudnessScanMode::Album).unwrap();
    let s_a_album = run_loudness_scan(&core, &plan_a_album, false, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
    let old_a_album_rg = s_a_album.items[0].replaygain_album_db.unwrap();

    let plan_ab = prepare_loudness_plan(&core, Some(&[id_a.clone(), id_b.clone()]), LoudnessScanMode::Album).unwrap();
    assert_eq!(plan_ab.cached_tracks, 1);
    assert_eq!(plan_ab.pending_tracks, 1);
    let s_ab = run_loudness_scan(&core, &plan_ab, false, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
    assert_eq!(s_ab.cached, 1);
    assert_eq!(s_ab.measured, 1);
    let new_album_rg = s_ab.items[0].replaygain_album_db.unwrap();
    assert!((new_album_rg - old_a_album_rg).abs() > 0.1);
    let db_after = list_tracks_for_loudness(core.db(), Some(&[id_a.clone(), id_b.clone()])).unwrap();
    for row in &db_after {
        let stored = row.replaygain_album_db.expect("album gain persisted for all siblings");
        assert!((stored - new_album_rg).abs() < 1e-6);
    }

    // 4. Corrupt non-WAV .flac MUST be classified as LoudnessItemStatus::Failed (not Skipped!).
    let corrupt_plan =
        prepare_loudness_plan(&core, Some(std::slice::from_ref(&corrupt_id)), LoudnessScanMode::Track)
            .unwrap();
    let corrupt_summary = run_loudness_scan(
        &core,
        &corrupt_plan,
        false,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert_eq!(corrupt_summary.failed, 1);
    assert_eq!(corrupt_summary.skipped, 0);
    assert_eq!(corrupt_summary.items[0].status, LoudnessItemStatus::Failed);
}

#[test]
fn duplicate_inbox_fingerprint_single_source_and_export_written_count() {
    let rt_exec = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap();

    rt_exec.block_on(async {
        let tmp = tempfile::tempdir().unwrap();
        let mut config = TwilightRuntimeConfig::isolated(tmp.path().join("rt-fp"), None);
        config.bundled_plugins_dir = Some(tmp.path().join("no-bundled"));
        config.auto_activate_bundled_providers = false;
        let rt = TwilightRuntime::bootstrap(config).await.unwrap();
        let imports = ExternalImports::new(&rt);

        let music_dir = tmp.path().join("lib");
        fs::create_dir_all(&music_dir).unwrap();
        let wav = build_silent_wav_bytes(1.0);
        fs::write(music_dir.join("d1.wav"), &wav).unwrap();
        fs::write(music_dir.join("d2.wav"), &wav).unwrap();

        rt.app()
            .scan_directory(vec![music_dir.clone()], ScanMode::Full)
            .unwrap();
        let dup_report = scan_duplicates(rt.app(), DuplicateDetectionOptions::default()).unwrap();
        assert_eq!(dup_report.result.groups.len(), 1);
        let group = &dup_report.result.groups[0];

        let expected_fp = duplicate_group_inbox_fingerprint(group);
        assert_eq!(expected_fp.len(), 64);
        assert!(expected_fp.bytes().all(|b| b.is_ascii_hexdigit()));
        let expected_key = duplicate_group_inbox_issue_key(&format!("contentHash:{}", group.key));
        assert_eq!(
            duplicate_group_inbox_issue_key(&expected_key),
            expected_key
        );

        let snap = build_inbox_snapshot(rt.app()).unwrap();
        let dup_item = snap
            .items
            .iter()
            .find(|i| i.kind == InboxKind::Duplicate)
            .expect("duplicate inbox item present");
        assert_eq!(dup_item.issue_key, expected_key);
        assert_eq!(dup_item.fingerprint, expected_fp);

        // Export written_count excludes empty-path streaming tracks for M3U/M3U8/PLS, includes all for XSPF/CSV.
        let local_track = all_local_tracks(rt.app().db()).into_iter().next().unwrap();
        upsert_playlist(
            rt.app().db(),
            "pl-mixed-export",
            "Mixed Export",
            "manual",
            "",
            None,
            false,
            None,
            None,
            &[
                PlaylistItemInput {
                    entry_id: Some("mx-1".into()),
                    track_id: local_track.id.clone(),
                    source: "local".into(),
                    file_path: local_track.portable_path.clone(),
                    snapshot_json: Some(
                        json!({
                            "id": local_track.id,
                            "title": "Local Track",
                            "artist": "Local Artist",
                            "filePath": local_track.portable_path,
                            "source": "local",
                        })
                        .to_string(),
                    ),
                    added_at: 1000,
                },
                PlaylistItemInput {
                    entry_id: Some("mx-2".into()),
                    track_id: "ncm:42".into(),
                    source: "ncm".into(),
                    file_path: "".into(),
                    snapshot_json: Some(
                        json!({
                            "id": "ncm:42",
                            "title": "Cloud Track",
                            "artist": "Cloud Artist",
                            "filePath": "",
                            "source": "ncm",
                        })
                        .to_string(),
                    ),
                    added_at: 1001,
                },
            ],
        )
        .unwrap();

        let exp_dir = tmp.path().join("exp");
        fs::create_dir_all(&exp_dir).unwrap();
        for (fmt, expected_count) in [
            ("m3u", "1 首"),
            ("m3u8", "1 首"),
            ("pls", "1 首"),
            ("xspf", "2 首"),
            ("csv", "2 首"),
        ] {
            let msg = imports
                .export_playlist(
                    "pl-mixed-export".into(),
                    fmt.into(),
                    exp_dir.join(format!("mixed.{fmt}")),
                    false,
                )
                .await
                .unwrap();
            assert!(
                msg.contains(expected_count),
                "format {fmt} expected {expected_count}, got {msg}"
            );
        }

        rt.shutdown_async().await.unwrap();
    });
}
