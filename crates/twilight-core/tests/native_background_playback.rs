//! Exercises real native output with a SQLite queue while no presentation window exists.
use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use twilight_core::tae::Engine;
use twilight_core::twilight_db::queue::QueueInsertItem;
use twilight_core::{AppCore, AppCorePaths, PlaybackOrderMode, PlaybackTransportState};

fn wav(path: &std::path::Path, seconds: u32) {
    let data_bytes = seconds * 44100 * 4;
    let mut data = Vec::new();
    data.extend(b"RIFF");
    data.extend((data_bytes + 36).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16_u32.to_le_bytes());
    data.extend(1_u16.to_le_bytes());
    data.extend(2_u16.to_le_bytes());
    data.extend(44100_u32.to_le_bytes());
    data.extend(176400_u32.to_le_bytes());
    data.extend(4_u16.to_le_bytes());
    data.extend(16_u16.to_le_bytes());
    data.extend(b"data");
    data.extend(data_bytes.to_le_bytes());
    data.resize(44 + data_bytes as usize, 0);
    std::fs::write(path, data).unwrap();
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[test]
fn queue_undo_keeps_native_decoder_and_restores_selected_occurrences_paused() {
    use twilight_core::twilight_db::queue::read_queue_page;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("undo.wav");
    wav(&path, 10);
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(directory.path()),
        Some(engine.clone()),
        false,
    )
    .unwrap();
    let items = (0..3)
        .map(|_| QueueInsertItem {
            track_id: "duplicate".into(),
            snapshot_json: Some(serde_json::json!({"source":path,"duration":10}).to_string()),
        })
        .collect::<Vec<_>>();
    let state = core
        .playback()
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let id = state.window.unwrap().queue.id;
    let entries = read_queue_page(core.db(), &id, 0, 3).unwrap().items;
    let deadline = Instant::now() + Duration::from_secs(5);
    while engine.playback_info().unwrap().position < 0.2 {
        core.playback().tick(now()).unwrap();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    core.playback().seek(2.).unwrap();
    core.playback().tick(now()).unwrap();
    let before = engine.playback_info().unwrap();
    let epoch = core.playback().snapshot().clock.epoch;
    let removed = core
        .playback()
        .remove_queue_entry(&entries[1].entry_id)
        .unwrap();
    let restored = core
        .playback()
        .undo_queue(&id, removed.window.unwrap().queue.revision)
        .unwrap();
    let after = engine.playback_info().unwrap();
    assert_eq!(
        restored.clock.epoch, epoch,
        "unchanged occurrence keeps the clock epoch"
    );
    assert_eq!(restored.clock.state, PlaybackTransportState::Playing);
    assert_eq!(after.source, before.source);
    assert!(after.position >= before.position);
    assert_eq!(
        after.natural_boundaries.track_serial,
        before.natural_boundaries.track_serial
    );
    assert_eq!(
        restored.window.unwrap().next.unwrap().entry_id,
        entries[1].entry_id
    );
    let removed = core
        .playback()
        .remove_queue_entry(&entries[0].entry_id)
        .unwrap();
    assert_eq!(removed.clock.state, PlaybackTransportState::Paused);
    assert_eq!(
        engine.playback_info().unwrap().state,
        twilight_core::tae::PlaybackState::Stopped
    );
    let restored = core
        .playback()
        .undo_queue(&id, removed.window.unwrap().queue.revision)
        .unwrap();
    assert_eq!(restored.clock.state, PlaybackTransportState::Paused);
    assert_eq!(restored.clock.position, 0.);
    assert_eq!(
        restored.window.unwrap().current.unwrap().entry_id,
        entries[0].entry_id
    );
    core.playback().tick(now()).unwrap();
    assert_eq!(
        core.playback().snapshot().clock.state,
        PlaybackTransportState::Paused
    );
    core.playback().seek(1.).unwrap();
    core.playback().play().unwrap();
    core.playback().tick(now()).unwrap();
    assert_eq!(
        engine.playback_info().unwrap().state,
        twilight_core::tae::PlaybackState::Playing
    );
    assert!(engine.playback_info().unwrap().position >= 1.);
    let cleared = core.playback().clear_queue().unwrap().window.unwrap().queue;
    core.playback().tick(now()).unwrap();
    let restored = core.playback().undo_queue(&id, cleared.revision).unwrap();
    assert_eq!(restored.clock.state, PlaybackTransportState::Paused);
    core.playback().play().unwrap();
    core.playback().seek(9.5).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let current = core
            .playback()
            .tick(now())
            .unwrap()
            .window
            .unwrap()
            .current
            .unwrap();
        if current.entry_id == entries[1].entry_id {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "restored native lookahead never advanced"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    core.shutdown().unwrap();
}

#[test]
fn playlist_occurrence_playback_and_restart_use_the_persisted_order() {
    use twilight_core::twilight_db::{library::*, personal::*, playlist_view::*};
    let directory = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(directory.path());
    let source = directory.path().join("playlist.wav");
    wav(&source, 5);
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(paths.clone(), Some(engine.clone()), false).unwrap();
    core.settings()
        .update(|settings| {
            settings.playback_resume_mode = twilight_core::PlaybackResumeMode::TrackAndPosition
        })
        .unwrap();
    upsert_tracks(
        core.db(),
        &[TrackInput {
            id: "one".into(),
            source: "local".into(),
            title: "Playlist".into(),
            file_path: source.to_string_lossy().into(),
            duration: 5.,
            ..Default::default()
        }],
    )
    .unwrap();
    let entries = (0..3)
        .map(|i| PlaylistItemInput {
            entry_id: Some(format!("playlist-{i}")),
            track_id: "one".into(),
            source: "local".into(),
            file_path: source.to_string_lossy().into(),
            snapshot_json: None,
            added_at: 1,
        })
        .collect::<Vec<_>>();
    upsert_playlist(
        core.db(),
        "playlist",
        "重复播放",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &entries,
    )
    .unwrap();
    let view = open_playlist(core.db(), "playlist", &PlaylistQuery::default()).unwrap();
    let state = core
        .playback()
        .load_playlist(&view, 1, PlaybackOrderMode::Sequential)
        .unwrap();
    assert_eq!(state.window.as_ref().unwrap().queue.index, 1);
    assert_eq!(state.window.as_ref().unwrap().queue.total, 3);
    let queue_id = state.window.unwrap().queue.id;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        core.playback().tick(now()).unwrap();
        if engine.playback_info().unwrap().position > 0.1 {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(
        engine
            .playback_info()
            .unwrap()
            .source
            .to_ascii_lowercase()
            .ends_with("playlist.wav")
    );
    core.playback().pause().unwrap();
    core.playback().seek(1.).unwrap();
    core.playback()
        .save_playback_session(twilight_core::PlaybackResumeMode::TrackAndPosition)
        .unwrap();
    core.shutdown().unwrap();
    drop(core);
    drop(engine);
    let restarted = AppCore::bootstrap(paths, None, false).unwrap();
    let restored = restarted
        .playback()
        .restore_playback_session(twilight_core::PlaybackResumeMode::TrackAndPosition)
        .unwrap()
        .unwrap();
    assert_eq!(restored.clock.state, PlaybackTransportState::Paused);
    assert_eq!(restored.window.as_ref().unwrap().queue.id, queue_id);
    assert_eq!(restored.window.unwrap().queue.index, 1);
    assert_eq!(restored.clock.position, 1.);
    restarted.shutdown().unwrap();
}

#[test]
fn context_queue_insert_replaces_lookahead_without_restarting_native_audio() {
    let directory = tempfile::tempdir().unwrap();
    let sources = (0..3)
        .map(|index| {
            let path = directory.path().join(format!("context-{index}.wav"));
            wav(&path, 2);
            path
        })
        .collect::<Vec<_>>();
    let items = sources
        .iter()
        .enumerate()
        .map(|(index, path)| QueueInsertItem {
            track_id: format!("context-{index}"),
            snapshot_json: Some(serde_json::json!({"source":path,"duration":2}).to_string()),
        })
        .collect::<Vec<_>>();
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(directory.path()),
        Some(engine.clone()),
        false,
    )
    .unwrap();
    twilight_core::twilight_db::library::upsert_tracks(
        core.db(),
        &sources
            .iter()
            .enumerate()
            .map(
                |(index, path)| twilight_core::twilight_db::library::TrackInput {
                    id: format!("context-{index}"),
                    title: format!("Context {index}"),
                    source: "local".into(),
                    file_path: path.to_string_lossy().into(),
                    duration: 2.,
                    ..Default::default()
                },
            )
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let tracks = (0..3)
        .map(|index| {
            twilight_core::twilight_db::library::get_track_by_id(
                core.db(),
                &format!("context-{index}"),
            )
            .unwrap()
            .unwrap()
        })
        .collect::<Vec<_>>();
    core.playback()
        .load_tracks(&items[..2], 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        core.playback().tick(now()).unwrap();
        if engine.playback_info().unwrap().position > 0.2 {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    let before = engine.playback_info().unwrap();
    assert!(
        before.upcoming_track.as_ref().unwrap().replay_gain_track_db.is_none()
    );
    core.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO track_ext (track_id, replaygain_json) VALUES (?1, '{\"trackGainDb\":-7}')
                 ON CONFLICT(track_id) DO UPDATE SET replaygain_json = excluded.replaygain_json",
                [&tracks[1].id],
            )?;
            Ok(())
        })
        .unwrap();
    core.playback().tick(now()).unwrap();
    let refreshed = engine.playback_info().unwrap();
    assert_eq!(
        refreshed.upcoming_track.as_ref().unwrap().replay_gain_track_db,
        Some(-7.0),
    );
    assert_eq!(refreshed.source, before.source);
    assert!(refreshed.position >= before.position - 0.05);

    core.playback()
        .insert_library_tracks(&tracks[2..], true)
        .unwrap();
    let inserted = engine.playback_info().unwrap();
    assert_eq!(inserted.source, before.source);
    assert!(inserted.position >= before.position - 0.05);
    core.playback()
        .insert_library_tracks(&tracks[..1], false)
        .unwrap();
    assert_eq!(core.playback().snapshot().window.unwrap().queue.total, 4);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let state = core.playback().tick(now()).unwrap();
        if state
            .window
            .as_ref()
            .unwrap()
            .current
            .as_ref()
            .unwrap()
            .track_id
            == "context-2"
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "inserted next track did not become native lookahead: {state:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        engine
            .playback_info()
            .unwrap()
            .source
            .contains("context-2.wav")
    );
    core.shutdown().unwrap();
}

#[test]
fn explicit_play_after_a_queue_advance_keeps_the_clock_and_successor() {
    let dir = tempfile::tempdir().unwrap();
    let entries: Vec<_> = (0..3)
        .map(|i| {
            let source = dir.path().join(format!("track-{i}.wav"));
            wav(&source, 3);
            QueueInsertItem {
                track_id: format!("track-{i}"),
                snapshot_json: Some(serde_json::json!({"source":source,"duration":3}).to_string()),
            }
        })
        .collect();
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), Some(engine.clone()), false)
        .unwrap();
    let playback = core.playback();
    playback.load_tracks(&entries, 0, PlaybackOrderMode::Sequential, "test", true).unwrap();
    let first = engine.playback_info().unwrap();
    // Reproduce the cursor left by an EOF between loading the new queue and Play.
    engine.select_queue_index(1).unwrap();
    engine.play(&first.source, 0.).unwrap();
    let start = Instant::now();
    loop {
        let state = playback.tick_shared(now()).unwrap();
        let native = engine.playback_info().unwrap();
        assert_eq!(state.clock.state, PlaybackTransportState::Playing,
            "native {:?} at {:.3}s (index {}), clock at {:.3}s",
            native.state, native.position, native.queue_index, state.clock.position);
        if start.elapsed() >= Duration::from_millis(1800) {
            assert_eq!(native.queue_index, 0);
            assert_eq!(native.upcoming_queue_index, 1);
            assert_eq!(state.clock.track_id, "track-0");
            assert!(native.position > 1.5 && (state.clock.position - native.position).abs() < 0.3);
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    playback.pause().unwrap();
    assert_eq!(playback.tick_shared(now()).unwrap().clock.state, PlaybackTransportState::Paused);
    playback.stop().unwrap();
    core.shutdown().unwrap();
}

#[test]
fn native_progress_and_occurrences_advance_without_restarting_the_current_stream() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("same.wav");
    wav(&source, 2);
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path()),
        Some(engine.clone()),
        false,
    )
    .unwrap();
    let entries: Vec<_> = (0..4)
        .map(|_| QueueInsertItem {
            track_id: "same-track".into(),
            snapshot_json: Some(
                serde_json::json!({"source":source.to_str().unwrap(),"duration":2}).to_string(),
            ),
        })
        .collect();
    let first = core
        .playback()
        .load_tracks(&entries, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let queue = first.window.unwrap().queue.id;
    let mut positions = std::collections::BTreeSet::new();
    let mut last_position = 0.;
    let mut last_index = -1;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let state = core.playback().tick(now()).unwrap();
        let window = state.window.as_ref().unwrap();
        assert_eq!(window.queue.id, queue);
        let index = window.queue.index;
        positions.insert(index);
        if index == last_index && state.clock.state == PlaybackTransportState::Playing {
            assert!(
                state.clock.position + 0.15 >= last_position,
                "native playhead rewound within occurrence {index}"
            );
        }
        last_index = index;
        last_position = state.clock.position;
        if state.clock.state == PlaybackTransportState::Ended {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "queue did not reach natural EOF: {state:?}"
        );
        std::thread::sleep(Duration::from_millis(35));
    }
    assert_eq!(positions.into_iter().collect::<Vec<_>>(), vec![0, 1, 2, 3]);
    assert_eq!(core.playback().playback_order_history().len(), 4);
    assert!(
        engine
            .playback_info()
            .unwrap()
            .natural_boundaries
            .track_serial
            >= 4
    );
    // Ended playback can be restarted explicitly, then stopped without inheriting EOF state.
    core.playback().play().unwrap();
    assert!(core.playback().tick(now()).unwrap().clock.position < 0.5);
    core.playback().stop().unwrap();
    assert_eq!(
        core.playback().tick(now()).unwrap().clock.state,
        PlaybackTransportState::Idle
    );
    core.shutdown().unwrap();
}

