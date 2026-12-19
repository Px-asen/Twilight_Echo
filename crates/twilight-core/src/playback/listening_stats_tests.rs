use super::*;
use super::native_queue::QUEUE_EXT_QUERIES;
use twilight_db::library::{TrackInput, upsert_tracks};

#[test]
fn native_lookahead_reuses_hydration_and_refreshes_after_external_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let external = TwilightDb::open(&path).unwrap();
    let tracks = ["first", "next"].map(|id| TrackInput {
        id: id.into(),
        title: id.into(),
        source: "local".into(),
        file_key: id.into(),
        file_path: dir
            .path()
            .join(format!("{id}.flac"))
            .to_string_lossy()
            .into_owned(),
        duration: 100.0,
        ..Default::default()
    });
    let files = tracks.each_ref().map(|track| twilight_db::PhysicalFileInput {
        file_key: track.file_key.clone(),
        abs_path: track.file_path.clone(),
        ..Default::default()
    });
    twilight_db::library::upsert_physical_files(&db, &files).unwrap();
    upsert_tracks(&db, &tracks).unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let coord =
        PlaybackCoordinator::new(db, None, persistence, &AppSettings::default()).unwrap();
    let entries = tracks.map(|track| QueueInsertItem {
        track_id: track.id,
        snapshot_json: None,
    });
    let win = coord
        .load_tracks(&entries, 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap()
        .window
        .unwrap();
    let current = win.current.as_ref().unwrap();
    let next = win.next.as_ref().unwrap();

    QUEUE_EXT_QUERIES.set(0);
    for _ in 0..20 {
        build_tae_queue_item(&coord.db, current);
        build_tae_queue_item(&coord.db, next);
    }
    let uncached = QUEUE_EXT_QUERIES.replace(0);
    assert_eq!(uncached, 80);
    let mut cache = NativeBaseItems::default();
    let first = coord.native_items(&win, PlaybackOrderMode::Sequential, &mut cache);
    assert_eq!(QUEUE_EXT_QUERIES.replace(0), 4);
    for _ in 0..20 {
        assert_eq!(
            coord.native_items(&win, PlaybackOrderMode::Sequential, &mut cache),
            first
        );
    }
    let cached = QUEUE_EXT_QUERIES.replace(0);
    assert_eq!(cached, 0);
    eprintln!("20 stable refreshes: {uncached} -> {cached} supplemental metadata queries");

    external.write(|tx| {
        assert_eq!(tx.execute(
            "UPDATE physical_files SET replaygain_track_db = -3 WHERE file_key = ?1",
            [&current.track.as_ref().unwrap().file_key],
        )?, 1);
        tx.execute(
            "INSERT INTO track_ext (track_id, replaygain_json) VALUES (?1, '{\"trackGainDb\":-6}')
             ON CONFLICT(track_id) DO UPDATE SET replaygain_json = excluded.replaygain_json",
            [&next.track_id],
        )?;
        Ok(())
    }).unwrap();
    let updated = coord.native_items(&win, PlaybackOrderMode::Sequential, &mut cache);
    assert_eq!(updated[0].replay_gain_track_db, Some(-3.0));
    assert_eq!(updated[1].replay_gain_track_db, Some(-6.0));
    assert_eq!(QUEUE_EXT_QUERIES.replace(0), 4);
    assert_eq!(updated[0].logical_queue_end, Some(false));
    assert_eq!(updated[1].logical_queue_end, Some(true));

    // Queue semantics update independently of the hydrated metadata.
    let mut terminal = win.clone();
    terminal.queue.total = 1;
    terminal.next = None;
    let items = coord.native_items(&terminal, PlaybackOrderMode::Sequential, &mut cache);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].logical_queue_end, Some(true));
    let items = coord.native_items(&terminal, PlaybackOrderMode::Repeat, &mut cache);
    assert_eq!(items[0].logical_queue_end, Some(false));
    assert_eq!(QUEUE_EXT_QUERIES.replace(0), 0);
}

