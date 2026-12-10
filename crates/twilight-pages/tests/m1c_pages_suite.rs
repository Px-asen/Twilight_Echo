use twilight_pages::dialogs::maintenance::{
    MaintenanceDialogAction, MaintenanceDialogModel, inbox_section_to_maintenance_tool,
    loudness_confirm_label,
};
use twilight_pages::dialogs::task_archive::{
    Action as TaskArchiveAction, IdentityInboxEntry, Model as TaskArchiveModel,
};
use twilight_pages::local_pages::maintenance::{
    IdentityInboxRowModel, MaintenanceAction, MaintenanceDuplicateGroup,
    MaintenanceDuplicateMember, MaintenanceHealthRow, MaintenanceInboxRow, MaintenanceLoudnessRow,
    MaintenanceModel, MaintenanceTagResultRow, MaintenanceTagTrackRow, MaintenanceTool,
    PlaylistRepairPreviewModel, PlaylistRepairRelocationRow, RepairablePlaylistItem,
    format_file_size, format_finite_db, format_finite_lufs, health_category_label,
    health_state_label, identity_kind_label, inbox_kind_label, inbox_status_label,
    loudness_status_label, playlist_export_format_options,
};
use twilight_pages::local_pages::recent::{
    distinct_recent_providers, filter_recent_tracks, next_recent_format_filter,
    recent_format_filter_label, recent_provider_label, track_matches_format_filter,
    track_provider_key,
};
use twilight_pages::local_pages::{LibraryTrackItem, LocalPagesAction};
use twilight_pages::playlist_migration_dialog::{MigrationDialogModel, format_conflict_delta};

