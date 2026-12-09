#![cfg(feature = "full")]
use serde_json::json;
use twilight_app::playback_settings::apply;
use twilight_core::twilight_db::queue::QueueInsertItem;
use twilight_core::{
    AppCore, AppCorePaths, PlaybackOrderMode, PlaybackResumeMode, PlaybackTransportState,
};
use twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand as C;

#[test]
fn volume_settles_after_source_debounce_and_failed_flush_preserves_a_retryable_value() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    apply(&core, &C::Volume(0.23456)).unwrap();
    core.playback().tick(0).unwrap();
    assert_eq!(core.settings().snapshot().software_volume, 0.7);
    std::thread::sleep(std::time::Duration::from_millis(370));
    core.playback().tick(0).unwrap();
    assert_eq!(core.settings().snapshot().software_volume, 0.235);
    select(&core, "previousButtonAction", "previous");
    assert_eq!(core.playback().snapshot().volume, 0.23456);
    let blocker = paths.settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    apply(&core, &C::Volume(0.1254)).unwrap();
    assert!(core.prepare_shutdown().is_err());
    assert_eq!(core.settings().snapshot().software_volume, 0.235);
    std::fs::remove_dir(blocker).unwrap();
    core.prepare_shutdown().unwrap();
    assert_eq!(core.settings().snapshot().software_volume, 0.125);
}

fn select(core: &AppCore, key: &str, value: &str) {
    apply(core, &C::Select(key.into(), value.into())).unwrap();
}
fn queue(core: &AppCore) {
    let tracks = (0..3)
        .map(|i| QueueInsertItem {
            track_id: format!("track-{i}"),
            snapshot_json: Some(
                json!({"title":format!("Track {i}"),"source":"test","duration":120}).to_string(),
            ),
        })
        .collect::<Vec<_>>();
    core.playback()
        .load_tracks(&tracks, 1, PlaybackOrderMode::ListLoop, "test", false)
        .unwrap();
}
#[test]
fn previous_choice_changes_transport_at_the_three_second_boundary_and_preserves_volume() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    queue(&core);
    core.playback().set_volume(0.23).unwrap();
    select(&core, "previousButtonAction", "restart");
    core.playback().seek(3.01).unwrap();
    let restarted = core.playback().previous(false).unwrap();
    assert_eq!(
        restarted.window.unwrap().current.unwrap().track_id,
        "track-1"
    );
    assert_eq!(restarted.clock.position, 0.);
    core.playback().seek(3.).unwrap();
    assert_eq!(
        core.playback()
            .previous(false)
            .unwrap()
            .window
            .unwrap()
            .current
            .unwrap()
            .track_id,
        "track-0"
    );
    queue(&core);
    core.playback().seek(8.).unwrap();
    select(&core, "previousButtonAction", "previous");
    assert_eq!(
        core.playback()
            .previous(false)
            .unwrap()
            .window
            .unwrap()
            .current
            .unwrap()
            .track_id,
        "track-0"
    );
    select(&core, "ncmPlaybackQuality", "hires");
    assert_eq!(core.playback().snapshot().volume, 0.23);
    // An explicit persisted volume edit still applies, even after a live edit.
    core.update_settings(|s| s.software_volume = 0.4).unwrap();
    assert_eq!(core.playback().snapshot().volume, 0.4);
}
#[test]
fn resume_modes_restore_queue_and_position_paused_and_save_current_gain() {
    for (choice, mode, position) in [
        ("off", PlaybackResumeMode::Off, None),
        ("track", PlaybackResumeMode::Track, Some(0.)),
        (
            "trackAndPosition",
            PlaybackResumeMode::TrackAndPosition,
            Some(17.5),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppCorePaths::isolated(dir.path());
        let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
        queue(&core);
        core.playback().seek(17.5).unwrap();
        core.playback().set_volume(0.34).unwrap();
        select(&core, "playbackResumeMode", choice);
        select(&core, "ncmPlaybackQuality", "lossless");
        core.prepare_shutdown().unwrap();
        drop(core);
        let restored = AppCore::bootstrap(paths, None, false).unwrap();
        assert_eq!(restored.settings().snapshot().playback_resume_mode, mode);
        let state = restored.playback().snapshot();
        assert_eq!(state.volume, 0.34);
        if let Some(position) = position {
            assert_eq!(state.clock.position, position);
            assert_eq!(state.clock.state, PlaybackTransportState::Paused);
            assert_eq!(state.window.unwrap().current.unwrap().track_id, "track-1");
        } else {
            assert!(state.window.is_none());
        }
    }
}
#[test]
fn rejected_choices_and_unavailable_engine_do_not_persist_and_failed_save_can_be_retried() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    queue(&core);
    let before = core.settings().snapshot();
    for command in [
        C::Select("ncmPlaybackQuality".into(), "bad-tier".into()),
        C::Exclusive(true),
        C::AutoRelease(true),
        C::Select("device".into(), "missing-device".into()),
        C::ClipGuard(false),
    ] {
        assert!(apply(&core, &command).is_err());
        assert_eq!(core.settings().snapshot(), before);
    }
    let blocker = paths.settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    assert!(
        apply(
            &core,
            &C::Select("previousButtonAction".into(), "previous".into())
        )
        .is_err()
    );
    core.playback().seek(7.).unwrap();
    assert_eq!(
        core.playback()
            .previous(false)
            .unwrap()
            .window
            .unwrap()
            .current
            .unwrap()
            .track_id,
        "track-1"
    );
    std::fs::remove_dir(blocker).unwrap();
    select(&core, "previousButtonAction", "previous");
    for quality in ["auto", "standard", "exhigh", "lossless", "hires"] {
        select(&core, "ncmPlaybackQuality", quality);
        assert_eq!(
            serde_json::to_value(core.settings().snapshot()).unwrap()["ncmPlaybackQuality"],
            quality
        );
    }
}