#[test]
fn unbound_transport_is_nonblocking_and_empty_eof_is_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    assert!(core.playback().next(true).unwrap().window.is_none());
    assert!(core.playback().on_track_ended().unwrap().1);
    core.shutdown().unwrap();
}

#[test]
fn recovered_engine_reuses_queue_and_failed_save_keeps_services_usable() {
    let dir = tempfile::tempdir().unwrap();
    let path = AppCorePaths::isolated(dir.path());
    let source = dir.path().join("recover.wav");
    wav(&source, 5);
    let core = AppCore::bootstrap(path.clone(), None, false).unwrap();
    let entry = QueueInsertItem {
        track_id: "recovered".into(),
        snapshot_json: Some(serde_json::json!({"source":source,"duration":5}).to_string()),
    };
    let state = core
        .playback()
        .load_tracks(&[entry], 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap();
    core.playback().seek(1.0).unwrap();
    core.attach_native_engine(Arc::new(Engine::new().unwrap()))
        .unwrap();
    let recovered = core.playback().snapshot();
    assert_eq!(
        recovered.window.unwrap().queue.id,
        state.window.unwrap().queue.id
    );
    assert_eq!(recovered.clock.position, 1.0);
    assert!(core.playback().native().is_some());
    assert!(core.playback().toggle_current_favorite().unwrap());
    assert!(core.playback().current_favorite().unwrap());
    let blocking_path = std::path::PathBuf::from(format!("{}.tmp", path.settings_path.display()));
    std::fs::create_dir_all(&blocking_path).unwrap();
    assert!(core.prepare_shutdown().is_err());
    core.playback().play().unwrap();
    core.playback().pause().unwrap();
    std::fs::remove_dir(&blocking_path).unwrap();
    core.shutdown().unwrap();
}

#[test]
fn sql_loop_mode_and_mode_changes_preserve_live_native_position() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("loop.wav");
    wav(&source, 2);
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path()),
        Some(engine.clone()),
        false,
    )
    .unwrap();
    let items: Vec<_> = (0..3)
        .map(|i| QueueInsertItem {
            track_id: format!("loop-{i}"),
            snapshot_json: Some(serde_json::json!({"source":source,"duration":2}).to_string()),
        })
        .collect();
    core.playback()
        .load_tracks(&items, 0, PlaybackOrderMode::ListLoop, "test", true)
        .unwrap();
    let mut order = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(12);
    while order.len() < 4 {
        let state = core.playback().tick(now()).unwrap();
        let index = state.window.unwrap().queue.index;
        if order.last() != Some(&index) {
            order.push(index);
        }
        assert!(Instant::now() < deadline, "loop did not advance: {order:?}");
        std::thread::sleep(Duration::from_millis(35));
    }
    assert_eq!(order, vec![0, 1, 2, 0]);
    core.playback().seek(0.7).unwrap();
    core.playback()
        .set_play_mode(PlaybackOrderMode::Repeat)
        .unwrap();
    core.playback().tick(now()).unwrap();
    assert!(engine.playback_info().unwrap().position >= 0.6);
    let serial = engine
        .playback_info()
        .unwrap()
        .natural_boundaries
        .track_serial;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let state = core.playback().tick(now()).unwrap();
        assert_eq!(state.window.unwrap().queue.index, 0);
        if engine
            .playback_info()
            .unwrap()
            .natural_boundaries
            .track_serial
            > serial
        {
            break;
        }
        assert!(Instant::now() < deadline, "repeat did not loop");
        std::thread::sleep(Duration::from_millis(35));
    }
    core.playback().stop().unwrap();
    core.shutdown().unwrap();
}

