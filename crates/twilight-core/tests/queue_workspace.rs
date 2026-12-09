use std::sync::atomic::AtomicBool;
use twilight_core::playback::WorkspaceRestoreSources;

#[test]
fn old_native_workspace_import_uses_file_baseline_after_library_metadata_changes() {
    use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    std::fs::create_dir_all(&paths.data_dir).unwrap();
    let raw=serde_json::json!({"version":1,"sessions":[],"history":[{"id":"old-native-history","playedAtMs":1795168800123_i64,"trackId":"old-track","title":"Old Title","artist":"Old Artist","playMode":"sequential"}]}).to_string();
    std::fs::write(&paths.queue_workspace_path, &raw).unwrap();
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    let imported = core.playback().workspace_snapshot().unwrap();
    assert_eq!(imported.data.history[0].id, "old-native-history");
    assert_eq!(
        imported.data.history[0].played_at,
        "2026-11-20T10:00:00.123Z"
    );
    upsert_tracks(
        core.db(),
        &[TrackInput {
            id: "old-track".into(),
            source: "local".into(),
            title: "New Metadata".into(),
            file_path: "D:/new-path.wav".into(),
            duration: 42.,
            ..Default::default()
        }],
    )
    .unwrap();
    core.shutdown().unwrap();
    drop(core);
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    assert_eq!(core.playback().workspace_snapshot().unwrap(), imported);
    assert_eq!(
        std::fs::read_to_string(&paths.queue_workspace_path).unwrap(),
        raw
    );
    core.shutdown().unwrap();
}