fn make_coordinator(dir: &Path) -> (TwilightDb, PlaybackCoordinator) {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Artist One".into(),
                album: "Album One".into(),
                codec: "flac".into(),
                duration: 100.0,
                source: "local".into(),
                file_path: "D:/music/1.flac".into(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-2".into(),
                title: "Track Two".into(),
                artist: "Artist Two".into(),
                album: "Album One".into(),
                codec: "mp3".into(),
                duration: 100.0,
                source: "local".into(),
                file_path: "D:/music/2.mp3".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.join("playback-session.json"),
        dir.join("queue-workspace.json"),
    );
    let settings = AppSettings::default();
    let coord = PlaybackCoordinator::new(db.clone(), None, persistence, &settings).unwrap();
    (db, coord)
}

#[test]
fn shared_snapshot_reuses_both_slots_but_samples_every_clock_tick() {
    let dir = tempfile::tempdir().unwrap();
    let (_, coord) = make_coordinator(dir.path());
    assert!(coord.try_shared_snapshot().unwrap().window.is_none());
    let items = ["trk-1", "trk-2"].map(|id| QueueInsertItem {
        track_id: id.into(),
        snapshot_json: None,
    });
    let loaded = coord.load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true).unwrap();
    let pointers = |s: &PlaybackCoordinatorState| {
        let w = s.window.as_ref().unwrap();
        [&w.current, &w.next].map(|entry| {
            entry.as_ref().unwrap().track.as_ref().unwrap().title.as_ptr()
        })
    };
    let original = pointers(&coord.try_shared_snapshot().unwrap());
    for step in 1..=20 {
        let at = loaded.clock.sampled_at_ms + step * 50;
        let tick = coord.tick_shared(at).unwrap();
        assert_eq!(pointers(&tick), original);
        assert_eq!(tick.clock.sampled_at_ms, at);
        assert!((tick.clock.position - step as f64 * 0.05).abs() < 1e-6);
        drop(tick);
        let view = coord.try_shared_snapshot().unwrap();
        assert_eq!(pointers(&view), original);
        assert_eq!(view.clock, coord.try_snapshot().unwrap().clock);
    }

    let retained = coord.try_shared_snapshot().unwrap();
    assert!(Arc::ptr_eq(&retained, &coord.try_shared_snapshot().unwrap()));
    coord.set_volume(0.35).unwrap();
    assert_eq!(coord.try_shared_snapshot().unwrap().volume, 0.35);
    let seek = coord.seek(30.).unwrap();
    let after = coord.try_shared_snapshot().unwrap();
    assert_eq!(after.clock, seek.clock);
    assert_eq!(after.volume, 0.35);
    assert!((retained.clock.position - 1.).abs() < 1e-6);
    assert_ne!(retained.clock.epoch, after.clock.epoch);
}

