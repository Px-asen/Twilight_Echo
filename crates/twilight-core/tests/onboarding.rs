use serde_json::json;
use twilight_core::{
    AppCore, AppCorePaths, AppSettings, CoreError,
    onboarding::{Flow, Scene::*},
};

#[test]
fn usage_is_required_and_controls_both_navigation_and_commit() {
    for (usage, sections) in [
        ("local", vec![Local]),
        ("streaming", vec![Streaming]),
        ("both", vec![Local, Streaming]),
    ] {
        let mut flow = Flow::new(&AppSettings::default());
        assert_eq!(
            flow.steps(),
            [Welcome, Usage, Player, Audio, System, Finish]
        );
        flow.next();
        flow.next();
        assert_eq!(flow.scene, Usage);
        assert!(!flow.set("usage", json!("invalid")));
        assert!(!flow.can_next());
        flow.go(Audio);
        assert_eq!(flow.scene, Usage);
        assert!(flow.set("usage", json!(usage)));
        for wanted in sections.into_iter().chain([Player, Audio, System, Finish]) {
            flow.next();
            assert_eq!(flow.scene, wanted);
        }
        let save = flow.finish("local", None);
        assert_eq!(
            save.preferences.get("ncmPlaybackQuality").is_some(),
            usage != "local"
        );
        assert_eq!(
            save.preferences.get("autoAnalyzeBpm").is_some(),
            usage != "streaming"
        );
        assert_eq!(save.exclusive, Some(false));
    }
}
#[test]
fn skip_preserves_existing_home_and_settings_even_when_reopened() {
    let mut settings = AppSettings {
        onboarding_completed: true,
        player_bar: Some(json!({"modeSource":"theme","mode":"mini"})),
        ..Default::default()
    };
    let mut flow = Flow::new(&settings);
    assert_eq!(flow.draft["playerBar"]["mode"], "mini");
    flow.next();
    let result = flow.finish("streaming", None);
    assert_eq!(result.preferences, json!({"onboardingCompleted":true}));
    assert_eq!(result.destination, "streaming");
    assert_eq!(result.exclusive, None);
    let before = serde_json::to_value(&settings).unwrap();
    result.apply(&mut settings).unwrap();
    assert_eq!(serde_json::to_value(&settings).unwrap(), before);
}
#[test]
fn discarded_provider_section_is_not_committed_but_draft_survives_backtracking() {
    let mut s = AppSettings::default();
    let mut f = Flow::new(&s);
    f.next();
    f.set("usage", json!("both"));
    f.next();
    f.set("autoAnalyzeBpm", json!(true));
    f.next();
    f.set("wantsStreamingLogin", json!(true));
    f.set("wantsPluginMarket", json!(true));
    f.set("cachePolicy.streamingAudio", json!("off"));
    f.set("ncmPlaybackQuality", json!("hires"));
    f.go(Usage);
    f.set("usage", json!("local"));
    f.go(Streaming);
    assert_eq!(f.scene, Usage);
    f.go(Local);
    assert_eq!(f.draft["autoAnalyzeBpm"], true);
    f.next();
    assert_eq!(f.scene, Player);
    f.set("openMiniPlayerOnFinish", json!(true));
    let local = f.finish("streaming", None);
    assert_eq!(local.destination, "local");
    assert!(local.mini && !local.market);
    assert!(
        !local
            .preferences
            .as_object()
            .unwrap()
            .contains_key("cachePolicy")
    );
    assert_eq!(local.exclusive, None);
    s.dark_accent_color = "rose".into();
    local.apply(&mut s).unwrap();
    assert_eq!(s.dark_accent_color, "rose");
    assert!(s.auto_analyze_bpm);
    f.go(Usage);
    f.set("usage", json!("both"));
    f.go(Streaming);
    assert_eq!(f.draft["ncmPlaybackQuality"], "hires");
    assert_eq!(f.finish("local", None).destination, "streaming-login");
    assert!(!f.finish("local", None).mini);
    let explicit = f.finish("local", Some("local"));
    assert_eq!(explicit.destination, "local");
    assert!(!explicit.mini && !explicit.market);
    f.set("wantsStreamingLogin", json!(false));
    let market = f.finish("local", None);
    assert!(market.market && !market.mini);
}
#[test]
fn standard_bar_resets_auto_hide_only_for_its_own_page() {
    let mut f = Flow::new(&AppSettings::default());
    for (k, v) in [
        ("playerBar.mode", "mini"),
        ("playerBar.visibility", "autoHide"),
        ("playerBar.playingPageMode", "compact"),
        ("playerBar.playingPageVisibility", "hidden"),
        ("playerBar.mode", "standard"),
    ] {
        assert!(f.set(k, json!(v)));
    }
    assert_eq!(f.draft["playerBar"]["visibility"], "visible");
    assert_eq!(f.draft["playerBar"]["playingPageVisibility"], "hidden");
}
#[test]
fn failure_to_open_output_or_write_preferences_does_not_finish_setup() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    assert!(
        core.playback()
            .confirm_exclusive(core.settings(), false)
            .is_err()
    );
    assert!(!core.settings().snapshot().onboarding_completed);
    assert!(
        core.try_update_settings(|s| {
            s.onboarding_completed = true;
            Err(CoreError::Conflict("settings changed".into()))
        })
        .is_err()
    );
    assert!(!core.settings().snapshot().onboarding_completed);
}
#[test]
fn playback_and_streaming_choices_reach_settings_only_from_visited_chapters() {
    let mut s = AppSettings::default();
    let mut f = Flow::new(&s);
    f.next();
    assert!(f.set("usage", json!("streaming")));
    f.next();
    assert_eq!(f.scene, Streaming);
    assert!(f.set("ncmListeningSyncEnabled", json!(!s.ncm_listening_sync_enabled)));
    assert!(!f.set("ncmListeningSyncEnabled", json!("yes")));
    f.next();
    assert_eq!(f.scene, Player);
    assert_eq!(f.draft["nowPlayingBackground"], "blur");
    assert!(f.set("nowPlayingBackground", json!("fluid")));
    assert!(f.set("autoMixMode", json!("natural")));
    assert!(f.set("trackActivationMode", json!("doubleClick")));
    assert!(!f.set("nowPlayingBackground", json!("video")));
    assert!(!f.set("autoMixMode", json!("random")));
    let save = f.finish("local", None);
    assert_eq!(save.preferences["nowPlayingBackground"], "fluid");
    assert_eq!(save.preferences["autoMixMode"], "natural");
    assert_eq!(save.preferences["trackActivationMode"], "doubleClick");
    let sync = !s.ncm_listening_sync_enabled;
    save.apply(&mut s).unwrap();
    assert_eq!(s.ncm_listening_sync_enabled, sync);
    assert_eq!(serde_json::to_value(s.auto_mix_mode).unwrap(), "natural");
    assert_eq!(serde_json::to_value(s.track_activation_mode).unwrap(), "doubleClick");
    assert_eq!(serde_json::to_value(s.now_playing_background).unwrap(), "fluid");

    // Choices made on a chapter that was never reached stay out.
    let mut f = Flow::new(&AppSettings::default());
    f.next();
    f.set("usage", json!("local"));
    f.set("autoMixMode", json!("dj"));
    let save = f.finish("local", None);
    assert!(save.preferences.get("autoMixMode").is_none());
    assert!(save.preferences.get("ncmListeningSyncEnabled").is_none());
}
