use tempfile::tempdir;
use twilight_core::{AppCore, AppCorePaths};

#[test]
fn deferred_slider_survives_settings_edits_and_is_clamped_only_downwards() {
    let dir = tempdir().unwrap();
    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let p = app.playback();
    p.set_volume(0.12).unwrap();
    app.update_settings(|s| s.smtc_enabled = !s.smtc_enabled)
        .unwrap();
    assert_eq!(p.snapshot().volume, 0.12);
    app.update_settings(|s| s.audio_device_profiles.volume_ceiling = 0.4)
        .unwrap();
    assert_eq!(p.snapshot().volume, 0.12);
    app.prepare_shutdown().unwrap();
    assert_eq!(app.settings().snapshot().software_volume, 0.12);
    p.set_volume(0.36).unwrap();
    app.update_settings(|s| s.audio_device_profiles.volume_ceiling = 0.2)
        .unwrap();
    assert_eq!(p.snapshot().volume, 0.2);
    app.prepare_shutdown().unwrap();
    assert_eq!(app.settings().snapshot().software_volume, 0.2);
}

#[test]
fn failed_volume_save_keeps_the_live_gain_for_shutdown_retry() {
    let dir = tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let app = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    app.playback().set_volume(0.31).unwrap();
    if paths.settings_path.is_file() {
        std::fs::rename(&paths.settings_path, dir.path().join("original.json")).unwrap();
    }
    std::fs::create_dir(&paths.settings_path).unwrap();
    assert!(app.prepare_shutdown().is_err());
    assert_eq!(app.playback().snapshot().volume, 0.31);
    std::fs::remove_dir(&paths.settings_path).unwrap();
    app.shutdown().unwrap();
    drop(app);
    let reopened = AppCore::bootstrap(paths, None, false).unwrap();
    assert_eq!(reopened.playback().snapshot().volume, 0.31);
}

#[test]
fn mute_and_slider_share_the_confirmed_gain_including_low_levels_and_the_device_ceiling() {
    let dir = tempdir().unwrap();
    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let p = app.playback();
    assert_eq!(p.set_volume(0.02).unwrap(), 0.02);
    assert_eq!(p.toggle_user_mute().unwrap(), 0.);
    assert_eq!(p.toggle_user_mute().unwrap(), 0.02);
    assert_eq!(p.toggle_user_mute().unwrap(), 0.);
    assert_eq!(p.set_volume(0.31).unwrap(), 0.31);
    assert_eq!(p.toggle_user_mute().unwrap(), 0.);
    assert_eq!(p.toggle_user_mute().unwrap(), 0.31);
    p.set_volume(0.).unwrap();
    assert_eq!(p.toggle_user_mute().unwrap(), 0.31);
    app.update_settings(|s| s.audio_device_profiles.volume_ceiling = 0.19)
        .unwrap();
    assert_eq!(p.set_volume(1.).unwrap(), 0.19);
    assert_eq!(p.toggle_user_mute().unwrap(), 0.);
    assert_eq!(p.toggle_user_mute().unwrap(), 0.19);
    app.prepare_shutdown().unwrap();
    drop(app);
    let reopened = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    assert_eq!(reopened.playback().snapshot().volume, 0.19);
}

#[test]
fn volume_keeps_a_scheduled_sleep_timer_but_interrupts_one_that_has_fired() {
    let dir = tempdir().unwrap();
    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let p = app.playback();
    let armed = p
        .edit_desktop_sleep_timer(
            None,
            Some((twilight_core::SleepTimerMode::Minutes, 1)),
            &app.settings().snapshot(),
        )
        .unwrap()
        .sleep_timer
        .unwrap();
    p.set_volume(0.4).unwrap();
    assert_eq!(p.snapshot().sleep_timer, Some(armed.clone()));
    assert!(
        p.tick(armed.ends_at_ms.unwrap())
            .unwrap()
            .sleep_timer
            .unwrap()
            .triggered
    );
    p.set_volume(0.2).unwrap();
    let state = p.snapshot();
    assert!(state.sleep_timer.is_none());
    assert_eq!(state.sleep_fade_gain, 1.);
    assert_eq!(state.volume, 0.2);
}