#[test]
fn maintenance_model_defaults_and_legacy_json_compat() {
    let def = MaintenanceModel::default();
    assert_eq!(def.active_tool, MaintenanceTool::Inbox);
    assert_eq!(def.effective_inbox_tab(), "all");
    assert_eq!(def.effective_inbox_status_filter(), "pending");
    assert_eq!(def.effective_health_category_filter(), "all");
    assert_eq!(def.effective_health_state_filter(), "all");
    assert_eq!(def.effective_loudness_mode(), "track");
    assert_eq!(def.effective_playlist_export_format(), "m3u8");
    assert_eq!(def.effective_identity_inbox_kind(), "all");
    assert!(def.identity_inbox_unresolved_only);
    assert_eq!(def.effective_recent_provider_filter(), "all");
    assert_eq!(def.effective_recent_format_filter(), "all");

    // Deserializing legacy M1a JSON without new fields must succeed with sane M1c defaults.
    let legacy_json = r#"{
        "inboxPendingCount": 4,
        "duplicateGroupCount": 2,
        "healthIssueCount": 7,
        "loudnessRunning": true,
        "statusNotice": "扫描完成"
    }"#;
    let parsed: MaintenanceModel = serde_json::from_str(legacy_json).expect("legacy json");
    assert_eq!(parsed.inbox_pending_count, 4);
    assert_eq!(parsed.duplicate_group_count, 2);
    assert_eq!(parsed.health_issue_count, 7);
    assert!(parsed.loudness_running);
    assert_eq!(parsed.status_notice.as_deref(), Some("扫描完成"));
    assert_eq!(parsed.effective_playlist_export_format(), "m3u8");
    assert_eq!(parsed.effective_loudness_mode(), "track");
    assert!(parsed.identity_inbox_unresolved_only);

    // Full populated round-trip.
    let mut full = MaintenanceModel::default();
    full.active_tool = MaintenanceTool::TagWriter;
    full.inbox_items.push(MaintenanceInboxRow {
        issue_key: "cover:t1".into(),
        kind: "cover".into(),
        fingerprint: "fp1".into(),
        status: "pending".into(),
        title: "Track 1".into(),
        subtitle: "Artist A".into(),
        entity_id: "t1".into(),
        detail: "缺少封面".into(),
    });
    full.health_findings.push(MaintenanceHealthRow {
        id: "track_tags:t1".into(),
        category: "track_tags".into(),
        state: "manual".into(),
        entity_id: "t1".into(),
        title: "Track 1".into(),
        subtitle: "Artist A".into(),
        detail: "缺少专辑".into(),
        file_path: Some("D:/music/t1.flac".into()),
    });
    full.loudness_items.push(MaintenanceLoudnessRow {
        track_id: "t1".into(),
        title: "Track 1".into(),
        artist: "Artist A".into(),
        album: "Album X".into(),
        status: "measured".into(),
        integrated_lufs: Some(-14.2),
        true_peak_dbtp: Some(-0.8),
        replaygain_track_db: Some(-3.8),
        replaygain_album_db: Some(-4.0),
        reason: None,
    });
    full.duplicate_groups.push(MaintenanceDuplicateGroup {
        group_id: "g0".into(),
        kind: "contentHash".into(),
        confidence: "exact".into(),
        label: "文件内容完全相同".into(),
        fingerprint: "dup-fp".into(),
        items: vec![MaintenanceDuplicateMember {
            track_id: "t1".into(),
            file_path: "D:/music/a.wav".into(),
            title: "Dup A".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            format: "WAV".into(),
            size_bytes: 2_097_152,
            duration_sec: 120.0,
        }],
    });
    full.tag_writer_tracks.push(MaintenanceTagTrackRow {
        track_id: "t1".into(),
        file_path: "D:/music/a.wav".into(),
        title: "Dup A".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        album_artist: "Artist".into(),
        genre: "Rock".into(),
        year: "2024".into(),
        comment: String::new(),
    });
    full.tag_writer_results.push(MaintenanceTagResultRow {
        file_path: "D:/music/a.wav".into(),
        status: "written".into(),
        message: "OK".into(),
    });
    full.playlist_repair_candidates.push(RepairablePlaylistItem {
        id: "pl-1".into(),
        name: "My List".into(),
        kind: "manual".into(),
        revision: 3,
        missing_count: 1,
    });
    full.playlist_repair_preview = Some(PlaylistRepairPreviewModel {
        playlist_id: "pl-1".into(),
        playlist_name: "My List".into(),
        playlist_kind: "manual".into(),
        folder_path: "D:/moved".into(),
        scanned_files: 12,
        missing_count: 2,
        relocations: vec![PlaylistRepairRelocationRow {
            entry_id: "e1".into(),
            old_track_id: "t-old".into(),
            from_path: "D:/old/a.flac".into(),
            to_path: "D:/moved/a.flac".into(),
            title: "Song A".into(),
            artist: "Artist A".into(),
            match_reason: "ExactFilename".into(),
        }],
        ambiguous_count: 0,
        unresolved_count: 1,
        ambiguous_items: vec![],
        unresolved_items: vec!["missing.flac".into()],
    });
    full.identity_inbox_items.push(IdentityInboxRowModel {
        entity_id: "ent-1".into(),
        kind: "album_project".into(),
        name: "Echoes".into(),
        subtitle: "Band".into(),
        link_state: None,
        candidate_count: 2,
        sample_provider: "musicbrainz".into(),
        sample_title: "Echoes".into(),
        sample_album: "Echoes".into(),
    });

    let encoded = serde_json::to_string(&full).expect("serialize full model");
    let decoded: MaintenanceModel = serde_json::from_str(&encoded).expect("deserialize full model");
    assert_eq!(decoded, full);
}

