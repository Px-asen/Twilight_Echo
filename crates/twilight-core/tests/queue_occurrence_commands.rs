use twilight_core::twilight_db::queue::{QueueInsertItem, read_queue_page};
use twilight_core::{AppCore, AppCorePaths, PlaybackOrderMode};

#[test]
fn resume_position_belongs_to_the_saved_occurrence_even_for_duplicate_tracks() {
    use twilight_core::{PlaybackResumeMode, PlaybackTransportState};

    for next_id in ["A", "B"] {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppCorePaths::isolated(dir.path());
        let open = || AppCore::bootstrap(paths.clone(), None, false).unwrap();
        let app = open();
        app.update_settings(|s| s.playback_resume_mode = PlaybackResumeMode::TrackAndPosition)
            .unwrap();
        let items = ["A", next_id].map(|id| QueueInsertItem {
            track_id: id.into(),
            snapshot_json: Some(r#"{"duration":180,"source":"test"}"#.into()),
        });
        let pb = app.playback();
        pb.load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false).unwrap();
        pb.seek(42.).unwrap();
        app.shutdown().unwrap();
        drop(app);

        let app = open();
        let pb = app.playback();
        assert_eq!(pb.snapshot().clock.position, 42.);
        let next = pb.next(false).unwrap().window.unwrap().current.unwrap();
        // No shutdown checkpoint: the disk still holds the first occurrence's position.
        drop(app);
        let app = open();
        let state = app.playback().snapshot();
        assert_eq!(state.window.unwrap().current.unwrap().entry_id, next.entry_id);
        assert_eq!(state.clock.track_id, next_id);
        assert_eq!(state.clock.position, 0.);
        assert_eq!(state.clock.state, PlaybackTransportState::Paused);
        app.shutdown().unwrap();
    }
}

#[test]
fn play_mode_survives_restart_without_a_queue_or_session() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let mut core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    for mode in [
        PlaybackOrderMode::Shuffle,
        PlaybackOrderMode::Repeat,
        PlaybackOrderMode::ListLoop,
        PlaybackOrderMode::Heart,
        PlaybackOrderMode::Sequential,
    ] {
        core.playback().set_play_mode(mode).unwrap();
        assert_eq!(core.settings().snapshot().play_mode, mode);
        core.shutdown().unwrap();
        drop(core);
        assert!(!paths.playback_session_path.exists());
        core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
        let state = core.playback().snapshot();
        assert_eq!(state.play_mode, mode);
        assert!(state.window.is_none());
    }
    core.shutdown().unwrap();
}

#[test]
fn shuffle_all_is_remembered_but_fixed_order_queues_do_not_replace_the_preference() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    let items = [QueueInsertItem {
        track_id: "track".into(),
        snapshot_json: None,
    }];
    let pb = core.playback();
    pb.load_tracks(&items, 0, PlaybackOrderMode::Shuffle, "recent", true)
        .unwrap();
    assert_eq!(core.settings().snapshot().play_mode, PlaybackOrderMode::Shuffle);
    pb.load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap();
    core.shutdown().unwrap();
    drop(core);

    let core = AppCore::bootstrap(paths, None, false).unwrap();
    let restored = core.playback().snapshot();
    assert_eq!(restored.play_mode, PlaybackOrderMode::Shuffle);
    assert!(restored.window.is_none());
    core.shutdown().unwrap();
}

