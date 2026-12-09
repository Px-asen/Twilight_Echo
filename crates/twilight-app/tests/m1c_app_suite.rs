#![cfg(feature = "full")]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use twilight_app::library_projection::populate_library;
use twilight_core::external_import::ExternalImports;
use twilight_core::maintenance::{
    LoudnessScanMode, batch_write_tags_with_resync, build_inbox_snapshot, clear_ignored_inbox,
    clear_loudness_cache, clear_tag_write_journal, duplicate_group_inbox_fingerprint,
    duplicate_group_inbox_issue_key, exclude_duplicate_track, inspect_tag_write_journal,
    list_repairable_playlists, prepare_loudness_plan, repair_health_missing_files,
    run_loudness_scan, scan_duplicates, scan_library_health, set_inbox_decision,
    undo_last_tag_write_batch,
};
use twilight_core::twilight_db::DbError;
use twilight_core::twilight_db::inbox_store::{
    IdentityInboxQuery, InboxKind, InboxStatus, query_identity_inbox,
};
use twilight_core::twilight_db::library::{
    TrackInput, get_track_by_id, list_tracks_for_batch_tags, upsert_tracks,
};
use twilight_core::twilight_db::playlist_shelf::{aggregate_source_summary, create_aggregate};
use twilight_core::twilight_media::duplicates::{
    DuplicateDetectionOptions, DuplicateEvidenceKind,
};
use twilight_core::twilight_media::playlists::{PlaylistExportFormat, sanitize_playlist_filename};
use twilight_core::twilight_media::tag_writer::{
    TagFieldUpdate, TagOperationStatus, TagWriteInput, TagWriteItem,
};
use twilight_core::{CoreError, TwilightRuntime, TwilightRuntimeConfig};
use twilight_pages::dialogs::maintenance::{MaintenanceDialogAction, MaintenanceDialogModel};
use twilight_pages::dialogs::task_archive::{
    Action as ArchiveAction, IdentityInboxEntry, Model as ArchiveModel,
};
use twilight_pages::local_pages::maintenance::{
    MaintenanceAction, MaintenanceModel, MaintenanceTool, format_finite_db, format_finite_lufs,
};
use twilight_pages::local_pages::recent::{
    filter_recent_tracks, next_recent_format_filter, track_provider_key,
};
use twilight_pages::local_pages::{LibraryTrackItem, LocalPagesViewModel};

/// Write a valid RIFF PCM 16-bit 44.1 kHz stereo WAV containing strictly zero-amplitude silence
/// (`amplitude = 0`, `freqHz = 0`).
fn write_silent_wav(path: &Path, duration_ms: u32) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let sample_rate: u32 = 44_100;
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let block_align: u16 = channels * (bits_per_sample / 8);
    let byte_rate: u32 = sample_rate * u32::from(block_align);
    let frames: u32 = ((u64::from(sample_rate) * u64::from(duration_ms)) / 1000).max(1) as u32;
    let data_bytes: u32 = frames * u32::from(block_align);
    let riff_size: u32 = 36 + data_bytes;

    let mut buf = Vec::with_capacity((44 + data_bytes) as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    buf.resize(44 + data_bytes as usize, 0u8);
    fs::write(path, buf).unwrap();
}