#[test]
fn maintenance_model_filters_formatting_and_nan_safety() {
    let mut m = MaintenanceModel::default();
    m.inbox_items = vec![
        MaintenanceInboxRow {
            issue_key: "cover:1".into(),
            kind: "cover".into(),
            status: "pending".into(),
            ..Default::default()
        },
        MaintenanceInboxRow {
            issue_key: "tags:2".into(),
            kind: "tags".into(),
            status: "ignored".into(),
            ..Default::default()
        },
        MaintenanceInboxRow {
            issue_key: "tags:3".into(),
            kind: "tags".into(),
            status: String::new(),
            ..Default::default()
        },
    ];
    assert_eq!(m.filtered_inbox_items().len(), 2);
    m.inbox_tab = "tags".into();
    assert_eq!(m.filtered_inbox_items().len(), 1);
    m.inbox_status_filter = "ignored".into();
    assert_eq!(m.filtered_inbox_items().len(), 1);

    m.health_findings = vec![
        MaintenanceHealthRow {
            id: "1".into(),
            category: "missing_file".into(),
            state: "manual".into(),
            ..Default::default()
        },
        MaintenanceHealthRow {
            id: "2".into(),
            category: "album_identity".into(),
            state: "review".into(),
            ..Default::default()
        },
    ];
    assert_eq!(m.filtered_health_findings().len(), 2);
    m.health_category_filter = "missing_file".into();
    assert_eq!(m.filtered_health_findings().len(), 1);
    m.health_state_filter = "review".into();
    assert_eq!(m.filtered_health_findings().len(), 0);

    m.apply_tag_draft_field("artist", "New Artist".into());
    m.apply_tag_draft_field("album", "New Album".into());
    m.apply_tag_draft_field("album_artist", "VA".into());
    m.apply_tag_draft_field("genre", "Jazz".into());
    m.apply_tag_draft_field("year", "2026".into());
    m.apply_tag_draft_field("comment", "Remastered".into());
    assert_eq!(m.tag_draft_artist, "New Artist");
    assert_eq!(m.tag_draft_album, "New Album");
    assert_eq!(m.tag_draft_album_artist, "VA");
    assert_eq!(m.tag_draft_genre, "Jazz");
    assert_eq!(m.tag_draft_year, "2026");
    assert_eq!(m.tag_draft_comment, "Remastered");

    m.toggle_tag_writer_track("t1");
    assert_eq!(m.tag_writer_selected_ids, vec!["t1"]);
    m.toggle_tag_writer_track("t1");
    assert!(m.tag_writer_selected_ids.is_empty());

    // Strict NaN / -inf guards for silent & ultra-short WAV files.
    assert_eq!(format_finite_lufs(Some(f64::NEG_INFINITY)), "—");
    assert_eq!(format_finite_lufs(Some(f64::NAN)), "—");
    assert_eq!(format_finite_lufs(None), "—");
    assert_eq!(format_finite_lufs(Some(-14.24)), "-14.2 LUFS");

    assert_eq!(format_finite_db(Some(f64::INFINITY), "dB"), "—");
    assert_eq!(format_finite_db(Some(f64::NAN), "dBTP"), "—");
    assert_eq!(format_finite_db(Some(-3.8), "dB"), "-3.80 dB");
    assert_eq!(format_finite_db(Some(1.25), "dB"), "+1.25 dB");

    assert_eq!(format_file_size(512), "512 B");
    assert_eq!(format_file_size(2048), "2 KB");
    assert_eq!(format_file_size(5 * 1024 * 1024), "5.0 MB");

    assert_eq!(inbox_kind_label("cover"), "封面缺失");
    assert_eq!(inbox_status_label("done"), "已完成");
    assert_eq!(health_category_label("missing_file"), "缺失文件");
    assert_eq!(health_state_label("review"), "待复核");
    assert_eq!(identity_kind_label("album_project"), "专辑");
    assert_eq!(loudness_status_label("skipped"), "已跳过");
    assert_eq!(playlist_export_format_options().len(), 5);
}

#[test]
fn maintenance_dialog_model_compat_and_local_mirroring() {
    let legacy = r#"{
        "inboxPendingCount": 2,
        "loudnessRunning": true,
        "loudnessCompleted": 3,
        "loudnessTotal": 10,
        "statusNotice": "分析中",
        "error": ""
    }"#;
    let mut dlg: MaintenanceDialogModel = serde_json::from_str(legacy).expect("legacy dialog");
    assert_eq!(dlg.inbox_pending_count, 2);
    assert!(dlg.loudness_running);
    assert_eq!(dlg.loudness_completed, 3);
    assert_eq!(dlg.loudness_total, 10);
    assert_eq!(dlg.effective_section(), "inbox");
    assert_eq!(dlg.effective_kind_filter(), "all");
    assert_eq!(dlg.effective_status_filter(), "pending");
    assert_eq!(dlg.effective_loudness_mode(), "track");

    dlg.inbox_items = vec![
        MaintenanceInboxRow {
            issue_key: "k1".into(),
            kind: "cover".into(),
            status: "pending".into(),
            ..Default::default()
        },
        MaintenanceInboxRow {
            issue_key: "k2".into(),
            kind: "tags".into(),
            status: "pending".into(),
            ..Default::default()
        },
    ];
    dlg.apply_local_inbox_decision("k1", "done");
    dlg.apply_local_inbox_decision("k2", "ignored");
    assert_eq!(dlg.inbox_pending_count, 0);
    assert_eq!(dlg.inbox_done_count, 1);
    assert_eq!(dlg.inbox_ignored_count, 1);

    dlg.apply_local_clear_ignored();
    assert_eq!(dlg.inbox_pending_count, 1);
    assert_eq!(dlg.inbox_done_count, 1);
    assert_eq!(dlg.inbox_ignored_count, 0);

    // Ensure preserved + extended dialog action variants construct cleanly.
    let actions = vec![
        MaintenanceDialogAction::RefreshInbox,
        MaintenanceDialogAction::SetInboxDecision {
            issue_key: "k1".into(),
            status: "done".into(),
        },
        MaintenanceDialogAction::ScanLoudness { write_tags: true },
        MaintenanceDialogAction::StopLoudnessScan,
        MaintenanceDialogAction::SetInboxSection("health".into()),
        MaintenanceDialogAction::SetLoudnessMode("album".into()),
        MaintenanceDialogAction::ClearLoudnessCache,
    ];
    assert_eq!(actions.len(), 7);
}

