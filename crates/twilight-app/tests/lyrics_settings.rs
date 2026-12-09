#![cfg(feature = "full")]
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use twilight_app::lyrics_settings::{Draft, apply};
use twilight_core::{AppCore, AppCorePaths};
use twilight_pages::playing_music::LyricsAppearanceSettings as Appearance;

#[test]
fn quick_controls_match_electron_fan_out_without_erasing_independent_layers() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/lyrics-settings-source.json")).unwrap();
    let initial: Appearance = serde_json::from_value(fixture["baseline"].clone()).unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let actual = apply(&initial, &case["patch"]).unwrap();
        let expected: Appearance = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(actual, expected, "Electron contract: {}", case["patch"]);
    }
    assert_eq!(
        apply(&initial, &json!({"fontWeight":600.0}))
            .unwrap()
            .font_weight,
        600
    );
    assert!(apply(&initial, &json!({"amllSpring":true})).is_err());
}

#[test]
fn draft_previews_debounces_rebases_and_retries_failed_save_then_restarts() {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(temp.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    let mut draft = Draft::default();
    let now = Instant::now();
    let preview = draft
        .stage(&core, "fontSize".into(), json!(30.), now)
        .unwrap();
    assert_eq!(preview.styles.translation.font_size, 30.);
    assert!(core.settings().snapshot().lyrics_appearance.is_none());
    draft
        .stage(
            &core,
            "fontSize".into(),
            json!(32.),
            now + Duration::from_millis(100),
        )
        .unwrap();
    assert!(!draft.due(now + Duration::from_millis(279)));
    assert!(draft.due(now + Duration::from_millis(280)));
    core.update_settings(|s| {
        let mut appearance = Appearance::from_stored(s.lyrics_appearance.as_ref());
        appearance.cover_gap = 93.;
        appearance.styles.translation.line_height = 2.6;
        s.lyrics_appearance = Some(serde_json::to_value(appearance).unwrap());
        s.lyrics_presets = Some(json!({"activeId":"kept-profile"}));
        twilight_core::settings_commands::set_boolean(s, "onlineLyricsFallback", true).unwrap();
    })
    .unwrap();
    let blocker = paths.settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    assert!(draft.save(&core).is_err());
    assert!(draft.dirty() && !draft.error.is_empty() && !draft.due(now + Duration::from_secs(5)));
    assert_eq!(draft.preview.as_ref().unwrap().font_size, 32.);
    assert_eq!(
        core.settings()
            .snapshot()
            .lyrics_appearance
            .as_ref()
            .unwrap()["fontSize"],
        18.
    );
    std::fs::remove_dir(blocker).unwrap();
    let saved = draft.save(&core).unwrap();
    assert_eq!(
        (
            saved.font_size,
            saved.cover_gap,
            saved.styles.translation.line_height
        ),
        (32., 93., 2.6)
    );
    assert!(!draft.dirty() && draft.preview.is_none() && draft.error.is_empty());
    drop(core);
    let restored = AppCore::bootstrap(paths, None, false).unwrap();
    let settings = restored.settings().snapshot();
    assert_eq!(
        Appearance::from_stored(settings.lyrics_appearance.as_ref()),
        saved
    );
    assert_eq!(settings.lyrics_presets.unwrap()["activeId"], "kept-profile");
    assert!(settings.online_lyrics_fallback);
}