#[test]
fn shared_snapshot_follows_rehydration_duplicate_occurrences_and_cast() {
    let dir = tempfile::tempdir().unwrap();
    let (db, coord) = make_coordinator(dir.path());
    let items = ["trk-1", "trk-1"].map(|id| QueueInsertItem {
        track_id: id.into(),
        snapshot_json: None,
    });
    let loaded = coord.load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false).unwrap();
    let window = loaded.window.unwrap();
    let first = window.current.unwrap().entry_id;
    let second = window.next.unwrap().entry_id;
    *coord.stream_title.lock() = Some((first.clone(), "First".into()));
    assert_eq!(coord.try_shared_snapshot().unwrap().stream_title.as_deref(), Some("First"));
    *coord.stream_title.lock() = Some((first.clone(), "Updated".into()));
    assert_eq!(coord.try_shared_snapshot().unwrap().stream_title.as_deref(), Some("Updated"));

    db.write(|tx| {
        assert_eq!(tx.execute("UPDATE tracks SET title='Edited' WHERE id='trk-1'", [])?, 1);
        Ok(())
    }).unwrap();
    coord.maintainer.lock().as_mut().unwrap().rebind_window(&db).unwrap();
    {
        let refreshed = coord.try_shared_snapshot().unwrap();
        let w = refreshed.window.as_ref().unwrap();
        assert_eq!(w.queue.revision, window.queue.revision);
        assert_eq!(w.current.as_ref().unwrap().entry_id, first);
        for entry in [&w.current, &w.next] {
            assert_eq!(entry.as_ref().unwrap().track.as_ref().unwrap().title, "Edited");
        }
    }
    coord.next(false).unwrap();
    let advanced = coord.try_shared_snapshot().unwrap();
    assert_eq!(advanced.window.as_ref().unwrap().current.as_ref().unwrap().entry_id, second);
    assert!(advanced.stream_title.is_none());
    drop(advanced);

    coord.cast_claim(&first);
    assert_eq!(coord.try_shared_snapshot().unwrap().clock.state, PlaybackTransportState::Loading);
    assert!(coord.accept_cast(&second, &crate::hub::cast_transport::Sample {
        position: 17., duration: 93., state: PlaybackTransportState::Paused, ended: false,
    }));
    let confirmed = coord.try_shared_snapshot().unwrap();
    assert_eq!(confirmed.clock.source, PlaybackSampleSource::Receiver);
    assert_eq!(confirmed.clock.position, 17.);
    assert_eq!(confirmed.clock, coord.snapshot().clock);
    coord.cast_release();
}

#[test]
fn shared_snapshot_stream_kind_tracks_duration_and_new_hydration() {
    let dir = tempfile::tempdir().unwrap();
    let (_, coord) = make_coordinator(dir.path());
    let item = QueueInsertItem {
        track_id: "stream:station".into(),
        snapshot_json: Some(serde_json::json!({"streamUrl":"https://example.invalid/audio"}).to_string()),
    };
    let state = coord.load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "test", false).unwrap();
    let mut window = Arc::new(state.window.unwrap());
    let mut cache = None;
    assert!(NativeStreamKind::is_live(&mut cache, &window, 0.));
    assert!(NativeStreamKind::is_live(&mut cache, &window, 0.));
    assert!(!NativeStreamKind::is_live(&mut cache, &window, 15.));
    Arc::make_mut(&mut window).current.as_mut().unwrap().snapshot_json =
        Some(serde_json::json!({"isLive":true}).to_string());
    assert!(NativeStreamKind::is_live(&mut cache, &window, 15.));
}

#[test]
fn shared_snapshot_skips_in_flight_transport_even_with_a_cached_window() {
    let dir = tempfile::tempdir().unwrap();
    let (_, coord) = make_coordinator(dir.path());
    assert!(coord.try_shared_snapshot().is_some());
    std::thread::scope(|scope| {
        let _transport = coord.transport_serial.lock();
        let read = scope.spawn(|| coord.try_shared_snapshot().is_none());
        assert!(read.join().unwrap());
    });
    assert!(coord.try_shared_snapshot().is_some());
}

