use super::*;

#[test]
fn all_modal_dialog_kinds_stays_28_and_source_has_zero_ready_fallbacks() {
    assert_eq!(ALL_MODAL_DIALOG_KINDS.len(), 28);
    let unique: std::collections::HashSet<DialogKind> =
        ALL_MODAL_DIALOG_KINDS.iter().copied().collect();
    assert_eq!(unique.len(), 28);
    assert!(unique.contains(&DialogKind::PlaylistMigration));
    let dialogs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/dialogs");
    let modules = std::fs::read_dir(&dialogs)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    for path in std::iter::once(dialogs.with_extension("rs")).chain(modules) {
        if path.extension().is_some_and(|ext| ext == "rs") {
            let src = std::fs::read_to_string(&path).unwrap();
            assert!(
                !src.contains("\u{2014} ready."),
                "placeholder in {}",
                path.display()
            );
        }
    }
}

#[test]
fn dialogs_view_model_legacy_json_deserializes_with_defaults() {
    let legacy = r#"{
        "active_dialog": "queueSavePlaylist",
        "onboarding_step": 0,
        "command_query": "",
        "track_editor": {
            "track_id": "",
            "title": "",
            "artist": "",
            "album": "",
            "album_artist": "",
            "year": "",
            "track_number": "",
            "genre": "",
            "comment": "",
            "codec_summary": "",
            "sample_rate_hz": 0,
            "bit_depth": 0
        },
        "album_edit_title": "",
        "import_folders": [],
        "external_playlist_input": "",
        "playlist_name_input": "深夜歌单",
        "selected_zone_name": "",
        "stats_clear_scope": "All Time",
        "navigation_page_toggles": [],
        "task_center_open": false,
        "do_not_disturb": false,
        "tasks": [],
        "experience_flyout_open": false,
        "experience_flyout_title": "",
        "experience_flyout_body": ""
    }"#;
    let parsed: DialogsViewModel = serde_json::from_str(legacy).expect("legacy DialogsViewModel");
    assert_eq!(parsed.active_dialog, Some(DialogKind::QueueSavePlaylist));
    assert_eq!(parsed.playlist_name_input, "深夜歌单");
    assert!(!parsed.queue_save_pending);
    assert!(parsed.queue_save_error.is_empty());
    assert_eq!(parsed.queue_track_count, 0);
    assert!(parsed.queue_add_to_playlist.local_playlists.is_empty());
    assert_eq!(parsed.ncm_playlist.mode, NcmPlaylistMode::Add);
    assert!(parsed.login_disclaimer.provider_id.is_empty());
    assert!(parsed.workshop_delete.project_id.is_empty());
    assert!(parsed.zone_modal.zones.is_empty());
    assert!(parsed.experience_flyout.plugin_id.is_empty());
    assert_eq!(
        parsed.experience_flyout.content,
        ExperienceFlyoutContent::Static
    );

    let mut flyout_vm = DialogsViewModel::default();
    flyout_vm.experience_flyout_open = true;
    flyout_vm.experience_flyout_title = "Telemetry".into();
    flyout_vm.experience_flyout = ExperienceFlyoutState {
        plugin_id: "com.test.plugin".into(),
        button_id: Some("btn-1".into()),
        experience_id: Some("exp-1".into()),
        content: ExperienceFlyoutContent::Declarative {
            plugin_id: "com.test.plugin".into(),
            experience_id: "exp-1".into(),
            schema_json: serde_json::json!({
                "version": 1,
                "root": { "kind": "text", "text": "Hello" }
            }),
            last_result: Some("OK".into()),
            error: None,
        },
    };
    let encoded = serde_json::to_string(&flyout_vm).expect("serialize flyout vm");
    let decoded: DialogsViewModel = serde_json::from_str(&encoded).expect("deserialize flyout vm");
    assert_eq!(decoded.experience_flyout, flyout_vm.experience_flyout);
}

#[test]
fn zone_modal_draft_validation_covers_create_connect_handoff_remove_and_composer() {
    let mut draft = ZoneModalDraft {
        zones: vec![
            ZoneModalZoneItem {
                id: "local".into(),
                name: "此电脑主会话".into(),
                connected: true,
                peer_configured: true,
                adaptive_supported: true,
                queue_total: 4,
                ..Default::default()
            },
            ZoneModalZoneItem {
                id: "zone-1".into(),
                name: "书房".into(),
                connected: true,
                peer_name: Some("Study Bridge".into()),
                peer_configured: true,
                adaptive_supported: true,
                queue_total: 2,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    assert!(draft.validate_create("").is_err());
    assert!(draft.validate_create("书房").is_err());
    assert!(draft.validate_create("客厅").is_ok());

    draft.target_zone_id = "local".into();
    assert!(draft.validate_remove().is_err());
    assert!(draft.validate_connect().is_err());

    draft.target_zone_id = "zone-1".into();
    assert!(draft.validate_remove().is_ok());
    assert!(draft.validate_connect().is_err());

    draft.target_zone_id = "local".into();
    draft.handoff_target_id = Some("zone-1".into());
    // Target has 2 tracks -> replace confirmation required
    assert!(draft.validate_handoff().is_err());
    draft.replace_confirmed = true;
    assert!(draft.validate_handoff().is_ok());

    // Composer validation
    draft.selected_member_ids = vec!["local".into()];
    assert!(draft.validate_composer("").is_err());
    draft.selected_member_ids.push("zone-1".into());
    let (group_name, src) = draft.validate_composer("").expect("valid group");
    assert_eq!(group_name, "此电脑主会话 + 书房");
    assert_eq!(src, "local");
}

#[test]
fn new_dialog_actions_construct_and_compare_cleanly() {
    let actions = [
        DialogsAction::QueueAddToPlaylist(QueueAddToPlaylistAction::StartCreate("local".into())),
        DialogsAction::QueueAddToPlaylist(QueueAddToPlaylistAction::AddLocal("Favorites".into())),
        DialogsAction::NcmPlaylist(NcmPlaylistAction::SwitchToCreate),
        DialogsAction::NcmPlaylist(NcmPlaylistAction::ConfirmCreate),
        DialogsAction::ZoneModal(ZoneDialogAction::ToggleResume(true)),
        DialogsAction::ZoneModal(ZoneDialogAction::SetComposerDelay("zone-1".into(), 45)),
    ];
    assert_eq!(actions.len(), 6);
}