#[test]
fn populate_library_hydrates_maintenance_summary_and_aggregate_source_breakdown() {
    let dir = tempfile::tempdir().unwrap();
    let wav_ok = dir.path().join("music").join("existing_silent.wav");
    let wav_missing = dir.path().join("music").join("moved_away.wav");
    write_silent_wav(&wav_ok, 500);

    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let db = rt.app().db().clone();

    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "m1c-pop-1".into(),
                title: "Untagged Silent".into(),
                artist: "Unknown Artist".into(),
                album: "".into(),
                genre: "".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav_ok.to_string_lossy().into_owned(),
                duration: 0.5,
                ..Default::default()
            },
            TrackInput {
                id: "m1c-pop-missing".into(),
                title: "Relocated Song".into(),
                artist: "Archive Band".into(),
                album: "Lost Tape".into(),
                genre: "Ambient".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav_missing.to_string_lossy().into_owned(),
                duration: 2.0,
                ..Default::default()
            },
        ],
    )
    .unwrap();

    // Seed a manual playlist with one missing local entry so repair candidates populate.
    let now = 1_795_000_000_000_i64;
    let missing_path_str = wav_missing.to_string_lossy().replace('\\', "/");
    db.write(|tx| {
        tx.execute(
            "INSERT INTO playlists(id, name, kind, description, is_favorites_backing, revision, created_at, updated_at)
             VALUES ('pl-manual-repair', '待修复歌单', 'manual', '', 0, 1, ?1, ?1)",
            [now],
        )?;
        tx.execute(
            "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, snapshot_json, added_at)
             VALUES ('pl-manual-repair', 0, 'entry-missing-1', 'm1c-pop-missing', 'local', ?1, NULL, ?2)",
            (missing_path_str.as_str(), now),
        )?;
        Ok(())
    })
    .unwrap();

    // Seed an aggregate playlist containing 1 local + 1 NetEase entry.
    let agg_id = create_aggregate(&db, "跨源聚合测试", None).unwrap();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, snapshot_json, added_at)
             VALUES (?1, 0, 'agg-e1', 'm1c-pop-1', 'local', NULL, ?2),
                    (?1, 1, 'agg-e2', 'ncm:123456', 'ncm', '{\"id\":\"ncm:123456\",\"title\":\"Cloud Song\",\"artist\":\"Cloud Artist\",\"source\":\"ncm\"}', ?2)",
            (agg_id.as_str(), now),
        )?;
        Ok(())
    })
    .unwrap();

    assert_eq!(
        aggregate_source_summary(&db, &agg_id).unwrap().as_deref(),
        Some("本地 1 · 网易云 1")
    );

    let mut model = LocalPagesViewModel::default();
    populate_library(&rt, &mut model).unwrap();

    assert!(
        model.maintenance.inbox_pending_count > 0,
        "missing cover/tags track must surface in lightweight inbox pending count"
    );
    assert!(
        model
            .maintenance
            .playlist_repair_candidates
            .iter()
            .any(|p| p.id == "pl-manual-repair" && p.missing_count == 1),
        "manual playlist with missing track must appear in repair candidates"
    );

    let agg_card = model
        .playlists
        .iter()
        .find(|p| p.id == agg_id)
        .expect("aggregate playlist card must be projected");
    assert!(agg_card.is_aggregate);
    assert_eq!(
        agg_card.rule_summary.as_deref(),
        Some("本地 1 · 网易云 1"),
        "populate_maintenance must hydrate aggregate card source summary"
    );

    let status = rt.auto_enrichment_status().unwrap();
    assert_eq!(model.maintenance.auto_new_imports, status.new_imports);
    assert_eq!(model.maintenance.auto_history, status.history);
}