#[test]
fn task_archive_f9_fields_and_actions_backwards_compatible() {
    let legacy = r#"{
        "scan": null,
        "scan_notice": null,
        "scan_notice_time": "",
        "scan_error": "",
        "generation": 2,
        "loading": false,
        "writing": false,
        "error": "",
        "message": "",
        "filter": "all",
        "batch": null,
        "offset": 0,
        "records": false,
        "data": null,
        "technical": [],
        "demands": "",
        "demand_offset": 0,
        "requery": "",
        "source_offset": 0,
        "choosing": false,
        "selected": null,
        "review": "",
        "identity": null
    }"#;
    let mut model: TaskArchiveModel = serde_json::from_str(legacy).expect("legacy task archive");
    assert!(!model.auto_new_imports);
    assert!(!model.auto_history);
    assert!(!model.identity_inbox_open);
    assert_eq!(model.identity_inbox_kind(), "all");

    model.auto_new_imports = true;
    model.identity_inbox_open = true;
    model.identity_inbox_total = 1;
    model.identity_inbox_items.push(IdentityInboxEntry {
        entity_id: "ent-99".into(),
        kind: "artist".into(),
        name: "Sakamoto".into(),
        subtitle: "JP".into(),
        link_state: None,
        candidate_count: 3,
        sample_provider: "musicbrainz".into(),
        sample_title: "Ryuichi Sakamoto".into(),
        sample_album: String::new(),
    });
    let json = serde_json::to_string(&model).expect("serialize task archive");
    let round: TaskArchiveModel = serde_json::from_str(&json).expect("deserialize task archive");
    assert_eq!(round, model);

    let f9_actions = vec![
        TaskArchiveAction::StopAllEnrichment,
        TaskArchiveAction::ToggleAutoNewImports,
        TaskArchiveAction::ToggleAutoHistory,
        TaskArchiveAction::ToggleIdentityInbox,
        TaskArchiveAction::IdentityInboxKind("release".into()),
        TaskArchiveAction::ToggleIdentityInboxUnresolved,
        TaskArchiveAction::IdentityInboxPage(10),
        TaskArchiveAction::IdentityInboxReview("ent-99".into()),
    ];
    assert_eq!(f9_actions.len(), 8);
}

#[test]
fn recent_playback_filtering_and_provider_detection() {
    let tracks = vec![
        LibraryTrackItem {
            id: "local-1".into(),
            title: "Midnight Echo".into(),
            artist: "Clara".into(),
            album: "Nocturne".into(),
            duration_sec: 215.0,
            format_badge: "FLAC".into(),
            sample_rate_hz: Some(96_000),
            bit_depth: Some(24),
            ..Default::default()
        },
        LibraryTrackItem {
            id: "ncm:12345".into(),
            title: "Cloud Drift".into(),
            artist: "Sora".into(),
            album: "Skyline".into(),
            duration_sec: 180.0,
            format_badge: "MP3 320k".into(),
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            ..Default::default()
        },
        LibraryTrackItem {
            id: "bili:BV1xx".into(),
            title: "Live Session".into(),
            artist: "Clara".into(),
            album: "Studio".into(),
            duration_sec: 240.0,
            format_badge: "WAV".into(),
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            ..Default::default()
        },
    ];

    assert_eq!(track_provider_key(&tracks[0]), "local");
    assert_eq!(track_provider_key(&tracks[1]), "ncm");
    assert_eq!(track_provider_key(&tracks[2]), "bili");
    assert_eq!(
        distinct_recent_providers(&tracks),
        vec!["local", "ncm", "bili"]
    );
    assert_eq!(recent_provider_label("radio"), "电台");
    assert_eq!(recent_provider_label("network"), "网络源");

    assert!(track_matches_format_filter(&tracks[0], "lossless"));
    assert!(track_matches_format_filter(&tracks[0], "hires"));
    assert!(!track_matches_format_filter(&tracks[1], "lossless"));
    assert!(!track_matches_format_filter(&tracks[1], "hires"));
    assert!(track_matches_format_filter(&tracks[2], "lossless"));
    assert!(!track_matches_format_filter(&tracks[2], "hires"));

    assert_eq!(filter_recent_tracks(&tracks, "clara", "all", "all").len(), 2);
    assert_eq!(
        filter_recent_tracks(&tracks, "clara", "local", "hires").len(),
        1
    );
    assert_eq!(
        filter_recent_tracks(&tracks, "cloud", "ncm", "lossless").len(),
        0
    );

    assert_eq!(next_recent_format_filter("all"), "lossless");
    assert_eq!(next_recent_format_filter("lossless"), "hires");
    assert_eq!(next_recent_format_filter("hires"), "all");
    assert_eq!(recent_format_filter_label("hires"), "Hi-Res");
}

