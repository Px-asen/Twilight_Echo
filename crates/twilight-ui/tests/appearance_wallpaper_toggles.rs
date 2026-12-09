use twilight_ui::workspaces::appearance_workspace::{
    BackgroundCustomizerActions, BackgroundCustomizerModel, WallpaperCoverageToggle,
    clear_wallpaper_coverage_toggles, request_wallpaper_coverage_toggle,
    take_wallpaper_coverage_toggles,
};

#[test]
fn background_customizer_model_defaults_mini_cover_and_playback_bg_to_true() {
    let default_model = BackgroundCustomizerModel::default();
    assert!(default_model.mini_cover);
    assert!(default_model.playback_bg);
    assert!(!default_model.wallpaper_bridge_available);
    assert!(!default_model.wallpaper_active);
    assert!(!default_model.wallpaper_toggle_pending);
    assert!(default_model.wallpaper_toggle_error.is_none());

    // Legacy JSON lacking the new Wallpaper Engine toggle fields must still deserialize
    // with `mini_cover == true` and `playback_bg == true`.
    let legacy_json = r##"{
        "embedded": true,
        "compactToolbar": false,
        "inheritGlobal": true,
        "colorHex": "#17181a"
    }"##;
    let parsed: BackgroundCustomizerModel =
        serde_json::from_str(legacy_json).expect("deserialize legacy BackgroundCustomizerModel");
    assert!(parsed.embedded);
    assert!(parsed.mini_cover);
    assert!(parsed.playback_bg);
    assert!(!parsed.wallpaper_bridge_available);
}

#[test]
fn background_customizer_model_roundtrips_camel_case_wallpaper_fields() {
    let model = BackgroundCustomizerModel {
        wallpaper_bridge_available: true,
        wallpaper_active: true,
        wallpaper_kind_label: "scene".into(),
        mini_cover: false,
        playback_bg: true,
        wallpaper_toggle_pending: true,
        wallpaper_toggle_error: Some("设置失败：bridge offline".into()),
        ..BackgroundCustomizerModel::default()
    };

    let val = serde_json::to_value(&model).expect("serialize");
    assert_eq!(val["wallpaperBridgeAvailable"], serde_json::json!(true));
    assert_eq!(val["wallpaperActive"], serde_json::json!(true));
    assert_eq!(val["wallpaperKindLabel"], serde_json::json!("scene"));
    assert_eq!(val["miniCover"], serde_json::json!(false));
    assert_eq!(val["playbackBg"], serde_json::json!(true));
    assert_eq!(val["wallpaperTogglePending"], serde_json::json!(true));
    assert_eq!(
        val["wallpaperToggleError"],
        serde_json::json!("设置失败：bridge offline")
    );

    let decoded: BackgroundCustomizerModel = serde_json::from_value(val).expect("deserialize");
    assert_eq!(decoded, model);

    // Ensure BackgroundCustomizerActions remains unchanged and default-constructible
    let actions = BackgroundCustomizerActions::default();
    assert!(actions.on_update.is_none());
}

#[test]
fn wallpaper_coverage_toggle_queue_roundtrips_without_bg_update_actions() {
    clear_wallpaper_coverage_toggles();
    assert!(take_wallpaper_coverage_toggles().is_empty());

    request_wallpaper_coverage_toggle(WallpaperCoverageToggle::MiniCover(false));
    request_wallpaper_coverage_toggle(WallpaperCoverageToggle::PlaybackBg(false));
    request_wallpaper_coverage_toggle(WallpaperCoverageToggle::PlaybackBg(true));

    let drained = take_wallpaper_coverage_toggles();
    assert_eq!(
        drained,
        vec![
            WallpaperCoverageToggle::MiniCover(false),
            WallpaperCoverageToggle::PlaybackBg(false),
            WallpaperCoverageToggle::PlaybackBg(true),
        ]
    );
    assert!(take_wallpaper_coverage_toggles().is_empty());
}