#[test]
fn maintenance_inbox_health_duplicates_and_stale_revision_guard() {
    let dir = tempfile::tempdir().unwrap();
    let wav_a = dir.path().join("lib").join("dup_a.wav");
    let wav_b = dir.path().join("lib").join("dup_b.wav");
    let wav_missing = dir.path().join("lib").join("gone.wav");
    write_silent_wav(&wav_a, 400);
    // Exact byte-for-byte duplicate silent WAV.
    fs::copy(&wav_a, &wav_b).unwrap();

    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let app = rt.app();

    upsert_tracks(
        app.db(),
        &[
            TrackInput {
                id: "dup-1".into(),
                title: "Twin Silence".into(),
                artist: "Zero Quartet".into(),
                album: "Quiet Room".into(),
                genre: "".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav_a.to_string_lossy().into_owned(),
                duration: 0.4,
                ..Default::default()
            },
            TrackInput {
                id: "dup-2".into(),
                title: "Twin Silence".into(),
                artist: "Zero Quartet".into(),
                album: "Quiet Room".into(),
                genre: "".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav_b.to_string_lossy().into_owned(),
                duration: 0.4,
                ..Default::default()
            },
            TrackInput {
                id: "missing-1".into(),
                title: "Vanished File".into(),
                artist: "Ghost Band".into(),
                album: "Hollow".into(),
                genre: "Ambient".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav_missing.to_string_lossy().into_owned(),
                duration: 3.0,
                ..Default::default()
            },
        ],
    )
    .unwrap();

    // 1. Inbox snapshot + decision update + StaleRevision guard + clear ignored.
    let snap = build_inbox_snapshot(app).unwrap();
    assert!(!snap.items.is_empty());
    let first = snap.items[0].clone();
    let updated = set_inbox_decision(
        app,
        Some(snap.revision),
        first.issue_key.clone(),
        first.fingerprint.clone(),
        InboxStatus::Ignored,
    )
    .unwrap();
    assert!(updated.revision > snap.revision);

    let stale = set_inbox_decision(
        app,
        Some(snap.revision),
        first.issue_key.clone(),
        first.fingerprint.clone(),
        InboxStatus::Done,
    );
    assert!(
        matches!(stale, Err(CoreError::Db(DbError::StaleRevision { .. }))),
        "stale inbox revision must be rejected cleanly"
    );

    let cleared = clear_ignored_inbox(app, Some(updated.revision)).unwrap();
    assert!(cleared.revision > updated.revision);

    // 2. Health scan + missing file repair.
    let health = scan_library_health(app).unwrap();
    assert!(health.missing_file_count >= 1);
    let repaired = repair_health_missing_files(app, &["missing-1".into()]).unwrap();
    assert_eq!(repaired, 1);
    assert!(get_track_by_id(app.db(), "missing-1").unwrap().is_none());
    assert!(wav_a.exists() && wav_b.exists());

    // 3. Duplicate scan + non-destructive exclusion.
    let dup_report = scan_duplicates(
        app,
        DuplicateDetectionOptions {
            hash_concurrency: 2,
            compute_missing_hashes: true,
        },
    )
    .unwrap();
    assert!(
        !dup_report.result.groups.is_empty(),
        "identical silent WAV files must form a duplicate group"
    );
    exclude_duplicate_track(app, "dup-2", &wav_b.to_string_lossy()).unwrap();
    assert!(get_track_by_id(app.db(), "dup-2").unwrap().is_none());
    assert!(
        wav_b.exists(),
        "exclude_duplicate_track must be non-destructive and keep audio file on disk"
    );
}

