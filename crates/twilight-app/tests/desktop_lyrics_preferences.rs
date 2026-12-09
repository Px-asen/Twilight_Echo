#![cfg(feature = "full")]
use serde_json::json;
use twilight_app::desktop_lyrics_preferences::{commit, parsed, patch, value};
use twilight_core::{AppCore, AppCorePaths};

#[test]
fn companion_clock_keeps_seek_epoch_rate_and_freezes_on_stall() {
    let temp = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(temp.path()), None, false).unwrap();
    let mut snapshot = core.playback().snapshot().clock;
    snapshot.epoch = 7;
    snapshot.revision = 41;
    snapshot.rate = 1.75;
    snapshot.position = 8.;
    snapshot.state = twilight_core::PlaybackTransportState::Playing;
    let clock = twilight_app::desktop_lyrics_preferences::clock(&snapshot, 1000);
    assert_eq!(
        (clock.epoch, clock.sequence, clock.rate, clock.position_ms),
        (7, 41, 1.75, 8000.)
    );
    snapshot.needs_resync = true;
    assert_eq!(
        twilight_app::desktop_lyrics_preferences::clock(&snapshot, 1100).state,
        twilight_windows::desktop_lyrics::DesktopLyricsTransportState::Paused
    );
}

#[test]
fn toolbar_and_settings_merge_restart_and_failed_write_returns_saved_state() {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(temp.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    patch(
        &core,
        json!({"enabled":true,"fontSize":44,"future":{"retained":true}}),
    )
    .unwrap();
    let base = parsed(&core.settings().snapshot()).unwrap();
    patch(&core, json!({"translationVisible":true,"locked":true})).unwrap();
    let mut toolbar = base.clone();
    toolbar.font_size = 46.;
    let saved = commit(&core, &base, &toolbar);
    assert!(saved.error.is_none());
    assert_eq!(saved.current.font_size, 46.);
    assert!(saved.current.locked && saved.current.translation_visible);
    let conflict = commit(&core, &base, &{
        let mut c = base.clone();
        c.font_size = 40.;
        c
    });
    assert!(conflict.error.is_some());
    assert_eq!(conflict.current, saved.current);
    let blocker = paths.settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    let failed = commit(&core, &saved.current, &{
        let mut c = saved.current.clone();
        c.enabled = false;
        c
    });
    assert!(failed.error.is_some());
    assert!(failed.current.enabled);
    std::fs::remove_dir(blocker).unwrap();
    drop(core);
    let reopened = AppCore::bootstrap(paths, None, false).unwrap();
    assert_eq!(
        parsed(&reopened.settings().snapshot()).unwrap(),
        saved.current
    );
    assert_eq!(
        value(&reopened.settings().snapshot()).unwrap()["future"],
        json!({"retained":true})
    );
    patch(
        &reopened,
        json!({"writingMode":"vertical","windowWidth":176,"windowHeight":610}),
    )
    .unwrap();
    patch(&reopened, json!({"placement":"taskbar","taskbarWidth":400})).unwrap();
    patch(&reopened, json!({"placement":"desktop"})).unwrap();
    let restored = parsed(&reopened.settings().snapshot()).unwrap();
    assert_eq!((restored.window_width, restored.window_height), (176, 610));
}