#[test]
fn automix_stem_install_command_is_non_blocking_and_reports_invalid_archive() {
    use std::time::{Duration, Instant};
    use twilight_app::playback_settings::read;
    use twilight_core::playback::AutoMixUiSnapshot;

    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();

    // Missing path or malformed payload is rejected synchronously.
    assert!(apply(&core, &C::Select("autoMixStemInstallStart".into(), "not-json".into())).is_err());
    assert!(
        apply(
            &core,
            &C::Select(
                "autoMixStemInstallStart".into(),
                json!({ "path": "", "enableAfter": true }).to_string()
            )
        )
        .is_err()
    );

    // Non-blocking background install against invalid archive returns immediately and transitions to failed.
    let bad_zip = dir.path().join("bad-pack.zip");
    std::fs::write(&bad_zip, b"not a valid zip archive").unwrap();
    let t0 = Instant::now();
    select(
        &core,
        "autoMixStemInstallStart",
        &json!({ "path": bad_zip, "enableAfter": true }).to_string(),
    );
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "autoMixStemInstallStart must be non-blocking"
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let model = read(&core).unwrap();
        let snap: AutoMixUiSnapshot =
            serde_json::from_str(&model.recovery.copy["automix.snapshot"]).unwrap();
        if snap.install_status.phase == "failed" {
            assert_eq!(snap.install_status.reason.as_deref(), Some("invalid_archive"));
            break;
        }
        assert!(Instant::now() < deadline, "timed out waiting for failed install status");
        std::thread::sleep(Duration::from_millis(25));
    }

    select(&core, "autoMixStemInstallCancel", "");
    select(&core, "autoMixStemInstallDismiss", "");
    let model = read(&core).unwrap();
    let snap: AutoMixUiSnapshot =
        serde_json::from_str(&model.recovery.copy["automix.snapshot"]).unwrap();
    assert_eq!(snap.install_status.phase, "idle");
}