#[test]
fn offline_loudness_is_finite_and_batch_tag_write_with_undo_journal_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tags").join("silent_one_sec.wav");
    write_silent_wav(&wav, 1_000);

    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let app = rt.app();

    upsert_tracks(
        app.db(),
        &[TrackInput {
            id: "loud-1".into(),
            title: "Original Silent".into(),
            artist: "Original Artist".into(),
            album: "Original Album".into(),
            genre: "Ambient".into(),
            codec: "wav".into(),
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            duration: 1.0,
            sample_rate: Some(44_100),
            bits_per_sample: Some(16),
            ..Default::default()
        }],
    )
    .unwrap();

    // Strictly offline loudness analysis (zero audio output).
    // Zero-amplitude silent WAV must cleanly skip without producing NaN/Inf.
    let plan =
        prepare_loudness_plan(app, Some(&["loud-1".into()]), LoudnessScanMode::Track).unwrap();
    assert_eq!(plan.total_tracks, 1);

    let cancel = Arc::new(AtomicBool::new(false));
    let progress_callbacks = Arc::new(AtomicUsize::new(0));
    let cb_count = progress_callbacks.clone();
    let summary = run_loudness_scan(app, &plan, false, cancel, move |_p| {
        cb_count.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    assert_eq!(summary.total, 1);
    assert_eq!(summary.skipped, 1);
    assert_eq!(summary.failed, 0);
    assert!(progress_callbacks.load(Ordering::Relaxed) >= 1);
    for item in &summary.items {
        assert!(item.integrated_lufs.is_none_or(f64::is_finite));
        assert!(item.true_peak_dbtp.is_none_or(f64::is_finite));
        assert!(item.replaygain_track_db.is_none_or(f64::is_finite));
    }
    let _ = clear_loudness_cache(app, None).unwrap();

    // Verify NaN / -Inf safe UI formatting helpers.
    assert_eq!(format_finite_lufs(Some(f64::NAN)), "—");
    assert_eq!(format_finite_lufs(Some(f64::NEG_INFINITY)), "—");
    assert_eq!(format_finite_lufs(Some(-14.3)), "-14.3 LUFS");
    assert_eq!(format_finite_db(Some(f64::INFINITY), "dB"), "—");
    assert_eq!(format_finite_db(Some(-1.25), "dBTP"), "-1.25 dBTP");

    // Batch tag write -> journal inspection -> explicit rollback undo -> clear journal.
    let receipt = batch_write_tags_with_resync(
        app,
        &[TagWriteItem {
            file_path: wav.clone(),
            tags: TagWriteInput {
                title: TagFieldUpdate::Set("Updated Silent Title".into()),
                album: TagFieldUpdate::Set("Updated Album".into()),
                ..Default::default()
            },
        }],
    )
    .unwrap();
    assert!(!receipt.batch.rolled_back);
    assert_eq!(receipt.batch.results.len(), 1);
    assert_eq!(receipt.batch.results[0].status, TagOperationStatus::Success);

    let journal = inspect_tag_write_journal(app)
        .unwrap()
        .expect("completed tag write batch must produce rollback journal");
    assert!(journal.backup_available);
    assert_eq!(journal.entry_count, 1);

    let undo_results = undo_last_tag_write_batch(app).unwrap();
    assert_eq!(undo_results.len(), 1);
    assert_eq!(undo_results[0].status, TagOperationStatus::RolledBack);

    clear_tag_write_journal(app).unwrap();
    assert!(inspect_tag_write_journal(app).unwrap().is_none());
}

#[test]
fn playlist_repair_five_format_export_and_native_import_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let old_path = dir.path().join("old_drive").join("drift_silent.wav");
    let new_dir = dir.path().join("relocated_drive");
    let new_path = new_dir.join("drift_silent.wav");
    write_silent_wav(&new_path, 600);

    let rt = Arc::new(TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap());
    let db = rt.app().db().clone();
    let now = 1_795_000_001_000_i64;

    upsert_tracks(
        &db,
        &[TrackInput {
            id: "rep-1".into(),
            title: "Drift Silent".into(),
            artist: "Harbor Synth".into(),
            album: "Tides".into(),
            genre: "Ambient".into(),
            codec: "wav".into(),
            source: "local".into(),
            file_path: old_path.to_string_lossy().into_owned(),
            duration: 0.6,
            ..Default::default()
        }],
    )
    .unwrap();

    let old_path_str = old_path.to_string_lossy().replace('\\', "/");
    db.write(|tx| {
        tx.execute(
            "INSERT INTO playlists(id, name, kind, description, is_favorites_backing, revision, created_at, updated_at)
             VALUES ('pl-repair-e2e', '我的移动歌单', 'manual', '', 0, 1, ?1, ?1)",
            [now],
        )?;
        tx.execute(
            "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, snapshot_json, added_at)
             VALUES ('pl-repair-e2e', 0, 'rep-entry-1', 'rep-1', 'local', ?1, NULL, ?2)",
            (old_path_str.as_str(), now),
        )?;
        Ok(())
    })
    .unwrap();

    let candidates = list_repairable_playlists(rt.app()).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].id, "pl-repair-e2e");
    assert_eq!(candidates[0].missing_count, 1);

    let svc = ExternalImports::new(&rt);
    let tokio_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    tokio_rt.block_on(async {
        let plan = svc
            .preview_repair_folder("pl-repair-e2e".into(), new_dir.clone())
            .await
            .unwrap();
        assert_eq!(plan.missing_count, 1);
        assert_eq!(plan.relocations.len(), 1);
        assert!(plan.unresolved.is_empty());

        let commit_msg = svc.commit_repair_folder(plan).await.unwrap();
        assert!(commit_msg.contains("已修复 1 首"));

        // Verify all 5 export formats (`m3u8`, `m3u`, `pls`, `xspf`, `csv`).
        let export_dir = dir.path().join("exports");
        let formats = [
            ("m3u8", PlaylistExportFormat::M3u8, "#EXTM3U"),
            ("m3u", PlaylistExportFormat::M3u, "#EXTM3U"),
            ("pls", PlaylistExportFormat::Pls, "[playlist]"),
            ("xspf", PlaylistExportFormat::Xspf, "<playlist"),
            ("csv", PlaylistExportFormat::Csv, "\u{feff}"),
        ];
        for (fmt_key, fmt_enum, expected_marker) in formats {
            let file_name = sanitize_playlist_filename("我的:非法/歌单*", fmt_enum);
            assert!(
                !file_name.contains(':') && !file_name.contains('/') && !file_name.contains('*'),
                "filename sanitizer must strip Windows illegal characters: {file_name}"
            );
            let dest = export_dir.join(&file_name);
            let msg = svc
                .export_playlist("pl-repair-e2e".into(), fmt_key.into(), dest.clone(), false)
                .await
                .unwrap();
            assert!(msg.contains("已导出"), "unexpected export receipt: {msg}");
            let content = fs::read_to_string(&dest).unwrap();
            assert!(
                content.contains(expected_marker),
                "exported {fmt_key} must contain `{expected_marker}`"
            );
        }

        // Index the relocated track in the library and create a target manual playlist before
        // importing the exported M3U8 via the pure-Rust native importer.
        upsert_tracks(
            &db,
            &[TrackInput {
                id: "rep-relocated".into(),
                title: "Drift Silent".into(),
                artist: "Harbor Synth".into(),
                album: "Tides".into(),
                genre: "Ambient".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: new_path.to_string_lossy().into_owned(),
                duration: 0.6,
                ..Default::default()
            }],
        )
        .unwrap();
        db.write(|tx| {
            tx.execute(
                "INSERT INTO playlists(id, name, kind, description, is_favorites_backing, revision, created_at, updated_at)
                 VALUES ('pl-native-import', '导入副本', 'manual', '', 0, 1, ?1, ?1)",
                [now],
            )?;
            Ok(())
        })
        .unwrap();

        let m3u8_path = export_dir.join(sanitize_playlist_filename(
            "我的:非法/歌单*",
            PlaylistExportFormat::M3u8,
        ));
        let import_msg = svc
            .import_playlist_file_native(
                "pl-native-import".into(),
                "导入副本".into(),
                m3u8_path,
            )
            .await
            .unwrap();
        assert!(
            import_msg.contains("已导入 1 首"),
            "native importer must import relocated track: {import_msg}"
        );
    });
}

