use super::*;
use super::audio_recovery::AudioRecoveryKind;
use crate::settings::SettingsStore;
use twilight_db::library::{TrackInput, upsert_tracks};

fn write_test_wav(path: &Path) {
    let rate = 48_000u32;
    let bytes = rate * 4 * 4;
    let mut wav = b"RIFF".to_vec();
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 4).to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.resize(bytes as usize + 44, 0);
    std::fs::write(path, wav).unwrap();
}

#[test]
fn automix_observer_snapshot_surfaces_overlay_and_waiting_without_masking() {
    let dir = tempfile::tempdir().unwrap();
    let session_path = dir.path().join("playback-session.json");
    let mut settings = AppSettings::default();
    settings.auto_mix_mode = AutoMixMode::SmartTransition;

    let observer = playback_automix::Observer::new(&session_path, &settings);

    // 1. Native "degraded" with empty reason & no overlay (no next track yet) -> waiting token.
    let mut info = PlaybackInfo {
        auto_mix_mode: "natural".into(),
        auto_mix_state: "degraded".into(),
        auto_mix_reason: String::new(),
        ..Default::default()
    };
    observer.sync_native_info(&info);
    let snap = observer.snapshot(&settings, None);
    assert_eq!(snap.phase, "degraded");
    assert_eq!(snap.reason, "new_preparation");

    // 2. Stages 1-4 ("preparing") must NOT be masked even when native still reports "off" or "degraded".
    *observer.overlay_state.write() = Some(("preparing".into(), "retrying".into()));
    info.auto_mix_state = "off".into();
    observer.sync_native_info(&info);
    let snap_off = observer.snapshot(&settings, Some(&info));
    assert_eq!(snap_off.phase, "preparing");
    assert_eq!(snap_off.reason, "retrying");

    info.auto_mix_state = "degraded".into();
    let snap_deg = observer.snapshot(&settings, Some(&info));
    assert_eq!(snap_deg.phase, "preparing");
    assert_eq!(snap_deg.reason, "retrying");

    // 3. Pre-prepare failure in overlay must not be masked by native "off".
    *observer.overlay_state.write() =
        Some(("degraded".into(), "low_beat_confidence".into()));
    info.auto_mix_state = "off".into();
    let snap_err = observer.snapshot(&settings, Some(&info));
    assert_eq!(snap_err.phase, "degraded");
    assert_eq!(snap_err.reason, "low_beat_confidence");

    // 4. Mode Off always projects "off" cleanly.
    settings.auto_mix_mode = AutoMixMode::Off;
    let snap_disabled = observer.snapshot(&settings, Some(&info));
    assert_eq!(snap_disabled.phase, "off");
    assert!(snap_disabled.reason.is_empty());
}

#[test]
fn automix_observer_apply_settings_and_invalidation_clear_cache_and_active_plan() {
    let dir = tempfile::tempdir().unwrap();
    let session_path = dir.path().join("playback-session.json");
    let cache_dir = dir.path().join("automix-stems-v2");
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::write(cache_dir.join("entry.npy"), vec![7u8; 64]).unwrap();

    let mut settings = AppSettings::default();
    settings.auto_mix_mode = AutoMixMode::SmartTransition;
    settings.auto_mix_stem_cache_mib = 512;
    let observer = playback_automix::Observer::new(&session_path, &settings);

    assert!(observer.snapshot(&settings, None).stem_cache_bytes >= 64);

    // Changing mode invalidates active overlay/signature.
    *observer.active_signature.lock() = Some("sig-1".into());
    settings.auto_mix_mode = AutoMixMode::AiDJ;
    observer.apply_settings(&settings, None);
    assert!(observer.active_signature.lock().is_none());
    let snap = observer.snapshot(&settings, None);
    assert_eq!(snap.phase, "degraded");
    assert_eq!(snap.reason, "mode_changed");

    // Setting cache MiB to 0 clears cached stem files.
    settings.auto_mix_stem_cache_mib = 0;
    observer.apply_settings(&settings, None);
    assert_eq!(observer.snapshot(&settings, None).stem_cache_bytes, 0);
}

#[test]
fn poll_native_throttles_sync_hotplug_on_cadence_and_diagnostic_drift() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "auto".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(engine);
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();
    assert!(coord.native_window.lock().is_none());

    // First poll runs immediately even while stopped (`native_window` is None).
    coord.poll_native(1_000).unwrap();
    assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(1_000));

    // Within 1000ms for "auto" device with unchanged diagnostics -> throttled.
    coord.poll_native(1_500).unwrap();
    assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(1_000));

    // At +1000ms -> polls again.
    coord.poll_native(2_000).unwrap();
    assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(2_000));

    // Diagnostic signature change forces immediate poll even before 1000ms elapsed.
    let mut info = coord
        .native()
        .unwrap()
        .engine
        .playback_info()
        .unwrap();
    info.diagnostics.driver_xrun_count += 1;
    coord.poll_hotplug_if_due(coord.native().unwrap(), &info, 2_100);
    assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(2_100));

    // Explicit device uses 5000ms cadence.
    let mut explicit_cfg = coord.native().unwrap().router.committed_config();
    explicit_cfg.device_id = "48000/2".into();
    explicit_cfg.follow_default_device = false;
    coord
        .native()
        .unwrap()
        .router
        .apply_output_config(explicit_cfg)
        .unwrap();
    coord.poll_hotplug_if_due(coord.native().unwrap(), &info, 4_500);
    assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(2_100));
    coord.poll_hotplug_if_due(coord.native().unwrap(), &info, 7_100);
    assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(7_100));
}