#[test]
fn hifi_timer_stops_at_logical_end_and_never_rearms_after_firing() {
    use twilight_core::{PlaybackResumeMode, SleepTimerMode as Mode, tae::PlaybackState};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("timer.wav");
    wav(&path, 1);
    let paths = AppCorePaths::isolated(dir.path());
    let session_path = paths.playback_session_path.clone();
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(paths, Some(engine.clone()), false).unwrap();
    let cfg = core
        .update_settings(|s| {
            s.sleep_timer.fade_seconds = 0;
            s.playback_resume_mode = PlaybackResumeMode::Track;
        })
        .unwrap();
    let pb = core.playback();
    let entries: Vec<_> = (0..3)
        .map(|i| QueueInsertItem {
            track_id: format!("t{i}"),
            snapshot_json: Some(serde_json::json!({"source":path,"duration":1}).to_string()),
        })
        .collect();
    pb.load_tracks(&entries, 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap();
    let armed = pb
        .edit_desktop_sleep_timer(None, Some((Mode::QueueEnd, 30)), &cfg)
        .unwrap()
        .sleep_timer
        .unwrap();
    assert!(pb.edit_desktop_sleep_timer(None, None, &cfg).is_err());
    // A manual skip does not synthesize EOF.
    assert_eq!(pb.next(false).unwrap().sleep_timer, Some(armed.clone()));
    pb.jump_to_queue_index(0, None, false).unwrap();
    pb.restore_playback_session(cfg.playback_resume_mode)
        .unwrap();
    assert_eq!(pb.snapshot().sleep_timer, Some(armed));
    pb.play().unwrap();
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut seen = Vec::new();
    loop {
        let state = pb.tick(now()).unwrap();
        let idx = state.window.unwrap().queue.index;
        if seen.last() != Some(&idx) {
            seen.push(idx);
        }
        if state.sleep_timer.unwrap().triggered {
            assert_eq!(state.clock.state, PlaybackTransportState::Idle);
            assert_eq!(
                engine.playback_info().unwrap().state,
                PlaybackState::Stopped
            );
            break;
        }
        assert!(Instant::now() < deadline, "queue deadline missed: {seen:?}");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(seen, [0, 1, 2]);
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(session_path).unwrap()).unwrap();
    assert!(saved["sleepTimer"].is_null());
    pb.play().unwrap();
    assert!(pb.snapshot().sleep_timer.is_none());
    core.shutdown().unwrap();
}

#[test]
fn hifi_countdown_fades_only_temporary_gain_and_transport_can_interrupt() {
    use twilight_core::{SleepTimerMode as Mode, tae::PlaybackState};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fade.wav");
    wav(&path, 20);
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path()),
        Some(engine.clone()),
        false,
    )
    .unwrap();
    let cfg = core
        .update_settings(|s| {
            s.software_volume = 0.6;
            s.sleep_timer.fade_seconds = 4;
            s.playback_resume_mode = twilight_core::PlaybackResumeMode::Track;
        })
        .unwrap();
    let pb = core.playback();
    let entry = QueueInsertItem {
        track_id: "fade".into(),
        snapshot_json: Some(serde_json::json!({"source":path,"duration":20}).to_string()),
    };
    pb.load_tracks(&[entry], 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let session = AppCorePaths::isolated(dir.path()).playback_session_path;
    // Open a valid saved countdown close to its deadline instead of jumping the native audio clock.
    let arm = || {
        pb.edit_desktop_sleep_timer(None, Some((Mode::Minutes, 1)), &cfg)
            .unwrap();
        let mut doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&session).unwrap()).unwrap();
        let end = now() + 600;
        doc["sleepTimer"]["endsAtMs"] = end.into();
        std::fs::write(&session, serde_json::to_vec(&doc).unwrap()).unwrap();
        pb.restore_playback_session(cfg.playback_resume_mode)
            .unwrap();
        pb.play().unwrap();
        while now() < end {
            pb.tick(now()).unwrap();
            std::thread::sleep(Duration::from_millis(25));
        }
        pb.tick(now()).unwrap();
    };
    arm();
    std::thread::sleep(Duration::from_millis(1000));
    let half = pb.tick(now()).unwrap();
    assert!((0.5..0.9).contains(&half.sleep_fade_gain), "{half:?}");
    assert!((half.volume - 0.6).abs() < 0.001);
    let paused = pb.pause().unwrap();
    assert!(paused.sleep_timer.is_none());
    assert_eq!(paused.sleep_fade_gain, 1.);
    pb.play().unwrap();
    arm();
    let limit = Instant::now() + Duration::from_secs(6);
    while engine.playback_info().unwrap().state != PlaybackState::Stopped {
        pb.tick(now()).unwrap();
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        engine.playback_info().unwrap().state,
        PlaybackState::Stopped
    );
    assert_eq!(pb.snapshot().sleep_fade_gain, 1.);
    assert!((engine.playback_info().unwrap().volume - 0.6).abs() < 0.001);
    core.shutdown().unwrap();
}