#[test]
fn shuffle_survives_restart_without_reshuffling_the_restored_queue() {
    use twilight_core::PlaybackResumeMode;
    use twilight_core::twilight_db::queue::QueueOrder;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    core.update_settings(|s| s.playback_resume_mode = PlaybackResumeMode::Track)
        .unwrap();
    let items: Vec<_> = (0..5)
        .map(|i| QueueInsertItem {
            track_id: format!("track-{i}"),
            snapshot_json: None,
        })
        .collect();
    let pb = core.playback();
    pb.load_tracks(&items, 2, PlaybackOrderMode::Sequential, "test", false)
        .unwrap();
    let state = pb.set_play_mode(PlaybackOrderMode::Shuffle).unwrap();
    let queue = state.window.unwrap().queue;
    assert_eq!(queue.ordering, QueueOrder::Shuffle);
    let rows = read_queue_page(core.db(), &queue.id, 0, items.len()).unwrap().items;
    core.shutdown().unwrap();
    drop(core);

    let core = AppCore::bootstrap(paths, None, false).unwrap();
    let restored = core.playback().snapshot();
    assert_eq!(core.settings().snapshot().play_mode, PlaybackOrderMode::Shuffle);
    assert_eq!(restored.play_mode, PlaybackOrderMode::Shuffle);
    assert_eq!(restored.window.unwrap().queue, queue);
    assert_eq!(read_queue_page(core.db(), &queue.id, 0, items.len()).unwrap().items, rows);
    core.shutdown().unwrap();
}

#[test]
fn seek_targets_the_occurrence_instead_of_an_equal_track_id() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let items = (0..2)
        .map(|_| QueueInsertItem {
            track_id: "same".into(),
            snapshot_json: Some(r#"{"title":"Same","source":"test","duration":60}"#.into()),
        })
        .collect::<Vec<_>>();
    let before = core
        .playback()
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap();
    let old = before.window.unwrap().current.unwrap().entry_id;
    assert_eq!(
        core.playback()
            .seek_occurrence(&old, 12.)
            .unwrap()
            .clock
            .position,
        12.
    );
    let next = core
        .playback()
        .jump_to_queue_index(1, None, false)
        .unwrap()
        .window
        .unwrap()
        .current
        .unwrap()
        .entry_id;
    assert!(core.playback().seek_occurrence(&old, 22.).is_err());
    assert!(
        core.playback()
            .seek_occurrence_if_current(&old, 22.)
            .unwrap()
            .is_none()
    );
    assert_eq!(core.playback().snapshot().clock.position, 0.);
    assert_eq!(
        core.playback()
            .seek_occurrence(&next, 7.)
            .unwrap()
            .clock
            .position,
        7.
    );
    core.shutdown().unwrap();
}

