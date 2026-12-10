use twilight_core::exploration::{
    CANONICAL_CREDIT_ROLES, TrackCreditEntry, TrackSourceOption, credit_role_label,
};
use twilight_pages::album_rating::{AlbumTagsModel, TagEdit};
use twilight_pages::dialogs::TrackTagEditorModel;
use twilight_pages::dialogs::import_dialog::{
    ImportDialogCommand, ImportDialogModel, ImportExclusionItem,
};
use twilight_pages::dialogs::track_info::{
    CurationDialogAction, TAG_COLOR_SWATCHES, TrackInfoCommand, TrackInfoCreditItem,
    TrackInfoDialogModel, TrackInfoSourceItem, TrackInfoTagItem,
};

#[test]
fn import_dialog_model_handles_selection_scan_phases_exclusions_and_commands() {
    let folders = vec!["D:/Music/Rock".to_string(), "D:/Music/Jazz".to_string()];
    let mut model = ImportDialogModel::default();

    // Uninitialized selection defaults to all configured import folders.
    assert_eq!(model.effective_selected_folders(&folders), folders);
    assert!(model.is_folder_selected("D:/Music/Rock", &folders));
    assert!(model.is_folder_selected("D:/Music/Jazz", &folders));

    // Toggling off Rock leaves only Jazz selected.
    model.toggle_folder_selection("D:/Music/Rock", &folders);
    assert_eq!(
        model.effective_selected_folders(&folders),
        vec!["D:/Music/Jazz".to_string()]
    );
    assert!(!model.is_folder_selected("D:/Music/Rock", &folders));

    // Toggling off the last folder keeps selection empty rather than auto-reselecting all.
    model.toggle_folder_selection("D:/Music/Jazz", &folders);
    assert!(model.effective_selected_folders(&folders).is_empty());

    // Re-enabling Rock selects only Rock.
    model.toggle_folder_selection("D:/Music/Rock", &folders);
    assert_eq!(
        model.effective_selected_folders(&folders),
        vec!["D:/Music/Rock".to_string()]
    );

    // Scan phases and live counters (zero mock defaults).
    assert_eq!(model.checked_files, 0);
    assert_eq!(model.parsed_files, 0);
    assert_eq!(model.indexed_tracks, 0);
    assert_eq!(model.failed_files, 0);
    assert_eq!(model.phase_label(), "等待扫描");
    assert!(!model.is_active_scan());

    for (state, expected_label, expected_active) in [
        ("running", "正在扫描文件夹", true),
        ("paused", "扫描已暂停", true),
        ("cancelling", "正在取消扫描", true),
        ("completed", "扫描已完成，曲库已更新", false),
        ("cancelled", "扫描已取消", false),
        ("failed", "扫描失败", false),
        ("idle", "等待扫描", false),
    ] {
        model.scan_state = state.to_string();
        assert_eq!(model.phase_label(), expected_label);
        assert_eq!(model.is_active_scan(), expected_active);
    }

    // Exclusion label derivation and count reconciliation.
    let item = ImportExclusionItem {
        path: "D:/Music/Rock/01 - Echo.flac".into(),
        label: String::new(),
        reason: "user".into(),
        created_at: 1_700_000_000_000,
    };
    assert_eq!(item.display_label(), "01 - Echo.flac");
    model.exclusions.push(item);
    assert_eq!(model.display_exclusion_count(), 1);
    model.exclusion_count = 3;
    assert_eq!(model.display_exclusion_count(), 3);

    // FIFO pending command queue round-trip (rapid 2-command sequence preserves both without dropping)
    // and JSON compatibility with legacy payloads.
    assert!(!model.has_pending_commands());
    model.push_pending_command(ImportDialogCommand::ToggleAutoEnrich(true));
    model.push_pending_command(ImportDialogCommand::RestoreExclusion(
        "D:/Music/Rock/01 - Echo.flac".into(),
    ));
    assert!(model.has_pending_commands());
    assert_eq!(model.pending_commands.len(), 2);

    let serialized = serde_json::to_string(&model).unwrap();
    let mut restored: ImportDialogModel = serde_json::from_str(&serialized).unwrap();
    assert_eq!(restored, model);
    assert_eq!(
        restored.pop_pending_command(),
        Some(ImportDialogCommand::ToggleAutoEnrich(true))
    );
    assert!(restored.has_pending_commands());
    assert_eq!(
        restored.pop_pending_command(),
        Some(ImportDialogCommand::RestoreExclusion(
            "D:/Music/Rock/01 - Echo.flac".into()
        ))
    );
    assert!(!restored.has_pending_commands());
    assert!(restored.pop_pending_command().is_none());

    let legacy_json = r#"{"scanning":false,"autoEnrich":true,"exclusionCount":2,"statusNotice":null}"#;
    let from_legacy: ImportDialogModel = serde_json::from_str(legacy_json).unwrap();
    assert!(from_legacy.auto_enrich);
    assert_eq!(from_legacy.exclusion_count, 2);
    assert!(from_legacy.exclusions.is_empty());
    assert!(!from_legacy.has_pending_commands());
}