#[test]
fn hifi_direct_mode_remembers_requested_rate_and_track_timer_uses_stop() {
    use twilight_core::{SleepTimerMode, tae::PlaybackState};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.wav");
    wav(&path, 2);
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path()),
        Some(engine.clone()),
        false,
    )
    .unwrap();
    let pb = core.playback();
    let cfg = core
        .update_settings(|s| s.sleep_timer.fade_seconds = 0)
        .unwrap();
    assert!(cfg.audio_processing.direct_mode);
    let items: Vec<_> = (0..3)
        .map(|i| QueueInsertItem {
            track_id: format!("t{i}"),
            snapshot_json: Some(serde_json::json!({"source":path,"duration":2}).to_string()),
        })
        .collect();
    pb.load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    assert_eq!(pb.cycle_playback_rate().unwrap(), 1.);
    let direct = pb.native().unwrap().dsp.rack_state();
    let mut draft = direct.clone();
    draft.processing.dsp_enabled = true;
    draft.processing.direct_mode = false;
    let (enabled, _) = core.save_dsp_rack(&direct, draft).unwrap();
    assert_eq!(engine.playback_info().unwrap().playback_rate, 1.25);
    for rate in [1.5, 2., 0.75, 1.] {
        assert_eq!(pb.cycle_playback_rate().unwrap(), rate);
    }
    core.save_dsp_rack(&enabled, direct).unwrap();
    pb.edit_desktop_sleep_timer(None, Some((SleepTimerMode::TrackEnd, 30)), &cfg)
        .unwrap();
    let limit = Instant::now() + Duration::from_secs(8);
    loop {
        let st = pb.tick(now()).unwrap();
        if st.sleep_timer.unwrap().triggered {
            assert_eq!(st.window.unwrap().queue.index, 1);
            assert_eq!(
                engine.playback_info().unwrap().state,
                PlaybackState::Stopped
            );
            break;
        }
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(25));
    }
    core.shutdown().unwrap();
}