#[test]
fn f9_auto_enrichment_stop_all_and_m1c_view_model_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();

    let tokio_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let updated = tokio_rt
        .block_on(rt.set_auto_enrichment_flags(Some(true), Some(true)))
        .unwrap();
    assert!(updated.new_imports);
    assert!(updated.history);

    let report = tokio_rt
        .block_on(rt.stop_all_metadata_enrichment(true))
        .unwrap();
    assert!(report.paused_automatic);

    let after = rt.auto_enrichment_status().unwrap();
    assert!(!after.new_imports);
    assert!(!after.history);

    let inbox_page = query_identity_inbox(rt.app().db(), &IdentityInboxQuery::default()).unwrap();
    assert_eq!(inbox_page.total, 0);

    // Verify M1c view models & action enums compile and round-trip cleanly.
    let maint = MaintenanceModel::default();
    let maint_json = serde_json::to_string(&maint).unwrap();
    let maint_back: MaintenanceModel = serde_json::from_str(&maint_json).unwrap();
    assert_eq!(maint_back.active_tool, MaintenanceTool::Inbox);

    let dlg = MaintenanceDialogModel::default();
    let dlg_json = serde_json::to_string(&dlg).unwrap();
    let dlg_back: MaintenanceDialogModel = serde_json::from_str(&dlg_json).unwrap();
    assert_eq!(dlg_back.effective_section(), "inbox");

    let mut archive = ArchiveModel::default();
    archive.identity_inbox_open = true;
    archive.identity_inbox_kind = "album_project".into();
    archive.identity_inbox_items.push(IdentityInboxEntry {
        entity_id: "ent-1".into(),
        kind: "album_project".into(),
        name: "Test Album".into(),
        subtitle: "Test Artist".into(),
        link_state: None,
        candidate_count: 2,
        sample_provider: "local".into(),
        sample_title: "Track 1".into(),
        sample_album: "Test Album".into(),
    });
    assert_eq!(archive.identity_inbox_kind(), "album_project");
    let _actions = (
        MaintenanceAction::OpenTool(MaintenanceTool::Loudness),
        MaintenanceDialogAction::SetInboxSection("metadata".into()),
        ArchiveAction::ToggleIdentityInbox,
        ArchiveAction::StopAllEnrichment,
    );

    // Verify F11 recent filter helpers.
    let tracks = vec![
        LibraryTrackItem {
            id: "local-1".into(),
            title: "Morning Hi-Res".into(),
            artist: "Acoustic Trio".into(),
            album: "Dawn".into(),
            format_badge: "FLAC 24bit/96kHz".into(),
            sample_rate_hz: Some(96_000),
            bit_depth: Some(24),
            ..Default::default()
        },
        LibraryTrackItem {
            id: "ncm:4242".into(),
            title: "Cloud Ballad".into(),
            artist: "NetEase Singer".into(),
            album: "Skyline".into(),
            format_badge: "MP3 320kbps".into(),
            ..Default::default()
        },
    ];
    assert_eq!(track_provider_key(&tracks[0]), "local");
    assert_eq!(track_provider_key(&tracks[1]), "ncm");
    assert_eq!(next_recent_format_filter("all"), "lossless");
    assert_eq!(next_recent_format_filter("lossless"), "hires");
    assert_eq!(next_recent_format_filter("hires"), "all");
    assert_eq!(filter_recent_tracks(&tracks, "cloud", "ncm", "all").len(), 1);
    assert_eq!(filter_recent_tracks(&tracks, "", "all", "hires").len(), 1);
}