#[test]
fn poll_native_retries_declined_rebind_after_promotion() {
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tone.wav");
    write_test_wav(&wav);
    let engine = Arc::new(Engine::new().unwrap());
    let coord = PlaybackCoordinator::new(
        TwilightDb::open_in_memory().unwrap(),
        Some(NativeAudioStack::from_engine(engine.clone())),
        PlaybackWorkspacePersistence::new(
            dir.path().join("session.json"),
            dir.path().join("workspace.json"),
        ),
        &AppSettings {
            audio_output: tae::OutputBackend::from_wire("bridge-pcm"),
            audio_device: "48000/2".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let entries: Vec<_> = (0..3)
        .map(|i| QueueInsertItem {
            track_id: format!("tone-{i}"),
            snapshot_json: Some(serde_json::json!({"source": wav, "duration": 4}).to_string()),
        })
        .collect();
    let wait_for_promotion = || {
        let deadline = Instant::now() + Duration::from_secs(7);
        while engine.playback_info().unwrap().queue_index != 1 {
            assert!(Instant::now() < deadline, "next occurrence did not start");
            coord.consume_headless_pcm(4096).unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    for mode in [PlaybackOrderMode::ListLoop, PlaybackOrderMode::Shuffle] {
        coord.load_tracks(&entries, 0, mode, "test", true).unwrap();
        wait_for_promotion();
        // A stale expected segment forces the real TAE compare-and-swap to decline,
        // without racing the audio thread or changing the occurrence or source.
        let revision = engine.queue_state().unwrap().revision;
        let expected = {
            let mut guard = coord.native_window.lock();
            let item = &mut guard.as_mut().unwrap().items[1];
            let expected = item.clone();
            item.cue_start_seconds = Some(0.25);
            item.cue_end_seconds = Some(3.75);
            expected
        };
        coord.poll_native(now_epoch_ms()).unwrap();
        assert_eq!(engine.queue_state().unwrap().revision, revision);
        let second = coord.snapshot().window.unwrap().current.unwrap().entry_id;
        assert_eq!(second, expected.id);
        coord.set_play_mode(PlaybackOrderMode::Repeat).unwrap();
        let latest = coord.set_play_mode(mode).unwrap().window.unwrap();
        let third = latest.next.unwrap().entry_id;
        coord.native_window.lock().as_mut().unwrap().items[1] = expected;
        coord.poll_native(now_epoch_ms()).unwrap();
        assert!(engine.queue_state().unwrap().revision > revision);
        let rebound = coord.snapshot().window.unwrap();
        assert_eq!(rebound.current.unwrap().entry_id, second);
        assert_eq!(rebound.next.unwrap().entry_id, third);
        wait_for_promotion();
        coord.poll_native(now_epoch_ms()).unwrap();
        assert_eq!(coord.snapshot().window.unwrap().current.unwrap().entry_id, third);
        coord.stop().unwrap();
    }
}

#[test]
fn poll_native_handles_engine_generation_drift_and_host_crash_into_paused() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tone.wav");
    write_test_wav(&wav);

    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "trk-wav".into(),
            title: "Tone".into(),
            artist: "Test".into(),
            album: "Test".into(),
            codec: "wav".into(),
            duration: 4.0,
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let settings_store = Arc::new(
        SettingsStore::load_or_default(
            dir.path().join("settings.json"),
            dir.path().join("cache"),
        )
        .unwrap(),
    );
    settings_store
        .update(|s| {
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
            s.auto_mix_mode = AutoMixMode::SmartTransition;
        })
        .unwrap();
    let settings = settings_store.snapshot();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items = vec![QueueInsertItem {
        track_id: "trk-wav".into(),
        snapshot_json: None,
    }];
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    coord.seek(1.5).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    assert!(coord.native_window.lock().is_some());

    // Intentional recover_audio refreshes last_engine_generation cleanly without false drift.
    coord
        .recover_audio(&settings_store, AudioRecoveryKind::Engine, || Ok(()))
        .unwrap();
    let gen_after_recovery = engine.generation();
    assert_eq!(
        coord.last_engine_generation.load(Ordering::Acquire),
        gen_after_recovery
    );
    coord.poll_native(now_epoch_ms()).unwrap();

    // Resume playback so clock is Playing and native_window is Some.
    coord.play().unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    assert!(coord.native_window.lock().is_some());

    // Unexpected engine restart outside recover_audio bumps generation -> poll_native pauses & clears native_window.
    engine.restart().unwrap();
    assert!(engine.generation() > gen_after_recovery);
    coord.poll_native(now_epoch_ms()).unwrap();

    let after_drift = coord.snapshot();
    assert_eq!(after_drift.clock.state, PlaybackTransportState::Paused);
    assert!((after_drift.clock.position - 1.5).abs() < 0.5);
    assert!(coord.native_window.lock().is_none());
    assert_eq!(
        coord.last_engine_generation.load(Ordering::Acquire),
        engine.generation()
    );
    let am_snap = coord.automix_snapshot(&settings, None);
    assert_eq!(am_snap.phase, "degraded");
    assert_eq!(am_snap.reason, "service_changed");
}

fn write_rhythmic_wav(path: &Path, duration_secs: u32, rate: u32) {
    let channels: u16 = 2;
    let total_frames = duration_secs * rate;
    let data_bytes = total_frames * u32::from(channels) * 2;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16_u32.to_le_bytes());
    buf.extend_from_slice(&1_u16.to_le_bytes());
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&rate.to_le_bytes());
    buf.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    buf.extend_from_slice(&(channels * 2).to_le_bytes());
    buf.extend_from_slice(&16_u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    let two_pi = std::f64::consts::TAU;
    for i in 0..total_frames {
        let t = f64::from(i) / f64::from(rate);
        let beat_pos_sec = t % 0.5;
        let transient = if beat_pos_sec < 0.035 {
            let k = (-beat_pos_sec * 120.0).exp();
            0.82 * k * (two_pi * 110.0 * t).sin() + 0.30 * k * (two_pi * 1760.0 * t).sin()
        } else {
            0.04 * (two_pi * 220.0 * t).sin()
        };
        let sl = (transient.clamp(-0.95, 0.95) * 32_767.0) as i16;
        let sr = ((transient * 0.98).clamp(-0.95, 0.95) * 32_767.0) as i16;
        buf.extend_from_slice(&sl.to_le_bytes());
        buf.extend_from_slice(&sr.to_le_bytes());
    }
    std::fs::write(path, buf).unwrap();
}

#[test]
fn automix_observer_propagates_upcoming_track_decoded_duration_and_avoids_stale_source_range() {
    let dir = tempfile::tempdir().unwrap();
    let wav1 = dir.path().join("track1.wav");
    let wav2 = dir.path().join("track2.wav");
    write_rhythmic_wav(&wav1, 22, 48_000);
    write_rhythmic_wav(&wav2, 22, 48_000);

    let db = TwilightDb::open_in_memory().unwrap();
    // Deliberately store rounded/stale DB metadata duration (22.5s vs actual decoded 22.0s)
    // which exceeds AudioPipeline::prepareAutoMix's < 1e-7s range check unless upcoming_track is used.
    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.5,
                source: "local".into(),
                file_path: wav1.to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-2".into(),
                title: "Track Two".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.5,
                source: "local".into(),
                file_path: wav2.to_string_lossy().into_owned(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();
    settings.auto_mix_mode = AutoMixMode::SmartTransition;
    settings.auto_mix_stem_mode = "off".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items = vec![
        QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: None,
        },
    ];
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut saw_ready = false;
    let mut last_snap = None;
    let mut last_preload = false;
    while std::time::Instant::now() < deadline {
        let _ = engine.pull_bridge_audio(512);
        coord.tick(now_epoch_ms()).unwrap();
        let info = engine.playback_info().unwrap();
        let snap = coord.automix_snapshot(&settings, Some(&info));
        assert_ne!(
            snap.reason, "stale_source_range",
            "Observer must propagate info.upcoming_track.duration_seconds instead of DB duration"
        );
        last_preload = info.preload_ready;
        last_snap = Some(snap.clone());
        if matches!(snap.phase.as_str(), "ready" | "mixing" | "completed") {
            saw_ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(
        saw_ready,
        "AutoMix preparation did not reach ready state: preload_ready={last_preload}, last_snap={last_snap:?}"
    );
    let _ = coord.stop();
}

#[test]
fn rapid_queue_removal_leaving_preload_not_ready_clears_preparing_overlay() {
    let dir = tempfile::tempdir().unwrap();
    let wav_a = dir.path().join("a.wav");
    let wav_b = dir.path().join("b.wav");
    let wav_c = dir.path().join("c.wav");
    let missing_d = dir.path().join("missing_d.wav");
    write_rhythmic_wav(&wav_a, 22, 48_000);
    write_rhythmic_wav(&wav_b, 22, 48_000);
    write_rhythmic_wav(&wav_c, 22, 44_100);

    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "trk-a".into(),
                title: "A".into(),
                artist: "T".into(),
                album: "T".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav_a.to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-b".into(),
                title: "B".into(),
                artist: "T".into(),
                album: "T".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav_b.to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-c".into(),
                title: "C".into(),
                artist: "T".into(),
                album: "T".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav_c.to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-d".into(),
                title: "D".into(),
                artist: "T".into(),
                album: "T".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: missing_d.to_string_lossy().into_owned(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();
    settings.auto_mix_mode = AutoMixMode::SmartTransition;
    settings.auto_mix_stem_mode = "off".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items = ["trk-a", "trk-b", "trk-c", "trk-d"]
        .into_iter()
        .map(|id| QueueInsertItem {
            track_id: id.into(),
            snapshot_json: None,
        })
        .collect::<Vec<_>>();
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        let _ = engine.pull_bridge_audio(512);
        coord.tick(now_epoch_ms()).unwrap();
        let info = engine.playback_info().unwrap();
        if info.preload_ready {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(engine.playback_info().unwrap().preload_ready);

    // Two rapid queue edits leaving a non-preloadable missing track as next (`preload_ready == false`).
    coord.remove_queue_index(1, None).unwrap();
    coord.remove_queue_index(1, None).unwrap();
    coord.tick(now_epoch_ms()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    coord.tick(now_epoch_ms()).unwrap();

    let info = engine.playback_info().unwrap();
    let snap = coord.automix_snapshot(&settings, Some(&info));
    assert_ne!(
        snap.phase, "preparing",
        "preparing overlay must be cleared when queue edits leave preload_ready=false: {snap:?}"
    );
    assert_eq!(snap.phase, "degraded");
    let _ = coord.stop();
}

#[test]
fn handle_native_host_crash_preserves_live_clock_position_without_intermediate_tick() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tone.wav");
    write_test_wav(&wav);

    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "trk-wav".into(),
            title: "Tone".into(),
            artist: "Test".into(),
            album: "Test".into(),
            codec: "wav".into(),
            duration: 4.0,
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items = vec![QueueInsertItem {
        track_id: "trk-wav".into(),
        snapshot_json: None,
    }];
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let t0 = now_epoch_ms();
    {
        let mut clk = coord.clock.lock();
        clk.begin(
            PlaybackClockTransition {
                track_id: "trk-wav".into(),
                position: 1.5,
                duration: Some(4.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            t0,
        );
    }

    // Advance 850ms (< 1500ms prediction gap) without calling tick()/estimate(), then crash-restart host.
    let t_crash = t0 + 850;
    engine.restart().unwrap();
    coord.poll_native(t_crash).unwrap();

    let snap = coord.snapshot();
    assert_eq!(snap.clock.state, PlaybackTransportState::Paused);
    assert!(
        (snap.clock.position - 2.35).abs() < 0.05,
        "expected crash pause position ~2.35s, got {}",
        snap.clock.position
    );
}

#[test]
fn drain_host_crash_events_fences_stale_generations_and_preserves_current() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let settings = AppSettings::default();
    let coord = PlaybackCoordinator::new(db, None, persistence, &settings).unwrap();

    let (tx, rx) = crossbeam_channel::unbounded();
    coord.engine_events.lock().set_rx(rx);

    // Stale crashes (< 3) + non-crash restart + active crash (== 3)
    tx.send(tae::EngineEvent {
        name: "host-crashed".into(),
        payload_json: r#"{"reason":"old","crashCount":1,"generation":1}"#.into(),
        kind: tae::EngineEventKind::Error,
    })
    .unwrap();
    tx.send(tae::EngineEvent {
        name: "host-fatal".into(),
        payload_json: r#"{"reason":"old_fatal","crashCount":2,"generation":2}"#.into(),
        kind: tae::EngineEventKind::Error,
    })
    .unwrap();
    tx.send(tae::EngineEvent {
        name: "host-restarted".into(),
        payload_json: r#"{"generation":3,"pid":1234}"#.into(),
        kind: tae::EngineEventKind::Other,
    })
    .unwrap();
    tx.send(tae::EngineEvent {
        name: "host-crashed".into(),
        payload_json: r#"{"reason":"current","crashCount":3,"generation":3}"#.into(),
        kind: tae::EngineEventKind::Error,
    })
    .unwrap();

    // Syncing at generation 3 drains < 3 crashes and non-crash events, keeping generation 3 crash.
    coord.engine_events.lock().drain_stale_crash_events(3);
    coord.last_engine_generation.store(4, Ordering::Release);
    // At expected generation 4, the preserved generation-3 event is fenced out.
    assert!(!coord.drain_host_crash_events(4));

    // Re-enqueue generation 2 + 3 crashes and verify drain_host_crash_events(3) triggers on gen 3.
    tx.send(tae::EngineEvent {
        name: "host-crashed".into(),
        payload_json: r#"{"generation":2}"#.into(),
        kind: tae::EngineEventKind::Error,
    })
    .unwrap();
    assert!(!coord.drain_host_crash_events(3));

    tx.send(tae::EngineEvent {
        name: "host-crashed".into(),
        payload_json: r#"{"generation":3}"#.into(),
        kind: tae::EngineEventKind::Error,
    })
    .unwrap();
    assert!(coord.drain_host_crash_events(3));

    // Legacy/untagged crash events without a generation field are conservatively treated as active.
    tx.send(tae::EngineEvent {
        name: "host-crashed".into(),
        payload_json: r#"{"reason":"no_gen"}"#.into(),
        kind: tae::EngineEventKind::Error,
    })
    .unwrap();
    assert!(coord.drain_host_crash_events(99));
}

#[cfg(windows)]
fn terminate_pid_for_test(pid: u32) {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }
    unsafe {
        let h = OpenProcess(0x0001 | 0x0010_0000, 0, pid);
        assert!(!h.is_null(), "OpenProcess failed for pid {pid}");
        assert_ne!(TerminateProcess(h, 0xC000_0005), 0);
        let _ = WaitForSingleObject(h, 0xFFFF_FFFF);
        CloseHandle(h);
    }
}

#[cfg(windows)]
fn wait_host_respawn(engine: &Engine, prev_gen: u64) -> u64 {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    loop {
        let gen_now = engine.generation();
        if gen_now > prev_gen && engine.host_pid().is_some() {
            return gen_now;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for host respawn beyond generation {prev_gen}"
        );
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

#[cfg(windows)]
#[test]
fn post_respawn_play_after_backoff_tick_stays_playing_across_next_tick() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("track.wav");
    write_rhythmic_wav(&wav, 22, 48_000);

    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "trk-1".into(),
            title: "Track One".into(),
            artist: "Test".into(),
            album: "Test".into(),
            codec: "wav".into(),
            duration: 22.0,
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items = vec![QueueInsertItem {
        track_id: "trk-1".into(),
        snapshot_json: None,
    }];
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    coord.seek(1.5).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    let pid1 = engine.host_pid().unwrap();
    let gen1 = engine.generation();
    terminate_pid_for_test(pid1);

    // Wait briefly for the supervisor to drop the dead client while still in the 250ms backoff.
    let backoff_deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
    while engine.host_pid().is_some() && std::time::Instant::now() < backoff_deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    coord.tick(now_epoch_ms()).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Paused);
    assert!(coord.native_window.lock().is_none());

    // Wait for respawn without calling tick(), then immediately resume via play().
    let gen2 = wait_host_respawn(&engine, gen1);
    coord.play().unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    // Next tick() must NOT spuriously pause playback due to gen1 -> gen2 drift.
    let _ = engine.pull_bridge_audio(512);
    coord.tick(now_epoch_ms()).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    assert_eq!(
        coord.last_engine_generation.load(Ordering::Acquire),
        gen2
    );
    assert!(coord.native_window.lock().is_some());
    let _ = coord.stop();
}

#[cfg(windows)]
#[test]
fn post_respawn_load_tracks_and_play_without_intermediate_tick_stay_playing() {
    let dir = tempfile::tempdir().unwrap();
    let wav1 = dir.path().join("track1.wav");
    let wav2 = dir.path().join("track2.wav");
    write_rhythmic_wav(&wav1, 22, 48_000);
    write_rhythmic_wav(&wav2, 22, 48_000);

    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav1.to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-2".into(),
                title: "Track Two".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav2.to_string_lossy().into_owned(),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items1 = vec![QueueInsertItem {
        track_id: "trk-1".into(),
        snapshot_json: None,
    }];
    coord
        .load_tracks(&items1, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    // Probe 3c: crash with NO intermediate tick(), wait for respawn, then load_tracks(..., auto_play=true).
    let pid1 = engine.host_pid().unwrap();
    let gen1 = engine.generation();
    terminate_pid_for_test(pid1);
    let gen2 = wait_host_respawn(&engine, gen1);

    let items2 = vec![QueueInsertItem {
        track_id: "trk-2".into(),
        snapshot_json: None,
    }];
    coord
        .load_tracks(&items2, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    let _ = engine.pull_bridge_audio(512);
    coord.tick(now_epoch_ms()).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    assert_eq!(
        coord.last_engine_generation.load(Ordering::Acquire),
        gen2
    );

    // Also cover play() directly after crash + respawn with NO intermediate tick (native_window still Some).
    let pid2 = engine.host_pid().unwrap();
    terminate_pid_for_test(pid2);
    let gen3 = wait_host_respawn(&engine, gen2);
    coord.play().unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    let _ = engine.pull_bridge_audio(512);
    coord.tick(now_epoch_ms()).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    assert_eq!(
        coord.last_engine_generation.load(Ordering::Acquire),
        gen3
    );
    let _ = coord.stop();
}

#[cfg(windows)]
#[test]
fn auto_play_queue_jump_and_enqueue_reject_when_audio_recovery_failed() {
    use crate::{AppCore, AppCorePaths};

    let dir = tempfile::tempdir().unwrap();
    let wav1 = dir.path().join("track1.wav");
    let wav2 = dir.path().join("track2.wav");
    write_test_wav(&wav1);
    write_test_wav(&wav2);

    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
    })
    .unwrap();
    upsert_tracks(
        app.db(),
        &[
            TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 4.0,
                source: "local".into(),
                file_path: wav1.to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-2".into(),
                title: "Track Two".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 4.0,
                source: "local".into(),
                file_path: wav2.to_string_lossy().into_owned(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let engine = Arc::new(Engine::new().unwrap());
    app.attach_native_engine(engine).unwrap();

    let items = vec![
        QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: None,
        },
    ];
    let initial = app
        .playback()
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    assert_eq!(initial.clock.state, PlaybackTransportState::Playing);
    let q_id = initial.window.as_ref().unwrap().queue.id.clone();
    let entry2_id = read_queue_page(app.db(), &q_id, 1, 1)
        .unwrap()
        .items
        .first()
        .unwrap()
        .entry_id
        .clone();

    // Inject a failed manual audio recovery (engine respawns, but phase == Failed).
    assert!(
        app.recover_audio(AudioRecoveryKind::Engine, || {
            Err(tae::TaeError::EngineOperation("injected recovery error".into()))
        })
        .is_err()
    );
    assert_eq!(
        app.playback().audio_recovery_state().phase,
        AudioRecoveryPhase::Failed
    );

    // Both jump_to_queue_index(..., true), jump_to_queue_entry(..., true), and enqueue_items(..., true)
    // must reject via ensure_audio_recovered() without mutating queue or leaving clock Playing.
    assert!(app.playback().jump_to_queue_index(1, None, true).is_err());
    let after_jump = app.playback().snapshot();
    assert_ne!(after_jump.clock.state, PlaybackTransportState::Playing);
    assert_eq!(
        after_jump
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|c| c.track_id.as_str()),
        Some("trk-1")
    );

    assert!(app.playback().jump_to_queue_entry(&entry2_id, true).is_err());
    assert_ne!(
        app.playback().snapshot().clock.state,
        PlaybackTransportState::Playing
    );

    let extra = vec![QueueInsertItem {
        track_id: "trk-2".into(),
        snapshot_json: None,
    }];
    assert!(app.playback().enqueue_items(&extra, true).is_err());
    let after_enqueue = app.playback().snapshot();
    assert_ne!(after_enqueue.clock.state, PlaybackTransportState::Playing);
    assert_eq!(after_enqueue.window.as_ref().unwrap().queue.total, 2);

    // Non-autoplay selection remains allowed and keeps clock Paused.
    let paused_jump = app.playback().jump_to_queue_index(1, None, false).unwrap();
    assert_eq!(paused_jump.clock.state, PlaybackTransportState::Paused);
    assert_eq!(
        paused_jump
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|c| c.track_id.as_str()),
        Some("trk-2")
    );

    // Valid recovery restores auto-play queue jump.
    app.recover_audio(AudioRecoveryKind::Engine, || Ok(())).unwrap();
    let resumed = app.playback().jump_to_queue_index(0, None, true).unwrap();
    assert_eq!(resumed.clock.state, PlaybackTransportState::Playing);
    let _ = app.playback().stop();
    app.prepare_shutdown().unwrap();
}

#[cfg(windows)]
#[test]
fn transport_failures_during_crash_backoff_and_fatal_latch_never_leave_clock_playing() {
    let dir = tempfile::tempdir().unwrap();
    let wav1 = dir.path().join("track1.wav");
    let wav2 = dir.path().join("track2.wav");
    write_rhythmic_wav(&wav1, 22, 48_000);
    write_rhythmic_wav(&wav2, 22, 48_000);

    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav1.to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-2".into(),
                title: "Track Two".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav2.to_string_lossy().into_owned(),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items = vec![
        QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: None,
        },
    ];
    let initial = coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let q_id = initial.window.as_ref().unwrap().queue.id.clone();
    assert_eq!(initial.clock.state, PlaybackTransportState::Playing);

    // Phase A: Crash #1 -> wait until supervisor clears client during 500ms backoff (NO tick()).
    let pid1 = engine.host_pid().unwrap();
    let gen1 = engine.generation();
    terminate_pid_for_test(pid1);
    let backoff_deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    while engine.host_pid().is_some() && std::time::Instant::now() < backoff_deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        engine.host_pid().is_none(),
        "expected dead host client to remain cleared during backoff"
    );

    // Even starting from clock.state == Playing, failing transport calls during backoff
    // must NEVER leave snapshot().clock.state == Playing.
    assert!(coord.play().is_err());
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    assert!(coord.jump_to_queue_index(1, None, true).is_err());
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    let extra = vec![QueueInsertItem {
        track_id: "trk-1".into(),
        snapshot_json: None,
    }];
    assert!(coord.enqueue_items(&extra, true).is_err());
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    assert!(coord.next(true).is_err());
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    assert!(
        coord
            .bind_queue(&q_id, PlaybackOrderMode::Sequential, true, 0.0)
            .is_err()
    );
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    // Phase B: Wait for respawn #1, resume Playing, then trip crashes #2 and #3 to enter host-fatal latch.
    let gen2 = wait_host_respawn(&engine, gen1);
    coord.play().unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    let pid2 = engine.host_pid().unwrap();
    terminate_pid_for_test(pid2);
    let _gen3 = wait_host_respawn(&engine, gen2);
    let pid3 = engine.host_pid().unwrap();
    terminate_pid_for_test(pid3);

    let fatal_deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while engine.host_unavailable_reason().is_none()
        && std::time::Instant::now() < fatal_deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(
        engine.host_unavailable_reason().is_some(),
        "expected host-fatal latch after 3 short-lived crashes"
    );

    // Fatal latch must reject all auto-playing transport methods without leaving clock Playing.
    assert!(coord.play().is_err());
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    assert!(coord.jump_to_queue_index(0, None, true).is_err());
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    assert!(coord.enqueue_items(&extra, true).is_err());
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    assert!(coord.next(true).is_err());
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    assert!(
        coord
            .bind_queue(&q_id, PlaybackOrderMode::Sequential, true, 0.0)
            .is_err()
    );
    assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
}

#[cfg(windows)]
#[test]
fn previous_restart_during_backoff_and_post_respawn_without_tick_stays_consistent() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("track.wav");
    write_rhythmic_wav(&wav, 22, 48_000);

    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "trk-1".into(),
            title: "Track One".into(),
            artist: "Test".into(),
            album: "Test".into(),
            codec: "wav".into(),
            duration: 22.0,
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items = vec![QueueInsertItem {
        track_id: "trk-1".into(),
        snapshot_json: None,
    }];
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    coord.seek(5.5).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

    // Case A: Crash #1 -> during 500ms backoff (no tick()), previous(true) at pos > 3s
    // must return Err, demote clock to Paused, and preserve cur_pos (>= 5.4s).
    let pid1 = engine.host_pid().unwrap();
    let gen1 = engine.generation();
    terminate_pid_for_test(pid1);
    let backoff_deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    while engine.host_pid().is_some() && std::time::Instant::now() < backoff_deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        engine.host_pid().is_none(),
        "expected dead host client to remain cleared during backoff"
    );

    assert!(coord.previous(true).is_err());
    let after_backoff = coord.snapshot();
    assert_eq!(after_backoff.clock.state, PlaybackTransportState::Paused);
    assert!(
        after_backoff.clock.position >= 5.4,
        "expected backoff previous(true) failure to preserve cur_pos, got {}",
        after_backoff.clock.position
    );

    // After respawn #1 (with clock Paused at >= 5.4s, no tick()), previous(true) restarts at 0.0 Playing.
    let gen2 = wait_host_respawn(&engine, gen1);
    let restarted_from_paused = coord.previous(true).unwrap();
    assert_eq!(
        restarted_from_paused.clock.state,
        PlaybackTransportState::Playing
    );
    assert!(restarted_from_paused.clock.position < 0.5);
    let info2 = coord.native_playback_info().unwrap().unwrap();
    assert_eq!(info2.state, tae::PlaybackState::Playing);
    assert!(!info2.source.is_empty());
    assert_eq!(coord.last_engine_generation.load(Ordering::Acquire), gen2);

    // Case B: Seek > 3s while Playing, then crash #2 + wait for respawn #2 with NO intermediate tick()
    // so clock.state is still Playing while generation != last_engine_generation.
    coord.seek(6.0).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    let pid2 = engine.host_pid().unwrap();
    terminate_pid_for_test(pid2);
    let gen3 = wait_host_respawn(&engine, gen2);

    let restarted_no_tick = coord.previous(true).unwrap();
    assert_eq!(restarted_no_tick.clock.state, PlaybackTransportState::Playing);
    assert!(restarted_no_tick.clock.position < 0.5);
    assert_eq!(coord.last_engine_generation.load(Ordering::Acquire), gen3);
    let info3 = coord.native_playback_info().unwrap().unwrap();
    assert_eq!(info3.state, tae::PlaybackState::Playing);
    assert!(!info3.source.is_empty());

    let _ = engine.pull_bridge_audio(512);
    coord.tick(now_epoch_ms()).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    let _ = coord.stop();
}

#[cfg(windows)]
#[test]
fn paused_seek_across_crash_and_respawn_preserves_position_for_play() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("track.wav");
    write_rhythmic_wav(&wav, 22, 48_000);

    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "trk-1".into(),
            title: "Track One".into(),
            artist: "Test".into(),
            album: "Test".into(),
            codec: "wav".into(),
            duration: 22.0,
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();

    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

    let items = vec![QueueInsertItem {
        track_id: "trk-1".into(),
        snapshot_json: None,
    }];
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    coord.pause().unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Paused);

    // Crash while Paused and wait for respawn with NO intermediate tick() (generation drift).
    let pid1 = engine.host_pid().unwrap();
    let gen1 = engine.generation();
    terminate_pid_for_test(pid1);
    let gen2 = wait_host_respawn(&engine, gen1);

    let sought = coord.seek(6.2).unwrap();
    assert_eq!(sought.clock.state, PlaybackTransportState::Paused);
    assert!((sought.clock.position - 6.2).abs() < 0.05);

    // Subsequent play() syncs respawned host at 6.2s and stays Playing across tick().
    let resumed = coord.play().unwrap();
    assert_eq!(resumed.clock.state, PlaybackTransportState::Playing);
    assert_eq!(coord.last_engine_generation.load(Ordering::Acquire), gen2);
    let info = coord.native_playback_info().unwrap().unwrap();
    assert_eq!(info.state, tae::PlaybackState::Playing);
    assert!(
        info.position >= 6.1,
        "expected native position >= 6.1s after paused seek + play, got {}",
        info.position
    );

    let _ = engine.pull_bridge_audio(512);
    coord.tick(now_epoch_ms()).unwrap();
    assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    let _ = coord.stop();
}

