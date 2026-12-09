use tempfile::tempdir;
use twilight_core::{AppCore, AppCorePaths};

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