#[test]
fn track_info_dialog_model_covers_all_9_fields_sources_12_credit_roles_and_commands() {
    let editor = TrackTagEditorModel {
        track_id: "track-1".into(),
        title: "Starlight".into(),
        artist: "Echo Quartet".into(),
        album: "Nocturne".into(),
        album_artist: "Echo Quartet".into(),
        year: "2026".into(),
        track_number: "3".into(),
        genre: "Ambient".into(),
        comment: "Mastered at 96kHz".into(),
        codec_summary: "FLAC".into(),
        sample_rate_hz: 96_000,
        bit_depth: 24,
    };
    assert_eq!(editor.title, "Starlight");
    assert_eq!(editor.comment, "Mastered at 96kHz");

    let mut ti = TrackInfoDialogModel {
        disc_number: "2".into(),
        file_path: "D:/Music/Nocturne/03 - Starlight.flac".into(),
        file_size_bytes: 44_354_560,
        duration_ms: 225_400,
        bitrate_kbps: 2850,
        rating_steps: Some(9),
        preference_state: "favorite".into(),
        available_tags: vec![
            TrackInfoTagItem {
                id: "tag:1".into(),
                name: "Hi-Res".into(),
                color: Some("#3b82f6".into()),
                assigned: true,
                member_count: 14,
            },
            TrackInfoTagItem {
                id: "tag:2".into(),
                name: "Late Night".into(),
                color: Some("#8b5cf6".into()),
                assigned: false,
                member_count: 7,
            },
        ],
        ..Default::default()
    };

    // Formatting helpers.
    assert_eq!(TrackInfoDialogModel::format_duration(ti.duration_ms), "3:45");
    assert_eq!(TrackInfoDialogModel::format_duration(3_661_000), "1:01:01");
    assert_eq!(TrackInfoDialogModel::format_duration(0), "--:--");
    assert_eq!(
        TrackInfoDialogModel::format_file_size(ti.file_size_bytes),
        "42.3 MB"
    );
    assert_eq!(
        TrackInfoDialogModel::format_rating_label(ti.rating_steps),
        "4.5 星"
    );
    assert_eq!(TrackInfoDialogModel::format_rating_label(None), "未评分");

    // Tag filtering preserves original indices.
    ti.tag_filter = "night".into();
    let filtered = ti.filtered_tags();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].0, 1);
    assert_eq!(filtered[0].1.id, "tag:2");

    // Source option conversion preserves Eq cleanly via duration_ms.
    let src_opt = TrackSourceOption {
        source_id: "src:local:1".into(),
        track_id: "track-1".into(),
        provider: "local".into(),
        label: "本地 FLAC 96kHz/24-bit".into(),
        codec: "FLAC".into(),
        sample_rate: Some(96_000),
        bit_depth: Some(24),
        bitrate: Some(2850),
        duration_sec: 225.4,
        availability: "available".into(),
        is_current: true,
        is_preferred: true,
    };
    let src_item = TrackInfoSourceItem::from(&src_opt);
    assert_eq!(src_item.duration_ms, 225_400);
    assert!(src_item.is_current && src_item.is_preferred);
    ti.sources.push(src_item);

    // Populate all 12 canonical credit roles in reverse order and confirm grouped_credits restores canonical order.
    assert_eq!(CANONICAL_CREDIT_ROLES.len(), 12);
    for (idx, &(role_key, _)) in CANONICAL_CREDIT_ROLES.iter().rev().enumerate() {
        let entry = TrackCreditEntry {
            track_id: "track-1".into(),
            ord: idx as i64,
            role: role_key.to_string(),
            raw_role: role_key.to_string(),
            artist_key: format!("artist:{role_key}"),
            person_name: format!("Person {idx}"),
            attributes: vec!["piano".into()],
            provider: "local".into(),
            target_kind: "artist".into(),
            target_id: format!("artist:{role_key}"),
        };
        ti.credits.push(TrackInfoCreditItem::from(&entry));
    }

    let grouped = ti.grouped_credits();
    assert_eq!(grouped.len(), 12);
    for ((group_role, group_label, items), &(expected_role, expected_label)) in
        grouped.iter().zip(CANONICAL_CREDIT_ROLES.iter())
    {
        assert_eq!(*group_role, expected_role);
        assert_eq!(*group_label, expected_label);
        assert_eq!(credit_role_label(group_role), expected_label);
        assert_eq!(items.len(), 1);
    }

    // Credit role cycling defaults to composer and wraps across all 12 roles.
    assert_eq!(ti.effective_credit_role(), "composer");
    let mut visited = Vec::new();
    for _ in 0..12 {
        visited.push(ti.cycle_new_credit_role());
    }
    assert_eq!(visited.len(), 12);
    assert_eq!(*visited.last().unwrap(), "composer");

    // Credit attribute parsing.
    assert_eq!(
        TrackInfoDialogModel::parse_credit_attributes("piano, background vocals；guitar / synth"),
        vec!["piano", "background vocals", "guitar", "synth"]
    );

    // FIFO pending command queue round-trip (rapid 2-command sequence preserves both without dropping)
    // and CurationDialogAction backwards compatibility.
    assert!(!ti.has_pending_commands());
    ti.push_pending_command(TrackInfoCommand::SetRating(Some(9)));
    ti.push_pending_command(TrackInfoCommand::AddCredit {
        role: "composer".into(),
        person_name: "Kenji Kawai".into(),
        attributes: vec!["orchestra".into()],
    });
    assert!(ti.has_pending_commands());
    assert_eq!(ti.pending_commands.len(), 2);

    let json = serde_json::to_string(&ti).unwrap();
    let mut parsed: TrackInfoDialogModel = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, ti);
    assert_eq!(
        parsed.pop_pending_command(),
        Some(TrackInfoCommand::SetRating(Some(9)))
    );
    assert!(parsed.has_pending_commands());
    assert!(matches!(
        parsed.pop_pending_command(),
        Some(TrackInfoCommand::AddCredit { .. })
    ));
    assert!(!parsed.has_pending_commands());
    assert!(parsed.pop_pending_command().is_none());

    let legacy_ti_json = r#"{"activeTab":1,"saving":false,"statusNotice":null,"error":""}"#;
    let legacy_ti: TrackInfoDialogModel = serde_json::from_str(legacy_ti_json).unwrap();
    assert_eq!(legacy_ti.active_tab, 1);
    assert!(legacy_ti.disc_number.is_empty());
    assert!(legacy_ti.credits.is_empty());
    assert!(!legacy_ti.has_pending_commands());

    let _existing_actions = [
        CurationDialogAction::SelectTab(2),
        CurationDialogAction::UpdateDraft(editor.clone()),
        CurationDialogAction::SaveTrackTags(editor),
        CurationDialogAction::PickImportFolder,
        CurationDialogAction::RemoveImportFolder("D:/Music".into()),
        CurationDialogAction::ToggleFolderWatch("D:/Music".into()),
        CurationDialogAction::ToggleMetadataAutoEnrich(true),
        CurationDialogAction::RestoreExclusion("D:/Music/a.flac".into()),
        CurationDialogAction::ClearExclusions,
    ];
}