#[cfg(windows)]
#[test]
fn on_track_ended_rejects_when_audio_recovery_failed() {
    use crate::{AppCore, AppCorePaths};

    let dir = tempfile::tempdir().unwrap();
    let wav1 = dir.path().join("track1.wav");
    let wav2 = dir.path().join("track2.wav");
    write_test_wav(&wav1);
    write_test_wav(&wav2);

    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
    })
    .unwrap();
    upsert_tracks(
        app.db(),
        &[
            TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 4.0,
                source: "local".into(),
                file_path: wav1.to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-2".into(),
                title: "Track Two".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 4.0,
                source: "local".into(),
                file_path: wav2.to_string_lossy().into_owned(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let engine = Arc::new(Engine::new().unwrap());
    app.attach_native_engine(engine).unwrap();
    let items = vec![
        QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: None,
        },
    ];
    app.playback()
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();

    assert!(
        app.recover_audio(AudioRecoveryKind::Engine, || {
            Err(tae::TaeError::EngineOperation("injected recovery error".into()))
        })
        .is_err()
    );
    assert_eq!(
        app.playback().audio_recovery_state().phase,
        AudioRecoveryPhase::Failed
    );

    assert!(app.playback().on_track_ended().is_err());
    let snap = app.playback().snapshot();
    assert_ne!(snap.clock.state, PlaybackTransportState::Playing);
    assert_eq!(
        snap.window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|c| c.track_id.as_str()),
        Some("trk-1")
    );
    app.prepare_shutdown().unwrap();
}