#[test]
fn playback_records_plays_seconds_skips_completions_and_respects_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (db, coord) = make_coordinator(dir.path());
    let stats = ListeningStatsService::new(db);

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

    // Load paused and skip immediately -> must NOT record a skip when never played.
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap();
    coord.next(false).unwrap();
    assert!(stats.top_tracks(10).unwrap().is_empty());

    // Start trk-2, simulate 1s heartbeats over >5s playback via clock + tick, then skip before 50%.
    coord.play().unwrap();
    let start_ms = coord.clock.lock().snapshot().sampled_at_ms;
    let epoch = coord.clock.lock().epoch();
    for step in 1..=6 {
        let at_ms = start_ms + step * 1_000;
        coord.clock.lock().ingest(PlaybackClockSample {
            track_id: "trk-2".into(),
            epoch,
            position: step as f64,
            duration: Some(100.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: at_ms,
            source: PlaybackSampleSource::NativeTimePos,
            expected_rewind: false,
        });
        coord.tick(at_ms).unwrap();
    }
    let rows = stats.top_tracks(10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Track Two");
    assert_eq!(rows[0].plays, 1);
    assert!(rows[0].seconds >= 5.0);

    // Next (<50% of 100s) -> skip recorded on trk-2.
    coord.next(false).unwrap();
    // Wait: wrap=false on sequential at last track keeps trk-2; test previous + natural end on trk-1:
    let after_skip = stats.top_tracks(10).unwrap();
    assert_eq!(after_skip[0].skips, 1);

    // Load trk-1 playing, seek to 5s and call previous() (>3s restart) -> NO skip!
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    coord.seek(10.0).unwrap();
    coord.previous(true).unwrap();
    let trk1_before_end = stats
        .top_tracks(10)
        .unwrap()
        .into_iter()
        .find(|r| r.title == "Track One");
    assert!(trk1_before_end.is_none() || trk1_before_end.unwrap().skips == 0);

    // Natural EOF -> completion + play counted on trk-1.
    coord.on_track_ended().unwrap();
    let trk1 = stats
        .top_tracks(10)
        .unwrap()
        .into_iter()
        .find(|r| r.title == "Track One")
        .unwrap();
    assert_eq!(trk1.completions, 1);
    assert_eq!(trk1.skips, 0);
    assert_eq!(trk1.plays, 1);
}

#[test]
fn short_pause_resume_cycles_count_single_play_and_seek_stop_does_not_complete() {
    let dir = tempfile::tempdir().unwrap();
    let (db, coord) = make_coordinator(dir.path());
    let stats = ListeningStatsService::new(db);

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

    // (a) 4 x 3.1s play/pause cycles across one session on trk-1 must record plays == 1
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let entry1 = coord.snapshot().window.unwrap().current.unwrap();
    let mut cursor_ms = coord
        .listening_tracker
        .lock()
        .as_ref()
        .and_then(|s| s.last_playing_at_ms)
        .unwrap();
    for cycle in 0..4 {
        cursor_ms += 3_100;
        coord.pause_listening_session(cursor_ms);
        if cycle < 3 {
            cursor_ms += 500;
            coord.resume_listening_session(&entry1, cursor_ms);
        }
    }
    coord.finish_listening_session(cursor_ms, false);

    let rows = stats.top_tracks(10).unwrap();
    let trk1 = rows.iter().find(|r| r.title == "Track One").unwrap();
    assert_eq!(trk1.plays, 1);
    assert!(trk1.seconds >= 12.0);

    // (b) 1s listen + seek(95s) + stop() on 100s track trk-2 must record completions == 0
    coord
        .load_tracks(&items, 1, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let start_ms = coord
        .listening_tracker
        .lock()
        .as_ref()
        .and_then(|s| s.last_playing_at_ms)
        .unwrap();
    let epoch = coord.clock.lock().epoch();
    let at_1s = start_ms + 1_000;
    coord.clock.lock().ingest(PlaybackClockSample {
        track_id: "trk-2".into(),
        epoch,
        position: 1.0,
        duration: Some(100.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: at_1s,
        source: PlaybackSampleSource::NativeTimePos,
        expected_rewind: false,
    });
    coord.tick(at_1s).unwrap();
    coord.seek(95.0).unwrap();
    coord.stop().unwrap();

    let rows_after = stats.top_tracks(10).unwrap();
    let trk2 = rows_after.iter().find(|r| r.title == "Track Two").unwrap();
    assert_eq!(trk2.completions, 0);
    assert_eq!(trk2.plays, 0);
    assert!(trk2.seconds >= 0.9);
}

#[test]
fn redundant_play_preserves_elapsed_time_and_live_clock_syncs_without_tick() {
    let dir = tempfile::tempdir().unwrap();
    let (db, coord) = make_coordinator(dir.path());
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "trk-short".into(),
            title: "Short Track".into(),
            artist: "Short Artist".into(),
            album: "Album Short".into(),
            codec: "flac".into(),
            duration: 10.0,
            source: "local".into(),
            file_path: "D:/music/short.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let stats = ListeningStatsService::new(db);

    let items = vec![
        QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "trk-short".into(),
            snapshot_json: None,
        },
    ];

    // (a) 3.5s play -> redundant play() -> 2.5s play -> stop() must record seconds >= 5.5 and plays == 1.
    coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    {
        let mut guard = coord.listening_tracker.lock();
        guard.as_mut().unwrap().last_playing_at_ms = Some(now_epoch_ms() - 3_500);
    }
    coord.play().unwrap();
    {
        let mut guard = coord.listening_tracker.lock();
        let s = guard.as_mut().unwrap();
        assert!(
            s.total_played_seconds >= 3.4,
            "expected redundant play() to preserve 3.5s delta, got {}",
            s.total_played_seconds
        );
        s.last_playing_at_ms = Some(now_epoch_ms() - 2_500);
    }
    coord.stop().unwrap();

    let rows = stats.top_tracks(10).unwrap();
    let trk1 = rows.iter().find(|r| r.title == "Track One").unwrap();
    assert!(
        trk1.seconds >= 5.5,
        "expected seconds >= 5.5 after redundant play(), got {}",
        trk1.seconds
    );
    assert_eq!(trk1.plays, 1);

    // (b) Near-end live-clock position sync on stop() without any intermediate tick().
    coord
        .load_tracks(&items, 2, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    {
        let mut guard = coord.listening_tracker.lock();
        let s = guard.as_mut().unwrap();
        s.total_played_seconds = 6.0;
        s.accumulated_seconds = 6.0;
        s.last_position_sec = 0.0;
    }
    let now = now_epoch_ms();
    let epoch = {
        let mut clock = coord.clock.lock();
        clock.begin(
            PlaybackClockTransition {
                track_id: "trk-short".into(),
                position: 0.0,
                duration: Some(10.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            now - 8_600,
        );
        clock.epoch()
    };
    let ingest = coord.clock.lock().ingest(PlaybackClockSample {
        track_id: "trk-short".into(),
        epoch,
        position: 8.6,
        duration: Some(10.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: now - 600,
        source: PlaybackSampleSource::NativeTimePos,
        expected_rewind: false,
    });
    assert!(ingest.accepted, "expected live clock sample to be accepted");
    // No coord.tick() before stop(): finish_listening_session must sync from live clock (~9.2s / 10.0s >= 0.9).
    coord.stop().unwrap();

    let rows_short = stats.top_tracks(10).unwrap();
    let trk_short = rows_short.iter().find(|r| r.title == "Short Track").unwrap();
    assert_eq!(trk_short.completions, 1);
    assert_eq!(trk_short.skips, 0);
    assert_eq!(trk_short.plays, 1);

    // (c) pause() also syncs live-clock position without an intermediate tick() so subsequent stop() avoids false skip.
    coord
        .load_tracks(&items, 1, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    let now2 = now_epoch_ms();
    let epoch2 = {
        let mut clock = coord.clock.lock();
        clock.begin(
            PlaybackClockTransition {
                track_id: "trk-2".into(),
                position: 0.0,
                duration: Some(100.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            now2 - 60_500,
        );
        clock.epoch()
    };
    let ingest2 = coord.clock.lock().ingest(PlaybackClockSample {
        track_id: "trk-2".into(),
        epoch: epoch2,
        position: 60.0,
        duration: Some(100.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: now2 - 500,
        source: PlaybackSampleSource::NativeTimePos,
        expected_rewind: false,
    });
    assert!(ingest2.accepted, "expected second live clock sample to be accepted");
    coord.pause().unwrap();
    {
        let guard = coord.listening_tracker.lock();
        let pos = guard.as_ref().unwrap().last_position_sec;
        assert!(
            pos >= 60.0,
            "expected pause() to sync live clock position >= 60.0, got {pos}"
        );
    }
    coord.stop().unwrap();
    let rows_final = stats.top_tracks(10).unwrap();
    let trk2 = rows_final.iter().find(|r| r.title == "Track Two");
    assert!(trk2.is_none() || trk2.unwrap().skips == 0);
}