#[test]
fn duplicate_group_fingerprint_ssot_aligns_with_inbox_snapshot_and_resets_on_change() {
    let dir = tempfile::tempdir().unwrap();
    let dups_dir = dir.path().join("dups");
    let wav_a = dups_dir.join("copy_a.wav");
    let wav_b = dups_dir.join("copy_b.wav");
    let wav_c = dups_dir.join("copy_c.wav");
    write_silent_wav(&wav_a, 450);
    fs::copy(&wav_a, &wav_b).unwrap();

    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let app = rt.app();

    // Scan via real directory scanner so `physical_files` rows carry true byte sizes for ContentHash.
    app.scan_directory(vec![dups_dir.clone()], twilight_core::ScanMode::Full)
        .unwrap();

    let kind_key = |kind: DuplicateEvidenceKind| match kind {
        DuplicateEvidenceKind::Path => "path",
        DuplicateEvidenceKind::ContentHash => "contentHash",
        DuplicateEvidenceKind::AudioFingerprint => "audioFingerprint",
        DuplicateEvidenceKind::MetadataCandidate => "metadataCandidate",
        DuplicateEvidenceKind::LogicalTrack => "logicalTrack",
    };

    // Populate content hashes so `build_inbox_snapshot` detects the exact same ContentHash group.
    let dup_report = scan_duplicates(
        app,
        DuplicateDetectionOptions {
            hash_concurrency: 2,
            compute_missing_hashes: true,
        },
    )
    .unwrap();
    let group = dup_report
        .result
        .groups
        .first()
        .expect("identical WAV files must produce a duplicate group");
    assert_eq!(group.kind, DuplicateEvidenceKind::ContentHash);
    let expected_key =
        duplicate_group_inbox_issue_key(&format!("{}:{}", kind_key(group.kind), group.key));
    let expected_fp = duplicate_group_inbox_fingerprint(group);
    assert_eq!(expected_fp.len(), 64);

    let snap = build_inbox_snapshot(app).unwrap();
    let inbox_dup = snap
        .items
        .iter()
        .find(|item| item.kind == InboxKind::Duplicate && item.issue_key == expected_key)
        .expect("duplicate group must appear in inbox snapshot with canonical issue_key");
    assert_eq!(
        inbox_dup.fingerprint, expected_fp,
        "build_inbox_snapshot and duplicate_group_inbox_fingerprint must produce identical SHA-256"
    );
    assert_eq!(inbox_dup.status, InboxStatus::Pending);

    // Ignoring via SSOT key + fingerprint marks the duplicate group ignored in inbox snapshots.
    let rev_after = set_inbox_decision(
        app,
        Some(snap.revision),
        expected_key.clone(),
        expected_fp.clone(),
        InboxStatus::Ignored,
    )
    .unwrap();
    assert!(rev_after.revision > snap.revision);

    let snap_ignored = build_inbox_snapshot(app).unwrap();
    let ignored_item = snap_ignored
        .items
        .iter()
        .find(|item| item.issue_key == expected_key)
        .expect("ignored duplicate item must stay listed under Ignored bucket");
    assert_eq!(ignored_item.status, InboxStatus::Ignored);

    // Adding a 3rd identical file mutates membership -> fingerprint changes -> item resurfaces Pending.
    fs::copy(&wav_a, &wav_c).unwrap();
    app.scan_directory(vec![dups_dir], twilight_core::ScanMode::Incremental)
        .unwrap();
    let dup_report_3 = scan_duplicates(
        app,
        DuplicateDetectionOptions {
            hash_concurrency: 2,
            compute_missing_hashes: true,
        },
    )
    .unwrap();
    let group_3 = dup_report_3.result.groups.first().unwrap();
    let fp_3 = duplicate_group_inbox_fingerprint(group_3);
    assert_ne!(fp_3, expected_fp);

    let snap_resurfaced = build_inbox_snapshot(app).unwrap();
    let resurfaced = snap_resurfaced
        .items
        .iter()
        .find(|item| item.issue_key == expected_key)
        .expect("updated duplicate group must remain present in inbox snapshot");
    assert_eq!(resurfaced.fingerprint, fp_3);
    assert_eq!(resurfaced.status, InboxStatus::Pending);
}