#[test]
fn array_restore_retains_duplicates_and_orders_skips_missing_and_rolls_back_cancelled_publication()
{
    use rusqlite::functions::FunctionFlags;
    use std::sync::{Arc, atomic::Ordering};
    use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let file = dir.path().join("local.wav");
    std::fs::write(&file, b"fixture read authorization").unwrap();
    upsert_tracks(
        core.db(),
        &[TrackInput {
            id: "present".into(),
            source: "local".into(),
            file_path: file.to_string_lossy().into(),
            title: "Present".into(),
            duration: 30.,
            ..Default::default()
        }],
    )
    .unwrap();
    let entry = |id: &str, occurrence: &str| serde_json::json!({"id":id,"queueEntryId":occurrence,"source":"local","title":id,"artist":"A","album":"B","duration":30.});
    let document = serde_json::json!({"version":1,"sessions":[{"id":"array","name":"混合会话","createdAt":"2026-11-20T01:00:00.000Z","updatedAt":"2026-11-20T01:00:00.000Z","playMode":"shuffle","entries":[entry("present","second"),entry("missing","missing"),entry("present","first")],"originalEntryIds":["first","missing","second"],"currentEntryId":"missing","position":15.}],"history":[]});
    store::import_document(core.db(), "fixture", &document.to_string(), 1795168800000).unwrap();
    let result = core
        .playback()
        .restore_workspace_session(
            0,
            "array",
            false,
            &AtomicBool::new(false),
            &WorkspaceRestoreSources::default(),
        )
        .unwrap();
    assert_eq!(
        (result.restored, result.unavailable, result.deferred),
        (2, 1, 0)
    );
    assert_eq!(result.issues[0].occurrence_id, "missing");
    let state = core.playback().snapshot();
    assert_eq!(state.clock.position, 0.);
    assert_eq!(state.clock.state, PlaybackTransportState::Paused);
    let original = state.window.unwrap().queue;
    let rows = read_queue_page(core.db(), &original.id, 0, 3)
        .unwrap()
        .items;
    assert_eq!(
        rows.iter()
            .map(|e| (e.entry_id.as_str(), e.original_position))
            .collect::<Vec<_>>(),
        [("second", 1), ("first", 0)]
    );
    // Cancel from inside publication to prove transaction rollback, not just a pre-cancel check.
    let mut large = document;
    large["sessions"][0]["entries"] = (0..1000)
        .map(|i| entry("present", &format!("e{i}")))
        .collect::<Vec<_>>()
        .into();
    large["sessions"][0]["originalEntryIds"] = (0..1000)
        .map(|i| format!("e{i}"))
        .collect::<Vec<_>>()
        .into();
    large["sessions"][0]["currentEntryId"] = "e0".into();
    store::import_document(core.db(), "fixture", &large.to_string(), 1795168800000).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    core.db().write(move |tx|{tx.create_scalar_function("cancel_session_restore",0,FunctionFlags::SQLITE_UTF8,move |_|{signal.store(true,Ordering::Release);Ok(1)})?;
        tx.execute_batch("CREATE TRIGGER cancel_session AFTER INSERT ON queue_entries WHEN NEW.position=500 BEGIN SELECT cancel_session_restore();END")?;Ok(())}).unwrap();
    let rev = store::read(core.db()).unwrap().revision;
    assert!(
        core.playback()
            .restore_workspace_session(
                rev,
                "array",
                false,
                &cancel,
                &WorkspaceRestoreSources::default()
            )
            .is_err()
    );
    assert_eq!(core.playback().snapshot().window.unwrap().queue, original);
    assert_eq!(
        read_queue_page(core.db(), &original.id, 0, 3)
            .unwrap()
            .items,
        rows
    );
    core.db()
        .read(|c| {
            assert_eq!(
                c.query_row(
                    "SELECT count(*) FROM queues WHERE source_kind='session'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
    core.shutdown().unwrap();
}
use twilight_core::twilight_db::{queue::*, queue_workspace as store};
use twilight_core::{AppCore, AppCorePaths, PlaybackOrderMode, PlaybackTransportState};

#[test]
fn workspace_records_only_play_attempts_preserves_shared_cursor_and_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    let items=(0..3).map(|_|QueueInsertItem{track_id:"same".into(),snapshot_json:Some(serde_json::json!({"id":"same","source":"local","title":"Song","artist":"Artist","album":"Album","duration":10.}).to_string())}).collect::<Vec<_>>();
    let state = core
        .playback()
        .load_tracks(&items, 0, PlaybackOrderMode::ListLoop, "test", false)
        .unwrap();
    let q = state.window.unwrap().queue;
    assert!(
        core.playback()
            .workspace_snapshot()
            .unwrap()
            .data
            .history
            .is_empty()
    );
    core.playback().play().unwrap();
    core.playback().pause().unwrap();
    core.playback().play().unwrap();
    assert_eq!(
        core.playback()
            .workspace_snapshot()
            .unwrap()
            .data
            .history
            .len(),
        1
    );
    core.playback().stop().unwrap();
    core.playback().play().unwrap();
    assert_eq!(
        core.playback()
            .workspace_snapshot()
            .unwrap()
            .data
            .history
            .len(),
        2
    );
    let revision = core.playback().workspace_snapshot().unwrap().revision;
    core.playback().seek(2.5).unwrap();
    let saved = core
        .playback()
        .save_workspace_session(revision, "会话".into(), None)
        .unwrap();
    let id = saved.data.sessions[0].id.clone();
    assert_eq!(
        saved.data.sessions[0].library_queue.as_ref().unwrap().id,
        q.id
    );
    core.playback().jump_to_queue_index(2, None, false).unwrap();
    let cancelled = AtomicBool::new(true);
    assert!(
        core.playback()
            .restore_workspace_session(
                saved.revision,
                &id,
                false,
                &cancelled,
                &WorkspaceRestoreSources::default()
            )
            .is_err()
    );
    let restored = core
        .playback()
        .restore_workspace_session(
            saved.revision,
            &id,
            false,
            &AtomicBool::new(false),
            &WorkspaceRestoreSources::default(),
        )
        .unwrap();
    assert_eq!(restored.restored, 3);
    let state = core.playback().snapshot();
    assert_eq!(
        state.window.unwrap().queue.index,
        2,
        "source restore uses shared current cursor"
    );
    assert_eq!(state.clock.state, PlaybackTransportState::Paused);
    assert_eq!(state.clock.position, 2.5);
    assert_eq!(
        core.playback()
            .workspace_snapshot()
            .unwrap()
            .data
            .history
            .len(),
        2
    );
    core.shutdown().unwrap();
    drop(core);
    let core = AppCore::bootstrap(paths, None, false).unwrap();
    assert_eq!(
        core.playback().workspace_snapshot().unwrap().data.sessions[0].id,
        id
    );
    assert_eq!(store::read(core.db()).unwrap().data.history.len(), 2);
    core.shutdown().unwrap();
}

#[test]
fn failed_history_write_is_visible_and_retry_retains_the_same_attempt_once() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    core.db().write(|tx|{tx.execute_batch("CREATE TRIGGER fail_history BEFORE INSERT ON app_kv_domains WHEN NEW.domain='queue_workspace' BEGIN SELECT RAISE(ABORT,'history storage unavailable');END")?;Ok(())}).unwrap();
    let item=QueueInsertItem{track_id:"local".into(),snapshot_json:Some(serde_json::json!({"id":"local","source":"local","title":"Pending","artist":"Artist","album":"Album","duration":10.}).to_string())};
    core.playback()
        .load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "test", true)
        .unwrap();
    assert!(
        core.playback()
            .workspace_snapshot()
            .unwrap_err()
            .to_string()
            .contains("history storage unavailable")
    );
    assert_eq!(
        core.playback().snapshot().clock.state,
        PlaybackTransportState::Playing
    );
    assert!(core.prepare_shutdown().is_err());
    core.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER fail_history")?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        core.playback()
            .reload_workspace()
            .unwrap()
            .data
            .history
            .len(),
        1
    );
    core.playback().pause().unwrap();
    core.playback().play().unwrap();
    assert_eq!(
        core.playback()
            .workspace_snapshot()
            .unwrap()
            .data
            .history
            .len(),
        1
    );
    core.shutdown().unwrap();
}