#[test]
fn undo_fences_revision_rolls_back_failure_and_restores_paused_queue_after_restart() {
    use twilight_core::twilight_db::queue::get_queue_snapshot;
    use twilight_core::{PlaybackResumeMode, PlaybackTransportState};
    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    core.settings()
        .update(|s| s.playback_resume_mode = PlaybackResumeMode::TrackAndPosition)
        .unwrap();
    let items = (0..3)
        .map(|_| QueueInsertItem {
            track_id: "duplicate".into(),
            snapshot_json: Some(r#"{"title":"Same","source":"test","duration":60}"#.into()),
        })
        .collect::<Vec<_>>();
    let before = core
        .playback()
        .load_tracks(&items, 1, PlaybackOrderMode::ListLoop, "test", true)
        .unwrap();
    let queue = before.window.unwrap().queue;
    assert!(!queue.can_undo);
    let entries = read_queue_page(core.db(), &queue.id, 0, 3).unwrap().items;
    let removed = core
        .playback()
        .remove_queue_entry(&entries[1].entry_id)
        .unwrap();
    assert_eq!(removed.clock.state, PlaybackTransportState::Paused);
    assert_eq!(removed.clock.position, 0.);
    let removed = removed.window.unwrap().queue;
    assert!(removed.can_undo);
    assert_eq!(removed.undo_label.as_deref(), Some("移除歌曲"));
    assert!(
        core.playback()
            .undo_queue("different-queue", removed.revision)
            .is_err()
    );
    assert!(
        core.playback()
            .undo_queue(&queue.id, queue.revision)
            .is_err()
    );
    core.db().write(|tx| {
        tx.execute_batch("CREATE TRIGGER reject_undo BEFORE DELETE ON queue_history BEGIN SELECT RAISE(ABORT,'undo write failed');END")?;
        Ok(())
    }).unwrap();
    assert!(
        core.playback()
            .undo_queue(&queue.id, removed.revision)
            .is_err()
    );
    assert_eq!(get_queue_snapshot(core.db(), &queue.id).unwrap(), removed);
    assert_eq!(core.playback().snapshot().window.unwrap().queue, removed);
    core.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER reject_undo")?;
            Ok(())
        })
        .unwrap();
    let restored = core
        .playback()
        .undo_queue(&queue.id, removed.revision)
        .unwrap();
    assert_eq!(restored.clock.state, PlaybackTransportState::Paused);
    assert_eq!(
        restored.window.unwrap().queue.selected_entry_id,
        Some(entries[1].entry_id.clone())
    );
    assert_eq!(
        read_queue_page(core.db(), &queue.id, 0, 3).unwrap().items,
        entries
    );
    core.playback()
        .set_play_mode(PlaybackOrderMode::Shuffle)
        .unwrap();
    let cleared = core.playback().clear_queue().unwrap().window.unwrap().queue;
    assert_eq!(cleared.undo_label.as_deref(), Some("清空队列"));
    core.playback()
        .undo_queue(&queue.id, cleared.revision)
        .unwrap();
    let revision = core.playback().snapshot().window.unwrap().queue.revision;
    let previous_mode = core.playback().undo_queue(&queue.id, revision).unwrap();
    assert_eq!(previous_mode.play_mode, PlaybackOrderMode::ListLoop);
    assert_eq!(core.settings().snapshot().play_mode, PlaybackOrderMode::ListLoop);
    assert!(!previous_mode.window.unwrap().queue.can_undo);
    core.playback().clear_queue().unwrap();
    core.shutdown().unwrap();
    drop(core);
    let core = AppCore::bootstrap(paths, None, false).unwrap();
    // An empty queue still owns its persisted identity and undo history.
    core.playback()
        .restore_playback_session(PlaybackResumeMode::TrackAndPosition)
        .unwrap()
        .unwrap();
    let cleared = core.playback().snapshot().window.unwrap().queue;
    assert!(cleared.can_undo);
    let restored = core
        .playback()
        .undo_queue(&queue.id, cleared.revision)
        .unwrap();
    assert_eq!(restored.clock.state, PlaybackTransportState::Paused);
    assert_eq!(restored.window.unwrap().queue.total, 3);
    core.shutdown().unwrap();
}

#[test]
fn occurrence_commands_select_remove_and_clear_real_queue() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let items: Vec<_> = (0..3)
        .map(|_| QueueInsertItem {
            track_id: "same".into(),
            snapshot_json: Some(r#"{"title":"Same","source":"test"}"#.into()),
        })
        .collect();
    let state = core
        .playback()
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap();
    let queue = state.window.unwrap().queue;
    let entries = read_queue_page(core.db(), &queue.id, 0, 3).unwrap().items;
    let selected = core
        .playback()
        .jump_to_queue_entry(&entries[2].entry_id, false)
        .unwrap();
    assert_eq!(
        selected.window.unwrap().current.unwrap().entry_id,
        entries[2].entry_id
    );
    let removed = core
        .playback()
        .remove_queue_entry(&entries[0].entry_id)
        .unwrap();
    let current = removed.window.unwrap().queue;
    assert_eq!(current.total, 2);
    let remaining = read_queue_page(core.db(), &queue.id, 0, 10).unwrap().items;
    assert!(
        core.playback()
            .clear_queue_fenced(&queue.id, queue.revision)
            .is_err()
    );
    assert!(
        core.playback()
            .clear_queue_fenced("previous-queue", current.revision)
            .is_err()
    );
    assert_eq!(
        read_queue_page(core.db(), &queue.id, 0, 10).unwrap().items,
        remaining
    );
    assert_eq!(core.playback().snapshot().window.unwrap().queue, current);
    let cleared = core
        .playback()
        .clear_queue_fenced(&queue.id, current.revision)
        .unwrap();
    assert_eq!(cleared.window.unwrap().queue.total, 0);
    assert!(
        read_queue_page(core.db(), &queue.id, 0, 10)
            .unwrap()
            .items
            .is_empty()
    );
}
