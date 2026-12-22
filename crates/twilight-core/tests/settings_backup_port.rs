use serde_json::{Value, json};
use twilight_core::{
    settings::{SettingsResetGroup, SettingsStore},
    settings_backup::{self, PluginThemes},
};
fn setup() -> (tempfile::TempDir, SettingsStore) {
    let d = tempfile::tempdir().unwrap();
    let store =
        SettingsStore::load_or_default(d.path().join("settings.json"), d.path().join("cache"))
            .unwrap();
    (d, store)
}
#[test]
fn backup_keeps_valid_player_backgrounds_and_defaults_unknown_values_to_blur() {
    use twilight_core::NowPlayingBackground::{Blur, Fluid, Solid};
    let (_dir, store) = setup();
    for (patch, expected) in [
        (r#"{"nowPlayingBackground":"fluid"}"#, Fluid),
        (r#"{"theme":"dark"}"#, Fluid),
        (r#"{"nowPlayingBackground":"solid"}"#, Solid),
        (r#"{"nowPlayingBackground":"invalid"}"#, Blur),
    ] {
        let prepared = store.prepare_portable(patch, &PluginThemes::new()).unwrap();
        store.commit_portable(prepared).unwrap();
        assert_eq!(store.snapshot().now_playing_background, expected);
    }
}
#[test]
fn the_chosen_playing_page_survives_restored_backups_and_a_restart() {
    use twilight_core::NowPlayingLayout::{AppleMusic, Classic};
    let (dir, store) = setup();
    assert_eq!(store.snapshot().now_playing_layout, Classic);
    let classic_backup = store.export_portable().unwrap();
    store
        .update(|s| s.now_playing_layout = AppleMusic)
        .unwrap();
    for text in [classic_backup.as_str(), r#"{"theme":"dark"}"#] {
        let prepared = store.prepare_portable(text, &PluginThemes::new()).unwrap();
        store.commit_portable(prepared).unwrap();
        assert_eq!(store.snapshot().now_playing_layout, AppleMusic);
    }
    drop(store);
    let reopened =
        SettingsStore::load_or_default(dir.path().join("settings.json"), dir.path().join("cache"))
            .unwrap();
    assert_eq!(reopened.snapshot().now_playing_layout, AppleMusic);
}
#[test]
fn electron_v2_with_themes_and_flat_patches_round_trip_after_restart() {
    let (d, s) = setup();
    let mut original: Value =
        serde_json::from_str(include_str!("fixtures/settings_backup_v2.json")).unwrap();
    let cache = d.path().join("cache");
    original["settings"]["cachePath"] = json!(cache);
    original["settings"]["musicCachePath"] = json!(cache);
    original["settings"]["language"] = json!("en");
    original["settings"]["developerMode"] = json!(true);
    let p = s
        .prepare_portable(&original.to_string(), &Default::default())
        .unwrap();
    s.commit_portable(p).unwrap();
    let backup: Value = serde_json::from_str(&s.export_portable().unwrap()).unwrap();
    assert_eq!(backup["schemaVersion"], 2);
    assert_eq!(backup["settings"]["language"], "en-US");
    assert_eq!(backup["themeLibrary"], original["themeLibrary"]);
    assert!(backup["settings"].get("remoteControlNativeOptIn").is_none());
    let old = s
        .prepare_portable(
            r#"{"theme":"dark","remoteControlNativeOptIn":true}"#,
            &PluginThemes::new(),
        )
        .unwrap();
    s.commit_portable(old).unwrap();
    drop(s);
    let opened = SettingsStore::load_or_default(d.path().join("settings.json"), &cache).unwrap();
    let s = opened.snapshot();
    assert!(s.developer_mode);
    let v = serde_json::to_value(s).unwrap();
    assert_eq!(v["theme"], "dark");
    assert_eq!(v["language"], "en-US");
    assert_eq!(v["remoteControlNativeOptIn"], false);
}
#[test]
fn validation_denies_changed_paths_and_stale_receipts_without_any_write() {
    let (d, s) = setup();
    let old = s.snapshot();
    let p = s
        .prepare_portable(r#"{"theme":"dark"}"#, &Default::default())
        .unwrap();
    s.update(|v| v.developer_mode = true).unwrap();
    assert!(s.commit_portable(p).is_err());
    let keep = s.snapshot();
    for bad in [
        r#"{"schemaVersion":2,"settings":{},"themeLibrary":[]}"#,
        r#"{"libraryFolders":["D:/foreign-path"]}"#,
        "[",
        "null",
        "[]",
    ] {
        assert!(
            s.prepare_portable(bad, &Default::default()).is_err(),
            "{bad}"
        );
        assert_eq!(s.snapshot(), keep);
    }
    assert!(
        s.prepare_portable(
            &"x".repeat(settings_backup::MAX_BYTES + 1),
            &Default::default()
        )
        .is_err()
    );
    assert!(!d.path().join("theme-library.json").exists());
    assert_eq!(old.theme, keep.theme);
}
#[test]
fn four_resets_preserve_user_owned_settings_outside_the_clicked_group() {
    let (_, s) = setup();
    let mut p = s.snapshot();
    p.light_accent_color = "rose".into();
    p.software_volume = 0.18;
    p.online_lyrics_fallback = true;
    p.lyrics_presets = Some(json!([]));
    p.audio_exclusive_mode = true;
    for g in [
        SettingsResetGroup::Appearance,
        SettingsResetGroup::Playback,
        SettingsResetGroup::Lyrics,
        SettingsResetGroup::DesktopLyrics,
    ] {
        p.reset_group(g);
        assert_eq!(p.light_accent_color, "rose");
        assert_eq!(p.software_volume, 0.18);
        assert!(p.online_lyrics_fallback);
    }
    assert!(!p.audio_exclusive_mode);
    assert_eq!(p.lyrics_appearance.as_ref().unwrap()["fontSize"], 30);
    assert_eq!(p.desktop_lyrics.as_ref().unwrap()["enabled"], false);
    assert!(p.lyrics_presets.is_some());
}
#[test]
fn theme_history_survives_and_missing_sources_use_builtin_without_losing_profiles() {
    let (d, s) = setup();
    let mut lib = json!({"schemaVersion":1,"activeTheme":{"kind":"plugin","pluginId":"absent","themeId":"missing"},"profiles":[],"windowInheritance":{"miniPlayer":true,"desktopLyrics":true},"profileHistory":{}});
    let mut profile = json!({"schemaVersion":2,"id":"user:backup","name":"Backup","description":"","baseThemeId":"builtin:studio-split","source":{"kind":"builtin-preset","presetId":"builtin:studio-split"},"createdAt":"2026-07-23T00:00:00.000Z","updatedAt":"2026-07-23T00:00:00.000Z","overrides":{"pureWhite":{},"dark":{}},"modes":{}});
    lib["profiles"] = json!([profile]);
    profile["name"] = json!("Earlier Backup");
    lib["profileHistory"]["user:backup"] =
        json!([{"savedAt":"2026-07-23T00:01:00.000Z","profile":profile}]);
    let input = json!({"schemaVersion":2,"settings":{"developerMode":true},"themeLibrary":lib});
    let p = s
        .prepare_portable(&input.to_string(), &Default::default())
        .unwrap();
    s.commit_portable(p).unwrap();
    let encoded = s.export_portable().unwrap();
    if let Some(file) = std::env::var_os("TWILIGHT_SETTINGS_BACKUP_WIRE_OUT") {
        std::fs::write(file, &encoded).unwrap();
    }
    let round: Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(
        round["themeLibrary"]["activeTheme"]["id"],
        "builtin:twilight-echo-default"
    );
    assert_eq!(round["themeLibrary"]["profiles"][0]["name"], "Backup");
    assert_eq!(
        round["themeLibrary"]["profileHistory"]["user:backup"][0]["profile"]["name"],
        "Earlier Backup"
    );
    let reset = s.prepare_group(SettingsResetGroup::Appearance).unwrap();
    s.commit_portable(reset).unwrap();
    let after: Value = serde_json::from_str(
        &std::fs::read_to_string(d.path().join("theme-library.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        after["profileHistory"],
        round["themeLibrary"]["profileHistory"]
    );
}

#[tokio::test]
async fn confirmed_runtime_restore_and_group_changes_leave_catalog_and_plugin_files_intact() {
    use twilight_core::{
        TwilightRuntime, TwilightRuntimeConfig,
        twilight_db::library::{TrackInput, get_track_by_id, upsert_tracks},
    };
    let dir = tempfile::tempdir().unwrap();
    let cfg = || TwilightRuntimeConfig::isolated(dir.path(), None);
    let app = TwilightRuntime::new(cfg()).unwrap();
    app.choose_metadata_setup(false).await.unwrap();
    app.app()
        .update_settings(|p| {
            p.watch_library = false;
            p.onboarding_completed = true;
            p.reset_group(SettingsResetGroup::Playback);
            p.previous_button_action = twilight_core::settings::PreviousButtonAction::Previous;
            p.light_accent_color = "rose".into();
            p.software_volume = 0.28;
        })
        .unwrap();
    let catalog = app.app().db();
    upsert_tracks(
        catalog,
        &[TrackInput {
            id: "keep".into(),
            file_path: dir.path().join("owned.wav").display().to_string(),
            title: "Retained album".into(),
            source: "local".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let file = dir.path().join("plugin-fixture.txt");
    std::fs::write(&file, "keep installed plugin").unwrap();
    let store = app.app().settings();
    let old = store.snapshot();
    let canceled = store
        .prepare_portable(
            r#"{"language":"en","developerMode":true}"#,
            &Default::default(),
        )
        .unwrap();
    drop(canceled);
    assert_eq!(store.snapshot(), old);
    let selected = store
        .prepare_portable(
            r#"{"language":"en","developerMode":true}"#,
            &Default::default(),
        )
        .unwrap();
    app.app().restore_portable_settings(selected).unwrap();
    let rejected = store.prepare_portable(
        r#"{"cachePath":"Z:/untrusted-new-root"}"#,
        &Default::default(),
    );
    assert!(rejected.is_err());
    for g in [
        SettingsResetGroup::Playback,
        SettingsResetGroup::Appearance,
        SettingsResetGroup::Lyrics,
        SettingsResetGroup::DesktopLyrics,
    ] {
        let p = store.prepare_group(g).unwrap();
        app.app().restore_portable_settings(p).unwrap();
    }
    assert_eq!(store.snapshot().software_volume, 0.28);
    assert_eq!(store.snapshot().light_accent_color, "rose");
    assert_eq!(
        store.snapshot().previous_button_action,
        twilight_core::settings::PreviousButtonAction::Restart
    );
    let dump = store.export_portable().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&dump).unwrap()["schemaVersion"],
        2
    );
    drop(app);
    let reopened = TwilightRuntime::new(cfg()).unwrap();
    assert!(reopened.app().settings().snapshot().developer_mode);
    assert_eq!(
        get_track_by_id(reopened.app().db(), "keep")
            .unwrap()
            .unwrap()
            .title,
        "Retained album"
    );
    assert_eq!(
        std::fs::read_to_string(file).unwrap(),
        "keep installed plugin"
    );
}

#[test]
fn library_root_picker_grants_survive_removal_for_this_session_but_not_foreign_roots() {
    let (d, s) = setup();
    let folder = d.path().join("owned");
    std::fs::create_dir(&folder).unwrap();
    let picked = folder.display().to_string();
    s.update(|v| v.library_folders.push(picked.clone()))
        .unwrap();
    s.update(|v| v.library_folders.clear()).unwrap();
    let p = s
        .prepare_portable(
            &json!({"libraryFolders":[picked]}).to_string(),
            &Default::default(),
        )
        .unwrap();
    s.commit_portable(p).unwrap();
    assert_eq!(s.snapshot().library_folders.len(), 1);
}

#[test]
fn real_theme_write_failure_rolls_back_settings_on_disk_and_in_memory() {
    let (d, s) = setup();
    s.update(|v| v.developer_mode = false).unwrap();
    let prior = s.snapshot();
    let wire = json!({"schemaVersion":2,"settings":{"developerMode":true},"themeLibrary":twilight_theme::ThemeLibraryDocument::default()});
    let p = s
        .prepare_portable(&wire.to_string(), &Default::default())
        .unwrap();
    std::fs::create_dir(d.path().join("theme-library.json.tmp")).unwrap();
    assert!(s.commit_portable(p).is_err());
    assert_eq!(s.snapshot(), prior);
    drop(s);
    let opened =
        SettingsStore::load_or_default(d.path().join("settings.json"), d.path().join("cache"))
            .unwrap();
    assert_eq!(opened.snapshot(), prior);
}

#[test]
fn flat_import_and_lyrics_reset_do_not_require_an_unrelated_theme_library() {
    let (d, s) = setup();
    std::fs::write(
        d.path().join("theme-library.json"),
        "incomplete existing theme",
    )
    .unwrap();
    let p = s
        .prepare_portable(r#"{"language":"en"}"#, &Default::default())
        .unwrap();
    s.commit_portable(p).unwrap();
    let group = s.prepare_group(SettingsResetGroup::Lyrics).unwrap();
    s.commit_portable(group).unwrap();
    assert_eq!(
        std::fs::read_to_string(d.path().join("theme-library.json")).unwrap(),
        "incomplete existing theme"
    );
}
#[test]
fn builtin_picker_changes_only_inherited_bar_shape_and_survives_restart() {
    use twilight_theme::BuiltInThemePresetId::{AuroraReference,StudioSplit,ZenMinimal};
    let (dir,store)=setup();
    let customized=json!({"mode":"standard","modeSource":"theme","layout":{"right":["queue"]},"visibility":"always"});
    store.update(|s|s.player_bar=Some(customized.clone())).unwrap();
    let first=store.activate_builtin_theme(AuroraReference).unwrap();
    let lyrics=first.desktop_lyrics.as_ref().unwrap();
    assert_eq!(lyrics["highlightStart"],"#aca0ff");
    assert_eq!(lyrics["highlightEnd"],lyrics["highlightStart"]);
    let mini=first.mini_player.as_ref().unwrap();
    assert_eq!(mini["profiles"][mini["activeStyleId"].as_str().unwrap()]["appearance"]["accentMode"],"custom");
    let mut expected=customized;
    expected["mode"]=json!("compact");
    assert_eq!(first.player_bar,Some(expected.clone()));
    store.update(|s|{let b=s.player_bar.as_mut().unwrap();b["modeSource"]=json!("user");}).unwrap();
    expected["modeSource"]=json!("user");
    let path=dir.path().join("theme-library.json");
    let mut doc:Value=serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    doc["windowInheritance"]=json!({"miniPlayer":false,"desktopLyrics":false});
    std::fs::write(&path,serde_json::to_vec(&doc).unwrap()).unwrap();
    let second=store.activate_builtin_theme(StudioSplit).unwrap();
    assert_eq!(second.player_bar,Some(expected.clone()));
    assert_eq!(second.desktop_lyrics,first.desktop_lyrics);
    assert_eq!(second.mini_player,first.mini_player);
    let lib:Value=serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(lib["activeTheme"]["id"],"builtin:studio-split");
    drop(store);
    let opened=SettingsStore::load_or_default(dir.path().join("settings.json"),dir.path().join("cache")).unwrap();
    assert_eq!(opened.snapshot().player_bar,Some(expected));
    assert_eq!(opened.snapshot().active_theme,second.active_theme);
    std::fs::write(&path,b"invalid theme library").unwrap();
    assert!(opened.activate_builtin_theme(ZenMinimal).is_err());
    assert_eq!(opened.snapshot().active_theme,second.active_theme);
    assert_eq!(std::fs::read(&path).unwrap(),b"invalid theme library");
}