#[test]
fn inbox_revision_zero_cas_rejects_concurrent_mutation() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("fresh").join("untagged.wav");
    write_silent_wav(&wav, 300);

    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let app = rt.app();

    upsert_tracks(
        app.db(),
        &[TrackInput {
            id: "rev0-track".into(),
            title: "Untagged".into(),
            artist: "Unknown Artist".into(),
            album: "".into(),
            genre: "".into(),
            codec: "wav".into(),
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            duration: 0.3,
            ..Default::default()
        }],
    )
    .unwrap();

    // Fresh DB starts at inbox revision 0.
    let snap = build_inbox_snapshot(app).unwrap();
    assert_eq!(snap.revision, 0);
    let item = snap.items.first().expect("at least one inbox issue").clone();

    // First writer passes explicit expected_revision = Some(0) and succeeds.
    let updated = set_inbox_decision(
        app,
        Some(0),
        item.issue_key.clone(),
        item.fingerprint.clone(),
        InboxStatus::Ignored,
    )
    .unwrap();
    assert_eq!(updated.revision, 1);

    // Concurrent second writer still holding revision 0 MUST be rejected with StaleRevision.
    let stale = set_inbox_decision(
        app,
        Some(0),
        item.issue_key,
        item.fingerprint,
        InboxStatus::Done,
    );
    assert!(
        matches!(
            stale,
            Err(CoreError::Db(DbError::StaleRevision {
                expected: 0,
                actual: 1,
                ..
            }))
        ),
        "expected StaleRevision(0 vs 1), got {stale:?}"
    );
}

#[test]
fn list_tracks_for_batch_tags_supports_explicit_preselected_ids_beyond_limit() {
    let dir = tempfile::tempdir().unwrap();
    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let db = rt.app().db();

    let inputs: Vec<TrackInput> = (1..=205)
        .map(|i| TrackInput {
            id: format!("batch-trk-{i:03}"),
            title: format!("Batch Song {i}"),
            artist: "Batch Artist".into(),
            album: "Batch Album".into(),
            genre: "Ambient".into(),
            codec: "wav".into(),
            source: "local".into(),
            file_path: dir
                .path()
                .join(format!("song_{i:03}.wav"))
                .to_string_lossy()
                .into_owned(),
            duration: 1.0,
            ..Default::default()
        })
        .collect();
    upsert_tracks(db, &inputs).unwrap();

    let first_page = list_tracks_for_batch_tags(db, None, 200).unwrap();
    assert_eq!(first_page.len(), 200);
    assert!(
        !first_page.iter().any(|t| t.id == "batch-trk-205"),
        "track #205 lies beyond the initial 200-row batch tag page"
    );

    let preselected = list_tracks_for_batch_tags(
        db,
        Some(&["batch-trk-203".into(), "batch-trk-205".into()]),
        2,
    )
    .unwrap();
    assert_eq!(preselected.len(), 2);
    assert!(preselected.iter().any(|t| t.id == "batch-trk-203"));
    assert!(preselected.iter().any(|t| t.id == "batch-trk-205"));
    assert!(preselected.iter().all(|t| !t.file_path.trim().is_empty()));
}