#[test]
fn hifi_failed_save_keeps_the_observed_timer_and_expired_sessions_do_not_rearm() {
    use twilight_core::{PlaybackResumeMode, SleepTimerMode as Mode};
    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let session = paths.playback_session_path.clone();
    let core = AppCore::bootstrap(paths, None, false).unwrap();
    let cfg = core
        .update_settings(|s| s.playback_resume_mode = PlaybackResumeMode::Track)
        .unwrap();
    let pb = core.playback();
    pb.load_tracks(
        &[QueueInsertItem {
            track_id: "test".into(),
            snapshot_json: Some(r#"{"title":"timer test","duration":4}"#.to_string()),
        }],
        0,
        PlaybackOrderMode::Sequential,
        "test",
        false,
    )
    .unwrap();
    let active = pb
        .edit_desktop_sleep_timer(None, Some((Mode::Minutes, 1)), &cfg)
        .unwrap()
        .sleep_timer
        .unwrap();
    let held = dir.path().join("held-session.json");
    std::fs::rename(&session, &held).unwrap();
    std::fs::create_dir(&session).unwrap();
    let result = pb.edit_desktop_sleep_timer(Some(&active), None, &cfg);
    assert!(result.is_err());
    assert_eq!(pb.snapshot().sleep_timer.as_ref(), Some(&active));
    std::fs::remove_dir(&session).unwrap();
    let mut doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&held).unwrap()).unwrap();
    doc["sleepTimer"]["endsAtMs"] = (now() - 1).into();
    std::fs::write(&session, serde_json::to_vec(&doc).unwrap()).unwrap();
    drop(core);
    let reopened = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    assert!(reopened.playback().snapshot().sleep_timer.is_none());
    assert!(
        reopened
            .playback()
            .snapshot()
            .window
            .unwrap()
            .current
            .is_some()
    );
}