#[test]
fn clock_ingest_ignores_transient_idle_during_startup_ramp_and_recovers_at_zero_pos() {
    let t0 = 1_000_000_i64;
    let mut clock = PlaybackSessionClock::new(t0);
    clock.begin(
        PlaybackClockTransition {
            track_id: "trk-1".into(),
            position: 0.0,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        t0,
    );
    // 100ms after start: transient Idle at 0.0s must be rejected so Playing is preserved.
    let r1 = clock.ingest(PlaybackClockSample {
        track_id: "trk-1".into(),
        epoch: clock.epoch(),
        position: 0.0,
        duration: Some(180.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Idle),
        sampled_at_ms: t0 + 100,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(!r1.accepted);
    assert_eq!(r1.reason, Some(PlaybackClockRejectReason::TransitionMismatch));
    assert_eq!(clock.snapshot().state, PlaybackTransportState::Playing);

    // > 500ms (e.g. 800ms): genuine Idle at 0.0s is accepted (F07-T2-02 missing/corrupt file).
    let r2 = clock.ingest(PlaybackClockSample {
        track_id: "trk-1".into(),
        epoch: clock.epoch(),
        position: 0.0,
        duration: Some(180.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Idle),
        sampled_at_ms: t0 + 800,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(r2.accepted);
    assert_eq!(clock.snapshot().state, PlaybackTransportState::Idle);

    // Recovery from Idle -> Playing at pos == 0.0 must NOT be swallowed by interpolating early return.
    let r3 = clock.ingest(PlaybackClockSample {
        track_id: "trk-1".into(),
        epoch: clock.epoch(),
        position: 0.0,
        duration: Some(180.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: t0 + 900,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(r3.accepted);
    assert_eq!(clock.snapshot().state, PlaybackTransportState::Playing);
}

#[test]
fn clock_ingest_adopts_positive_duration_when_behind_and_advanced() {
    let t0 = 1_000_000_i64;
    let mut clock = PlaybackSessionClock::new(t0);
    clock.begin(
        PlaybackClockTransition {
            track_id: "radio:coast".into(),
            position: 0.0,
            duration: Some(0.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        t0,
    );
    assert_eq!(clock.snapshot().duration, 0.0);

    // Prediction at t0+600ms is 0.6s while native sample is at 0.25s (behind > 0 && advanced).
    let res = clock.ingest(PlaybackClockSample {
        track_id: "radio:coast".into(),
        epoch: clock.epoch(),
        position: 0.25,
        duration: Some(24.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: t0 + 600,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(res.accepted);
    assert!(!res.advanced);
    assert_eq!(res.snapshot.duration, 24.0);
    assert_eq!(res.snapshot.revision, 2);
    assert_eq!(res.snapshot.sampled_at_ms, t0 + 600);
    assert_eq!(clock.snapshot().duration, 24.0);
}

#[test]
fn clock_ingest_allows_loading_to_playing_when_behind_and_advanced() {
    let t0 = 1_000_000_i64;
    let mut clock = PlaybackSessionClock::new(t0);
    clock.begin(
        PlaybackClockTransition {
            track_id: "radio:coast".into(),
            position: 0.0,
            duration: Some(0.0),
            rate: Some(1.0),
            state: None,
        },
        t0,
    );
    assert_eq!(clock.snapshot().state, PlaybackTransportState::Loading);
    let rev_before = clock.snapshot().revision;

    // First Playing sample arrives behind predicted playhead (0.25 < 0.60) and advanced (> 0.05).
    let res = clock.ingest(PlaybackClockSample {
        track_id: "radio:coast".into(),
        epoch: clock.epoch(),
        position: 0.25,
        duration: Some(24.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: t0 + 600,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(res.accepted);
    assert!(res.advanced);
    assert_eq!(res.snapshot.state, PlaybackTransportState::Playing);
    assert_eq!(res.snapshot.duration, 24.0);
    assert_eq!(res.snapshot.position, 0.25);
    assert_eq!(res.snapshot.revision, rev_before + 1);
    assert_eq!(clock.snapshot().state, PlaybackTransportState::Playing);

    // Subsequent same-state Playing sample behind predicted anchor (0.50 < 0.85) stays smooth.
    let res2 = clock.ingest(PlaybackClockSample {
        track_id: "radio:coast".into(),
        epoch: clock.epoch(),
        position: 0.50,
        duration: Some(24.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: t0 + 1200,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(res2.accepted);
    assert!(!res2.advanced);
    assert_eq!(res2.snapshot.state, PlaybackTransportState::Playing);
}

#[test]
fn clock_ingest_allows_playing_to_loading_when_behind_and_advanced() {
    let t0 = 1_000_000_i64;
    let mut clock = PlaybackSessionClock::new(t0);
    clock.begin(
        PlaybackClockTransition {
            track_id: "trk-buf".into(),
            position: 0.0,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        t0,
    );
    let r1 = clock.ingest(PlaybackClockSample {
        track_id: "trk-buf".into(),
        epoch: clock.epoch(),
        position: 1.0,
        duration: Some(180.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: t0 + 1000,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(r1.accepted);

    // At t0+1500, predicted position is 1.5s; native reports Buffering/Loading at 1.2s (> 1.05).
    let r2 = clock.ingest(PlaybackClockSample {
        track_id: "trk-buf".into(),
        epoch: clock.epoch(),
        position: 1.2,
        duration: Some(180.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Loading),
        sampled_at_ms: t0 + 1500,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(r2.accepted);
    assert_eq!(r2.snapshot.state, PlaybackTransportState::Loading);
    assert_eq!(clock.snapshot().state, PlaybackTransportState::Loading);
}

#[test]
fn clock_ingest_applies_rate_change_when_behind_and_advanced() {
    let t0 = 1_000_000_i64;
    let mut clock = PlaybackSessionClock::new(t0);
    clock.begin(
        PlaybackClockTransition {
            track_id: "trk-rate".into(),
            position: 0.0,
            duration: Some(0.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        t0,
    );
    let rev_before = clock.snapshot().revision;
    let res = clock.ingest(PlaybackClockSample {
        track_id: "trk-rate".into(),
        epoch: clock.epoch(),
        position: 0.25,
        duration: Some(24.0),
        rate: Some(2.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: t0 + 600,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(res.accepted);
    assert_eq!(res.snapshot.rate, 2.0);
    assert_eq!(res.snapshot.duration, 24.0);
    assert_eq!(res.snapshot.revision, rev_before + 1);
}

#[test]
fn clock_ingest_applies_rate_change_when_not_advanced() {
    let t0 = 1_000_000_i64;
    let mut clock = PlaybackSessionClock::new(t0);
    clock.begin(
        PlaybackClockTransition {
            track_id: "trk-rate-steady".into(),
            position: 5.0,
            duration: Some(30.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        t0,
    );
    let rev_before = clock.snapshot().revision;
    let res = clock.ingest(PlaybackClockSample {
        track_id: "trk-rate-steady".into(),
        epoch: clock.epoch(),
        position: 5.0,
        duration: Some(30.0),
        rate: Some(1.5),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: t0 + 250,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(res.accepted);
    assert!((res.snapshot.rate - 1.5).abs() < 1e-6);
    assert_eq!(res.snapshot.revision, rev_before + 1);
}

#[test]
fn clock_ingest_bumps_revision_when_adopting_duration_when_not_advanced() {
    let t0 = 1_000_000_i64;
    let mut clock = PlaybackSessionClock::new(t0);
    clock.begin(
        PlaybackClockTransition {
            track_id: "trk-dur-steady".into(),
            position: 0.0,
            duration: Some(0.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        t0,
    );
    let rev_before = clock.snapshot().revision;
    let res = clock.ingest(PlaybackClockSample {
        track_id: "trk-dur-steady".into(),
        epoch: clock.epoch(),
        position: 0.0,
        duration: Some(42.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: t0 + 250,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(res.accepted);
    assert_eq!(res.snapshot.duration, 42.0);
    assert_eq!(res.snapshot.revision, rev_before + 1);
}

#[test]
fn stream_title_cache_scopes_to_live_occurrence_and_clears_on_stop() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback.json"),
        dir.path().join("queue.json"),
    );
    let coord =
        PlaybackCoordinator::new(db, None, persistence, &AppSettings::default()).unwrap();
    let radio_snap = serde_json::json!({
        "title": "Night FM",
        "artist": "Radio",
        "source": "radio",
        "radioStationId": "st-1",
        "duration": 0.0
    })
    .to_string();
    let st = coord
        .load_tracks(
            &[
                QueueInsertItem {
                    track_id: "radio:st-1".into(),
                    snapshot_json: Some(radio_snap),
                },
                QueueInsertItem {
                    track_id: "local:trk-2".into(),
                    snapshot_json: Some(
                        serde_json::json!({ "title": "Song 2", "source": "local", "duration": 20.0 })
                            .to_string(),
                    ),
                },
            ],
            0,
            PlaybackOrderMode::Sequential,
            "radio",
            false,
        )
        .unwrap();
    let occ1 = st.window.as_ref().unwrap().current.as_ref().unwrap().entry_id.clone();

    // Simulate cached stream_title for active occurrence
    *coord.stream_title.lock() = Some((occ1.clone(), "Night Radio — Track B".into()));
    assert_eq!(
        coord.snapshot().stream_title.as_deref(),
        Some("Night Radio — Track B")
    );

    // Stale occurrence ID is never leaked onto a different occurrence
    *coord.stream_title.lock() = Some(("stale-occ".into(), "Wrong".into()));
    assert_eq!(coord.snapshot().stream_title, None);

    // Stop clears cached stream_title
    *coord.stream_title.lock() = Some((occ1, "Night Radio — Track B".into()));
    assert!(coord.stop().unwrap().stream_title.is_none());
}

#[test]
fn automatic_queue_skips_newly_banned_tracks_on_next_previous_and_lookahead() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "trk-1".into(),
                title: "One".into(),
                artist: "A1".into(),
                album: "Al1".into(),
                codec: "wav".into(),
                duration: 120.0,
                source: "local".into(),
                file_path: dir.path().join("1.wav").to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-2".into(),
                title: "Two".into(),
                artist: "A2".into(),
                album: "Al2".into(),
                codec: "wav".into(),
                duration: 120.0,
                source: "local".into(),
                file_path: dir.path().join("2.wav").to_string_lossy().into_owned(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-3".into(),
                title: "Three".into(),
                artist: "A3".into(),
                album: "Al3".into(),
                codec: "wav".into(),
                duration: 120.0,
                source: "local".into(),
                file_path: dir.path().join("3.wav").to_string_lossy().into_owned(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let coord = PlaybackCoordinator::new(db.clone(), None, persistence, &AppSettings::default())
        .unwrap();
    let fm_items = vec![
        QueueInsertItem {
            track_id: "ncm:101".into(),
            snapshot_json: Some(
                r#"{"id":"ncm:101","source":"ncm","title":"One","streamUrl":"https://example.com/1.mp3","duration":120}"#
                    .into(),
            ),
        },
        QueueInsertItem {
            track_id: "ncm:102".into(),
            snapshot_json: Some(
                r#"{"id":"ncm:102","source":"ncm","title":"Two","streamUrl":"https://example.com/2.mp3","duration":120}"#
                    .into(),
            ),
        },
        QueueInsertItem {
            track_id: "ncm:103".into(),
            snapshot_json: Some(
                r#"{"id":"ncm:103","source":"ncm","title":"Three","streamUrl":"https://example.com/3.mp3","duration":120}"#
                    .into(),
            ),
        },
    ];
    let q = twilight_db::queue::create_library_queue(
        &db,
        None,
        &fm_items,
        QueueOrder::Original,
        Some(QueuePlayMode::Sequential),
        Some(0),
        "streaming",
        Some(r#"{"providerId":"ncm","personalized":{"key":"fm"}}"#),
    )
    .unwrap();
    coord
        .bind_queue(&q.id, PlaybackOrderMode::Sequential, false, 0.0)
        .unwrap();

    // Ban ncm:102 recording after the personalized FM queue was created.
    db.write(|c| {
        let target_key = twilight_db::personal::build_target_key(
            "identity",
            "recording",
            "rec-ban-102",
        );
        c.execute(
            "INSERT INTO metadata_identity_links (id, entity_id, kind, revision, target_id, state)
             VALUES ('link-ban-102', 'ent-ban-102', 'recording', 1, 'rec-ban-102', 'confirmed')",
            [],
        )?;
        c.execute(
            "INSERT INTO metadata_identity_refs (provider, kind, id_type, value, target_id)
             VALUES ('ncm', 'recording', 'native', '102', 'rec-ban-102')",
            [],
        )?;
        c.execute(
            "INSERT INTO personal_preference_values (target_key, state, revision, updated_at)
             VALUES (?1, 'ban', 1, 1)",
            [target_key],
        )?;
        Ok(())
    })
    .unwrap();

    let win = coord.snapshot().window.unwrap();
    let native = coord.native_items(
        &win,
        PlaybackOrderMode::Sequential,
        &mut NativeBaseItems::default(),
    );
    assert_eq!(native.len(), 2);
    assert_eq!(native[1].source, "https://example.com/3.mp3");

    let after_next = coord.next(false).unwrap();
    assert_eq!(
        after_next.window.as_ref().unwrap().current.as_ref().unwrap().track_id,
        "ncm:103"
    );
    let after_prev = coord.previous(false).unwrap();
    assert_eq!(
        after_prev.window.as_ref().unwrap().current.as_ref().unwrap().track_id,
        "ncm:101"
    );
    let (after_eof, ended) = coord.on_track_ended().unwrap();
    assert!(!ended);
    assert_eq!(
        after_eof.window.as_ref().unwrap().current.as_ref().unwrap().track_id,
        "ncm:103"
    );

    // Non-personalized local queue is NOT filtered even in Heart mode.
    let local_items = vec![
        QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "trk-3".into(),
            snapshot_json: None,
        },
    ];
    let local_q = twilight_db::queue::create_library_queue(
        &db,
        None,
        &local_items,
        QueueOrder::Original,
        Some(QueuePlayMode::Sequential),
        Some(0),
        "library",
        None,
    )
    .unwrap();
    coord
        .bind_queue(&local_q.id, PlaybackOrderMode::Heart, false, 0.0)
        .unwrap();
    let local_next = coord.next(false).unwrap();
    assert_eq!(
        local_next.window.as_ref().unwrap().current.as_ref().unwrap().track_id,
        "trk-2"
    );
}

#[test]
fn long_resume_natural_end_does_not_write_and_shutdown_flushes_latest_seek() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let persistence = PlaybackWorkspacePersistence::new(dir.path().join("playback.json"), dir.path().join("queue.json"));
    let coord = PlaybackCoordinator::new(db.clone(), None, persistence, &AppSettings::default()).unwrap();
    let item = QueueInsertItem { track_id: "long".into(), snapshot_json: Some(r#"{"id":"long","filePath":"C:/Music/long.wav","duration":1260}"#.into()) };
    coord.load_tracks(std::slice::from_ref(&item),0,PlaybackOrderMode::Sequential,"library",true).unwrap();
    coord.seek(160.).unwrap();
    coord.finish_listening_session(now_epoch_ms(),true);
    assert!(coord.bookmarks_state().unwrap().items.is_empty());
    coord.load_tracks(&[item],0,PlaybackOrderMode::Sequential,"library",true).unwrap();
    coord.seek(220.).unwrap();
    coord.pause().unwrap();
    let before=coord.bookmarks_state().unwrap();
    assert!((before.items[0].position_seconds-220.).abs()<1.);
    coord.seek(85.).unwrap();
    coord.flush_resume_bookmark().unwrap();
    // Reopen the service against persisted storage rather than using the previous projection.
    let service = playback_bookmarks::BookmarksService::new(db);
    let (entry,duration,live)=coord.current_entry_with_duration();
    let after=service.list_for_entry(entry.as_ref(),duration,live,0.).unwrap();
    assert_eq!(after.items.len(),1);
    assert!((after.resume_offer.unwrap().position_seconds-85.).abs()<0.1);
}

#[test]
fn displayed_bookmark_commands_cannot_retarget_a_duplicate_or_overwrite_a_new_edit() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback.json"), dir.path().join("queue.json"),
    );
    let coord = PlaybackCoordinator::new(db, None, persistence, &AppSettings::default()).unwrap();
    let track = QueueInsertItem {
        track_id:"song".into(),
        snapshot_json:Some(r#"{"id":"song","filePath":"C:/Music/song.wav","duration":180}"#.into()),
    };
    coord.load_tracks(&[track.clone(),track],0,PlaybackOrderMode::Sequential,"library",false).unwrap();
    let first = BookmarkSelection::from(&coord.bookmarks_state().unwrap());
    coord.seek(23.).unwrap();
    coord.apply_bookmark_command(&first,BookmarkCommand::Add(Some("first".into()))).unwrap();
    let listed=coord.bookmarks_state().unwrap();
    let id=listed.items[0].id.clone();
    assert_eq!(listed.items[0].position_seconds,23.);
    assert!(coord.apply_bookmark_command(&first,BookmarkCommand::Remove(id.clone())).is_err());
    let first=BookmarkSelection::from(&listed);
    coord.next(false).unwrap();
    let second=coord.bookmarks_state().unwrap();
    assert_eq!(second.track_id,first.track_id);
    assert_ne!(second.occurrence_id,first.occurrence_id);
    for command in [BookmarkCommand::Add(None),BookmarkCommand::Seek(id.clone()),BookmarkCommand::DismissResume] {
        assert!(coord.apply_bookmark_command(&first,command).is_err());
    }
    assert_eq!(coord.bookmarks_state().unwrap().items.len(),1);
    let current=BookmarkSelection::from(&second);
    coord.apply_bookmark_command(&current,BookmarkCommand::Rename(id.clone(),"renamed".into())).unwrap();
    assert!(coord.apply_bookmark_command(&current,BookmarkCommand::Remove(id.clone())).is_err());
    let updated=coord.bookmarks_state().unwrap();
    assert_eq!(updated.items[0].label,"renamed");
    let current=BookmarkSelection::from(&updated);
    assert_eq!(coord.apply_bookmark_command(&current,BookmarkCommand::Seek(id.clone())).unwrap().unwrap().clock.position,23.);
    coord.apply_bookmark_command(&current,BookmarkCommand::Remove(id)).unwrap();
    assert!(coord.bookmarks_state().unwrap().items.is_empty());
}

#[test]
fn coordinator_ab_loop_fencing_reset_and_wraparound_rewind() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let coord = PlaybackCoordinator::new(db, None, persistence, &AppSettings::default())
        .unwrap();
    let items = vec![
        QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: Some(r#"{"filePath":"C:/Music/a.wav","duration":180}"#.into()),
        },
        QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: Some(r#"{"filePath":"C:/Music/b.wav","duration":180}"#.into()),
        },
    ];
    let st = coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "manual", true)
        .unwrap();
    let occ1 = st.window.as_ref().unwrap().current.as_ref().unwrap().entry_id.clone();

    let ab0 = coord.ab_loop_state();
    assert!(ab0.available);
    assert_eq!(ab0.mode, AbLoopMode::Off);

    let ab_a = coord.set_ab_loop_a(ab0.revision, &occ1, Some(20.0)).unwrap();
    assert_eq!(ab_a.mode, AbLoopMode::Pending);
    assert!(coord.set_ab_loop_b(ab_a.revision, &occ1, Some(10.0)).is_err());
    let ab_b = coord.set_ab_loop_b(ab_a.revision, &occ1, Some(45.0)).unwrap();
    assert_eq!(ab_b.mode, AbLoopMode::Soft);

    // Changing track resets A-B loop and rejects old occurrence ID.
    coord.next(true).unwrap();
    let ab_next = coord.ab_loop_state();
    assert_eq!(ab_next.mode, AbLoopMode::Off);
    assert_ne!(ab_next.occurrence_id.as_deref(), Some(occ1.as_str()));
    assert!(coord.set_ab_loop_a(ab_b.revision, &occ1, Some(5.0)).is_err());

    // Expected rewind on A-B loop wraparound is accepted by clock.
    let occ2 = ab_next.occurrence_id.unwrap();
    let a2 = coord.set_ab_loop_a(ab_next.revision, &occ2, Some(10.0)).unwrap();
    let _b2 = coord.set_ab_loop_b(a2.revision, &occ2, Some(30.0)).unwrap();
    let now = now_epoch_ms();
    let mut clk = PlaybackSessionClock::new(now);
    clk.begin(
        PlaybackClockTransition {
            track_id: "trk-2".into(),
            position: 10.0,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        now,
    );
    let _ = clk.ingest(PlaybackClockSample {
        track_id: "trk-2".into(),
        epoch: clk.epoch(),
        position: 29.9,
        duration: Some(180.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: now + 1000,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    let wrap = clk.ingest(PlaybackClockSample {
        track_id: "trk-2".into(),
        epoch: clk.epoch(),
        position: 10.1,
        duration: Some(180.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: now + 1100,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: true,
    });
    assert!(wrap.accepted);
    assert!((wrap.snapshot.position - 10.1).abs() < 0.01);
}

#[cfg(windows)]
#[test]
fn loudness_cache_size_and_clear_reset_disk_file_and_in_memory_lru() {
    use crate::{AppCore, AppCorePaths};

    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tone.wav");
    write_rhythmic_wav(&wav, 8, 48_000);

    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
    })
    .unwrap();
    let engine = Arc::new(Engine::new().unwrap());
    app.attach_native_engine(engine).unwrap();

    let rack = &app.playback().native().unwrap().dsp;
    let base = rack.rack_state();
    let mut r = base.clone();
    r.processing.dsp_enabled = true;
    r.processing.direct_mode = false;
    r.processing.volume_normalization = tae::ReplayGainMode::Loudnorm;
    r.graph = serde_json::from_value(serde_json::json!({
        "version": 3,
        "enabled": true,
        "nodes": [{
            "id": "rg",
            "type": "replayGain",
            "enabled": true,
            "params": { "mode": "loudnorm", "targetLufs": -23.0, "truePeakCeilingDb": -1.0, "fallbackDb": -4.0 }
        }]
    }))
    .unwrap();
    app.save_dsp_rack(&base, r).unwrap();

    let item = QueueInsertItem {
        track_id: "synth-loudnorm".into(),
        snapshot_json: Some(serde_json::json!({ "source": wav, "duration": 8.0 }).to_string()),
    };
    app.playback()
        .load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while app.playback().loudness_cache_size().unwrap() == 0 {
        app.playback().tick(now_epoch_ms()).unwrap();
        assert!(std::time::Instant::now() < deadline, "loudness cache file never written");
        std::thread::sleep(std::time::Duration::from_millis(40));
    }

    assert!(app.playback().loudness_cache_size().unwrap() > 0);
    app.playback().clear_loudness_cache().unwrap();
    assert_eq!(app.playback().loudness_cache_size().unwrap(), 0);
    let cache_file = dir.path().join("data").join("loudness-analysis-cache.json");
    assert!(!cache_file.exists());
    assert_eq!(app.playback().loudnorm_status(), "");

    // Re-observing the same currently playing track must re-analyze & repopulate cache.
    let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while app.playback().loudness_cache_size().unwrap() == 0 {
        app.playback().tick(now_epoch_ms()).unwrap();
        assert!(
            std::time::Instant::now() < deadline2,
            "same-track re-observe after clear never repopulated loudness cache"
        );
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(cache_file.exists());

    app.prepare_shutdown().unwrap();
}

#[test]
fn clock_startup_playing_heartbeat_and_set_transport_grace() {
    let mut clk = PlaybackSessionClock::new(1_000);
    clk.begin(
        PlaybackClockTransition {
            track_id: "t1".into(),
            position: 0.0,
            duration: Some(0.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        1_000,
    );
    // Transient Idle inside 500ms grace is rejected
    let r1 = clk.ingest(PlaybackClockSample {
        track_id: "t1".into(),
        epoch: 1,
        position: 0.0,
        duration: Some(0.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Idle),
        sampled_at_ms: 1_050,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(!r1.accepted);
    // Zero-pos Playing heartbeat at +480ms refreshes last_progress_at_ms and fills duration
    let r2 = clk.ingest(PlaybackClockSample {
        track_id: "t1".into(),
        epoch: 1,
        position: 0.0,
        duration: Some(180.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: 1_480,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(r2.accepted);
    assert_eq!(clk.snapshot().duration, 180.0);
    // 1120ms later (< max_prediction_gap_ms 1500ms) must remain Playing, NOT Stalled!
    let est = clk.estimate(2_600).unwrap();
    assert_eq!(est.state, PlaybackTransportState::Playing);
    assert!(!est.needs_resync);

    // begin(Paused) + >500ms sync delay -> set_transport(Playing) refreshes transition_at_ms
    let mut clk2 = PlaybackSessionClock::new(10_000);
    clk2.begin(
        PlaybackClockTransition {
            track_id: "t2".into(),
            position: 0.0,
            duration: Some(120.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Paused),
        },
        10_000,
    );
    clk2.set_transport(PlaybackTransportState::Playing, None, 10_550);
    let r3 = clk2.ingest(PlaybackClockSample {
        track_id: "t2".into(),
        epoch: 1,
        position: 0.0,
        duration: Some(120.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Idle),
        sampled_at_ms: 10_560,
        source: PlaybackSampleSource::NativeInfo,
        expected_rewind: false,
    });
    assert!(!r3.accepted);
    assert_eq!(clk2.snapshot().state, PlaybackTransportState::Playing);
}

#[cfg(windows)]
#[test]
fn ab_loop_native_survives_seek_and_cross_track_bookmark_is_rejected() {
    use crate::{AppCore, AppCorePaths};

    let dir = tempfile::tempdir().unwrap();
    let wav1 = dir.path().join("loop1.wav");
    let wav2 = dir.path().join("loop2.wav");
    write_rhythmic_wav(&wav1, 10, 48_000);
    write_rhythmic_wav(&wav2, 10, 48_000);

    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
    })
    .unwrap();
    let engine = Arc::new(Engine::new().unwrap());
    app.attach_native_engine(Arc::clone(&engine)).unwrap();
    app.playback()
        .native()
        .unwrap()
        .router
        .apply_output_config(tae::OutputConfig {
            output: tae::OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        })
        .unwrap();

    let items = vec![
        QueueInsertItem {
            track_id: "loop-t1".into(),
            snapshot_json: Some(serde_json::json!({ "source": wav1, "duration": 10.0 }).to_string()),
        },
        QueueInsertItem {
            track_id: "loop-t2".into(),
            snapshot_json: Some(serde_json::json!({ "source": wav2, "duration": 10.0 }).to_string()),
        },
    ];
    app.playback()
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();

    // Arm Native A-B loop [2.0, 3.0], then seek to 2.85 and verify native position wraps <= 3.15
    let st0 = app.playback().ab_loop_state();
    let occ1 = st0.occurrence_id.clone().unwrap();
    let st1 = app.playback().set_ab_loop_a(st0.revision, &occ1, Some(2.0)).unwrap();
    let st2 = app.playback().set_ab_loop_b(st1.revision, &occ1, Some(3.0)).unwrap();
    assert_eq!(st2.mode, AbLoopMode::Native);

    app.playback().seek(2.85).unwrap();
    assert_eq!(app.playback().ab_loop_state().mode, AbLoopMode::Native);

    let mut saw_wrap = false;
    let mut last_pos = 2.85_f64;
    for _ in 0..80 {
        let _ = engine.pull_bridge_pcm_timeline(1024, 2, 16_384).unwrap();
        app.playback().tick(now_epoch_ms()).unwrap();
        let info = engine.playback_info().unwrap();
        assert!(
            info.position <= 3.15,
            "native A-B loop blew past B=3.0 after seek: pos={}",
            info.position
        );
        if info.position + 0.2 < last_pos && info.position >= 1.9 {
            saw_wrap = true;
            break;
        }
        last_pos = info.position;
    }
    assert!(saw_wrap, "expected native A-B loop to wrap after seek");

    // Add bookmark on track 1, switch to track 2, verify cross-track jump returns NotFound
    let bm_state = app
        .playback()
        .add_bookmark_at_current(Some("T1 Marker"), Some("loop-t1"), Some(&occ1))
        .unwrap();
    let bm_id = bm_state.items[0].id.clone();

    app.playback().next(false).unwrap();
    let occ2 = app.playback().ab_loop_state().occurrence_id.unwrap();
    let cross_res = app
        .playback()
        .jump_to_bookmark(&bm_id, Some("loop-t2"), Some(&occ2));
    assert!(matches!(cross_res, Err(CoreError::NotFound(_))));

    app.prepare_shutdown().unwrap();
}

#[cfg(windows)]
#[test]
fn automatic_queue_scans_past_100_banned_and_skips_deleted_local_ids() {
    use crate::{AppCore, AppCorePaths};

    let dir = tempfile::tempdir().unwrap();
    let wav_ok = dir.path().join("ok.wav");
    write_rhythmic_wav(&wav_ok, 4, 48_000);
    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();

    let mut items = Vec::new();
    items.push(QueueInsertItem {
        track_id: "ncm:0".into(),
        snapshot_json: Some(serde_json::json!({ "id": "ncm:0", "source": wav_ok, "duration": 4.0 }).to_string()),
    });
    // Insert 105 banned streaming entries + 1 deleted local_id entry
    for i in 1..=105 {
        let tid = format!("ncm:{i}");
        items.push(QueueInsertItem {
            track_id: tid.clone(),
            snapshot_json: Some(
                serde_json::json!({ "id": tid, "source": "ncm", "ncmSongId": i, "streamUrl": format!("https://example.com/{i}.mp3"), "duration": 4.0 }).to_string(),
            ),
        });
        app.db()
            .write(|c| {
                let target_key = twilight_db::personal::build_target_key(
                    "identity",
                    "recording",
                    &format!("rec-ban-over100-{i}"),
                );
                c.execute(
                    "INSERT INTO metadata_identity_links (id, entity_id, kind, revision, target_id, state)
                     VALUES (?1, ?2, 'recording', 1, ?3, 'confirmed')",
                    params![
                        format!("link-ban-over100-{i}"),
                        format!("ent-ban-over100-{i}"),
                        format!("rec-ban-over100-{i}")
                    ],
                )?;
                c.execute(
                    "INSERT INTO metadata_identity_refs (provider, kind, id_type, value, target_id)
                     VALUES ('ncm', 'recording', 'native', ?1, ?2)",
                    params![i.to_string(), format!("rec-ban-over100-{i}")],
                )?;
                c.execute(
                    "INSERT INTO personal_preference_values (target_key, state, revision, updated_at)
                     VALUES (?1, 'ban', 1, 1)",
                    [target_key],
                )?;
                Ok(())
            })
            .unwrap();
    }
    // Add a stale deleted local_id (no snapshot_json) right before the eligible tail track
    items.push(QueueInsertItem {
        track_id: "missing-local-row".into(),
        snapshot_json: None,
    });
    items.push(QueueInsertItem {
        track_id: "ncm:999".into(),
        snapshot_json: Some(
            serde_json::json!({ "id": "ncm:999", "source": "ncm", "ncmSongId": 999, "streamUrl": "https://example.com/999.mp3", "duration": 4.0 }).to_string(),
        ),
    });

    let q = twilight_db::queue::create_library_queue(
        app.db(),
        None,
        &items,
        QueueOrder::Original,
        Some(QueuePlayMode::Sequential),
        Some(0),
        "streaming",
        Some(r#"{"providerId":"ncm","personalized":{"key":"fm"}}"#),
    )
    .unwrap();
    app.playback()
        .bind_queue(&q.id, PlaybackOrderMode::Sequential, false, 0.0)
        .unwrap();

    let stepped = app.playback().next(false).unwrap();
    let cur_id = stepped
        .window
        .as_ref()
        .and_then(|w| w.current.as_ref())
        .map(|c| c.track_id.as_str());
    assert_eq!(cur_id, Some("ncm:999"));

    app.prepare_shutdown().unwrap();
}

#[cfg(windows)]
#[test]
fn runtime_scene_rules_update_syncs_dsp_orchestrator_on_tick() {
    use crate::{AppCore, AppCorePaths};

    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("scene.wav");
    write_rhythmic_wav(&wav, 6, 48_000);

    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
    })
    .unwrap();
    let engine = Arc::new(Engine::new().unwrap());
    app.attach_native_engine(engine).unwrap();

    let item = QueueInsertItem {
        track_id: "sc-1".into(),
        snapshot_json: Some(serde_json::json!({ "source": wav, "duration": 6.0 }).to_string()),
    };
    app.playback()
        .load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    app.playback().tick(now_epoch_ms()).unwrap();

    // Update dsp_scenes at runtime after startup
    let mut sc = tae::DspScene {
        extra: Default::default(),
        id: "runtime-pcm-scene".into(),
        name: "Runtime PCM".into(),
        priority: 50,
        device_match: None,
        genre_match: None,
        graph: tae::DspGraphConfig::default(),
        equalizer_enabled: Some(true),
        crossfeed_enabled: None,
    };
    sc.set_rules(&tae::DspSceneRule {
        source_kinds: vec!["pcm".into()],
        ..Default::default()
    });
    app.try_update_settings(|s| {
        s.dsp_scenes = vec![sc];
        Ok(())
    })
    .unwrap();

    app.playback().tick(now_epoch_ms()).unwrap();
    assert_eq!(
        app.playback().native().unwrap().dsp.rack_state().scene_id.as_deref(),
        Some("runtime-pcm-scene")
    );

    // Updating the already-active scene's graph with the SAME scene ID must re-apply on next tick.
    let mut sc_updated = app.settings().snapshot().dsp_scenes[0].clone();
    sc_updated.graph.nodes.push(tae::types::DspNode {
        extra: Default::default(),
        id: "lim-updated".into(),
        node_type: tae::types::DspNodeType::Limiter,
        enabled: true,
        bypassed: false,
        params: Default::default(),
        label: None,
    });
    app.try_update_settings(|s| {
        s.dsp_scenes = vec![sc_updated];
        Ok(())
    })
    .unwrap();
    app.playback().tick(now_epoch_ms()).unwrap();
    let rack_after = app.playback().native().unwrap().dsp.rack_state();
    assert_eq!(rack_after.scene_id.as_deref(), Some("runtime-pcm-scene"));
    assert_eq!(rack_after.graph.nodes.len(), 1);
    assert_eq!(rack_after.graph.nodes[0].id, "lim-updated");

    app.prepare_shutdown().unwrap();
}

/// Holds every audio open until the test releases it, like a slow stream or device.
struct HeldOpen {
    entered: std::sync::mpsc::SyncSender<()>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
}
impl InputProvider for HeldOpen {
    fn open(&self, _source: &str) -> Option<Box<dyn tae::ffi::SeekableInputStream>> {
        let _ = self.entered.try_send(());
        let _ = self.release.lock().recv_timeout(std::time::Duration::from_secs(10));
        None
    }
}

#[test]
fn a_switch_shows_its_target_and_never_blocks_readers_while_the_audio_opens() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let tracks = ["first", "second"].map(|id| {
        let wav = dir.path().join(format!("{id}.wav"));
        write_test_wav(&wav);
        TrackInput {
            id: id.into(),
            title: id.into(),
            codec: "wav".into(),
            duration: 4.0,
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            ..Default::default()
        }
    });
    upsert_tracks(&db, &tracks).unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let mut settings = AppSettings::default();
    settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
    settings.audio_device = "48000/2".into();
    let engine = Arc::new(Engine::new().unwrap());
    let stack = NativeAudioStack::from_engine(engine);
    let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();
    let items = tracks.map(|track| QueueInsertItem {
        track_id: track.id,
        snapshot_json: None,
    });
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    assert!(coord.opening_snapshot().is_none());

    let (entered, opening) = std::sync::mpsc::sync_channel(1);
    let (release, held) = std::sync::mpsc::channel();
    coord
        .set_input_provider(Some(Arc::new(HeldOpen { entered, release: Mutex::new(held) })))
        .unwrap();
    std::thread::scope(|scope| {
        let switch = scope.spawn(|| coord.next(true));
        opening
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the switch opens its audio through the input provider");

        assert!(coord.try_shared_snapshot().is_none(), "the switch still owns the transport");
        assert!(coord.try_tools_state().is_none());
        assert_eq!(coord.play_mode(), PlaybackOrderMode::Sequential);
        let shown = coord.opening_snapshot().expect("the target is visible before it can play");
        assert_eq!(shown.window.unwrap().current.unwrap().track_id, "second");
        assert_eq!(shown.clock.track_id, "second");
        assert_eq!(shown.clock.state, PlaybackTransportState::Playing);
        assert_eq!(shown.clock.position, 0.0);

        drop(release);
        switch.join().unwrap().unwrap();
    });
    assert!(coord.opening_snapshot().is_none());
    let (range, _) = coord.try_tools_state().unwrap();
    let state = coord.snapshot();
    let current = state.window.unwrap().current.unwrap();
    assert_eq!(current.track_id, "second");
    assert_eq!(range.occurrence_id, Some(current.entry_id));
}