#[test]
fn playlist_migration_delta_and_maintenance_action_surface() {
    assert_eq!(
        format_conflict_delta(true, 10, Some(10)),
        "曲目数量一致，内容存在差异"
    );
    assert_eq!(
        format_conflict_delta(true, 8, Some(11)),
        "原版比 GPUI 多 3 首"
    );
    assert_eq!(
        format_conflict_delta(true, 12, Some(9)),
        "GPUI 比原版多 3 首"
    );
    assert_eq!(
        format_conflict_delta(false, 0, Some(5)),
        "GPUI 已删除，原版保留 5 首"
    );
    assert_eq!(
        format_conflict_delta(true, 4, None),
        "原版已删除，GPUI 保留 4 首"
    );
    assert_eq!(MigrationDialogModel::default().conflicts.len(), 0);

    let act = LocalPagesAction::Maintenance(MaintenanceAction::RecentPlayTrack {
        track_id: "local-1".into(),
        track_ids: vec!["local-1".into(), "ncm:12345".into()],
    });
    assert!(matches!(
        act,
        LocalPagesAction::Maintenance(MaintenanceAction::RecentPlayTrack { .. })
    ));
}

#[test]
fn loudness_confirm_label_and_inbox_section_tool_mapping() {
    let mut dlg = MaintenanceDialogModel::default();
    assert_eq!(loudness_confirm_label(&dlg), "开始离线扫描");

    // Running always displays "停止分析" even if completed reached total.
    dlg.loudness_running = true;
    dlg.loudness_total = 2;
    dlg.loudness_completed = 2;
    dlg.loudness_items.push(MaintenanceLoudnessRow {
        track_id: "t1".into(),
        status: "measured".into(),
        ..Default::default()
    });
    assert_eq!(loudness_confirm_label(&dlg), "停止分析");

    // Stopped with completed >= total and non-empty items displays "完成".
    dlg.loudness_running = false;
    assert_eq!(loudness_confirm_label(&dlg), "完成");

    // Partial completion (e.g. cancelled mid-run) returns to "开始离线扫描".
    dlg.loudness_completed = 1;
    assert_eq!(loudness_confirm_label(&dlg), "开始离线扫描");

    // Empty item list with completed == total (e.g. after cache clear) returns to "开始离线扫描".
    dlg.loudness_completed = 2;
    dlg.loudness_items.clear();
    assert_eq!(loudness_confirm_label(&dlg), "开始离线扫描");

    // Dialog section -> full-page maintenance workspace tool mapping.
    assert_eq!(
        inbox_section_to_maintenance_tool("health"),
        MaintenanceTool::Health
    );
    assert_eq!(
        inbox_section_to_maintenance_tool("files"),
        MaintenanceTool::Duplicates
    );
    assert_eq!(
        inbox_section_to_maintenance_tool("metadata"),
        MaintenanceTool::IdentityInbox
    );
    assert_eq!(
        inbox_section_to_maintenance_tool("inbox"),
        MaintenanceTool::Inbox
    );
    assert_eq!(
        inbox_section_to_maintenance_tool("unknown"),
        MaintenanceTool::Inbox
    );

    dlg.active_section = "files".into();
    assert_eq!(
        inbox_section_to_maintenance_tool(dlg.effective_section()),
        MaintenanceTool::Duplicates
    );
}