#[test]
fn album_tags_color_edit_and_8_swatch_cycle_match_contract() {
    assert_eq!(TAG_COLOR_SWATCHES.len(), 8);
    assert_eq!(TagEdit::COLOR_SWATCHES, TAG_COLOR_SWATCHES);
    assert_eq!(AlbumTagsModel::TAG_COLOR_SWATCHES, TAG_COLOR_SWATCHES);

    // Cycle: None -> swatch[0] -> ... -> swatch[7] -> None -> swatch[0].
    let mut cur: Option<String> = None;
    for &expected in TAG_COLOR_SWATCHES {
        cur = TagEdit::next_color(cur.as_deref());
        assert_eq!(cur.as_deref(), Some(expected));
    }
    cur = TagEdit::next_color(cur.as_deref());
    assert_eq!(cur, None);
    cur = TagEdit::next_color(cur.as_deref());
    assert_eq!(cur.as_deref(), Some(TAG_COLOR_SWATCHES[0]));

    let edit_set = TagEdit::Color {
        id: "tag:42".into(),
        name: "Chill".into(),
        color: Some("#3b82f6".into()),
    };
    assert_eq!(edit_set.id(), Some("tag:42"));
    assert!(edit_set.label().contains("Chill"));
    assert!(edit_set.label().contains("#3b82f6"));

    let edit_clear = TagEdit::Color {
        id: "tag:42".into(),
        name: "Chill".into(),
        color: None,
    };
    assert_eq!(edit_clear.id(), Some("tag:42"));
    assert!(edit_clear.label().contains("清除"));
}