#[test]
fn cold_start_and_recovered_engine_acknowledge_the_saved_gain_before_playback() {
    for (initial, ceiling, requested) in [(true, 0.35, 0.70), (true, 1., 0.), (false, 0.80, 0.22)] {
        let dir=tempfile::tempdir().unwrap();
        let paths=AppCorePaths::isolated(dir.path());
        std::fs::create_dir_all(&paths.data_dir).unwrap();
        let cfg=serde_json::json!({"softwareVolume": requested, "audioDeviceProfiles":{"volumeCeiling":ceiling}});
        std::fs::write(&paths.settings_path,serde_json::to_vec(&cfg).unwrap()).unwrap();
        let e=Arc::new(Engine::new().unwrap());
        let core=AppCore::bootstrap(paths,initial.then(||e.clone()),false).unwrap();
        if !initial {core.attach_native_engine(e.clone()).unwrap()}
        let expected=f64::min(ceiling,requested);
        assert!((core.playback().snapshot().volume-expected).abs()<1e-5);
        assert!((e.playback_info().unwrap().volume-expected).abs()<1e-5,"initial={initial} wanted={expected}");
        core.shutdown().unwrap();
    }
}

#[test]
fn movie_leases_restore_the_current_user_gain_only_after_the_last_soundtrack_stops(){
    let dir=tempfile::tempdir().unwrap();let paths=AppCorePaths::isolated(dir.path());
    let e=Arc::new(Engine::new().unwrap());let core=AppCore::bootstrap(paths,Some(e.clone()),false).unwrap();
    let p=core.playback();p.set_volume(0.3).unwrap();
    let a=p.suppress_song_for_movie().unwrap();let b=p.suppress_song_for_movie().unwrap();
    p.set_volume(0.22).unwrap();
    assert_eq!(e.playback_info().unwrap().volume,0.);
    assert!((p.snapshot().volume-0.22).abs()<1e-5);
    drop(a);assert_eq!(e.playback_info().unwrap().volume,0.);
    drop(b);assert!((e.playback_info().unwrap().volume-0.22).abs()<1e-5);
    let silent=p.suppress_song_for_movie().unwrap();p.set_volume(0.).unwrap();drop(silent);
    assert_eq!(e.playback_info().unwrap().volume,0.);
}
