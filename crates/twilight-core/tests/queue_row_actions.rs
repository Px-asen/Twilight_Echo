use twilight_core::playback::QueueEntryAction as Action;
use twilight_core::twilight_db::queue::{QueueInsertItem, read_queue_page};
use twilight_core::{AppCore, AppCorePaths, PlaybackOrderMode, PlaybackTransportState};

#[test]
fn duplicate_and_move_preserve_occurrences_current_position_and_revision_fences() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let items: Vec<_> = (0..3)
        .map(|i| QueueInsertItem {
            track_id: "same-id".into(),
            snapshot_json: Some(format!(
                r#"{{"title":"Version {i}","source":"test","duration":60}}"#
            )),
        })
        .collect();
    let initial = core
        .playback()
        .load_tracks(&items, 1, PlaybackOrderMode::Sequential, "test", false)
        .unwrap();
    let q = initial.window.unwrap().queue;
    let rows = read_queue_page(core.db(), &q.id, 0, 10).unwrap().items;
    let state = core
        .playback()
        .edit_queue_entry(
            &q.id,
            q.revision,
            &rows[0].entry_id,
            Action::Duplicate { next: true },
        )
        .unwrap();
    assert_eq!(state.clock.state, PlaybackTransportState::Paused);
    let after = state.window.unwrap().queue;
    let next = read_queue_page(core.db(), &q.id, 0, 10).unwrap().items;
    assert_eq!(
        next.iter()
            .map(|e| &e.entry_id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        4
    );
    assert_eq!(next[2].snapshot_json, rows[0].snapshot_json);
    assert_eq!(after.selected_entry_id, Some(rows[1].entry_id.clone()));
    for action in [Action::Play,Action::Remove] {
        assert!(core.playback().edit_queue_entry(&q.id,q.revision,&rows[0].entry_id,action).is_err(),"stale visible row must reject playback/removal");
    }
    assert!(
        core.playback()
            .edit_queue_entry(
                &q.id,
                q.revision,
                &rows[0].entry_id,
                Action::Duplicate { next: false }
            )
            .is_err()
    );
    assert!(
        core.playback()
            .edit_queue_entry(
                "different",
                after.revision,
                &rows[0].entry_id,
                Action::MoveBy(1)
            )
            .is_err()
    );
    let moved = core
        .playback()
        .edit_queue_entry(&q.id, after.revision, &rows[0].entry_id, Action::MoveBy(1))
        .unwrap();
    assert_eq!(
        moved.window.as_ref().unwrap().queue.selected_entry_id,
        Some(rows[1].entry_id.clone())
    );
    assert_eq!(
        read_queue_page(core.db(), &q.id, 0, 10).unwrap().items[1].entry_id,
        rows[0].entry_id
    );
    let q2 = moved.window.unwrap().queue;
    let tail = core
        .playback()
        .edit_queue_entry(
            &q.id,
            q2.revision,
            &rows[0].entry_id,
            Action::MoveBefore(None),
        )
        .unwrap();
    assert_eq!(
        read_queue_page(core.db(), &q.id, 0, 10).unwrap().items[3].entry_id,
        rows[0].entry_id
    );
    let revision = tail.window.unwrap().queue.revision;
    core.playback().undo_queue(&q.id, revision).unwrap();
    assert_eq!(
        read_queue_page(core.db(), &q.id, 0, 10).unwrap().items[1].entry_id,
        rows[0].entry_id
    );
    let revision=core.playback().snapshot().window.unwrap().queue.revision;
    core.playback().edit_queue_entry(&q.id,revision,&rows[0].entry_id,Action::Remove).unwrap();
    assert!(read_queue_page(core.db(),&q.id,0,10).unwrap().items.iter().all(|e|e.entry_id!=rows[0].entry_id));
    assert_eq!(core.playback().snapshot().window.unwrap().queue.selected_entry_id,Some(rows[1].entry_id.clone()));
    core.shutdown().unwrap();
}

#[test]
fn failed_queue_write_retains_the_current_order_and_can_retry() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let items = vec![QueueInsertItem {
        track_id: "one".into(),
        snapshot_json: Some(r#"{"source":"test","title":"One"}"#.into()),
    }];
    let q = core
        .playback()
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap()
        .window
        .unwrap()
        .queue;
    let row = read_queue_page(core.db(), &q.id, 0, 1)
        .unwrap()
        .items
        .remove(0);
    core.db().write(|tx| {tx.execute_batch("CREATE TRIGGER reject_row_insert BEFORE INSERT ON queue_entries BEGIN SELECT RAISE(ABORT,'read only'); END")?;Ok(())}).unwrap();
    assert!(
        core.playback()
            .edit_queue_entry(
                &q.id,
                q.revision,
                &row.entry_id,
                Action::Duplicate { next: false }
            )
            .is_err()
    );
    assert_eq!(core.playback().snapshot().window.unwrap().queue, q);
    core.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER reject_row_insert")?;
            Ok(())
        })
        .unwrap();
    let done = core
        .playback()
        .edit_queue_entry(
            &q.id,
            q.revision,
            &row.entry_id,
            Action::Duplicate { next: false },
        )
        .unwrap();
    assert_eq!(done.window.unwrap().queue.total, 2);
    core.shutdown().unwrap();
}

#[test]
fn clicked_streaming_occurrence_is_added_atomically_with_snapshot_and_membership() {
    use twilight_core::twilight_db::{personal, queue_playlist};
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let items:Vec<_>=(0..3).map(|i|QueueInsertItem{track_id:format!("qq:{i}"),snapshot_json:Some(format!(r#"{{"source":"qq","title":"Version {i}","artist":"Chosen artist","providerTrackId":"{i}","cueRange":{{"start":3}}}}"#))}).collect();
    let q = core
        .playback()
        .load_tracks(&items, 1, PlaybackOrderMode::Sequential, "test", false)
        .unwrap()
        .window
        .unwrap()
        .queue;
    let rows = read_queue_page(core.db(), &q.id, 0, 10).unwrap().items;
    let clicked = &rows[2];
    core.db().write(|tx|{tx.execute_batch("CREATE TRIGGER fail_playlist BEFORE INSERT ON playlist_items BEGIN SELECT RAISE(ABORT,'disk full'); END")?;Ok(())}).unwrap();
    assert!(
        queue_playlist::append(
            core.db(),
            &q.id,
            q.revision,
            &clicked.entry_id,
            None,
            "Remote Mix"
        )
        .is_err()
    );
    assert!(
        personal::list_playlists(core.db())
            .unwrap()
            .iter()
            .all(|p| p.name != "Remote Mix"),
        "failed add left an empty created playlist"
    );
    core.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER fail_playlist")?;
            Ok(())
        })
        .unwrap();
    let (playlist, added) = queue_playlist::append(
        core.db(),
        &q.id,
        q.revision,
        &clicked.entry_id,
        None,
        "Remote Mix",
    )
    .unwrap();
    assert_eq!(added, 1);
    let member = personal::get_playlist_items(core.db(), &playlist)
        .unwrap()
        .remove(0);
    assert_eq!(member.track_id, "qq:2");
    assert_ne!(member.entry_id, clicked.entry_id);
    let snapshot: serde_json::Value =
        serde_json::from_str(member.snapshot_json.as_deref().unwrap()).unwrap();
    assert_eq!(snapshot["cueRange"]["start"], 3);
    assert_eq!(snapshot["providerTrackId"], "2");
    assert_eq!(snapshot["queueEntryId"], clicked.entry_id);
    assert_eq!(
        queue_playlist::append(
            core.db(),
            &q.id,
            q.revision,
            &clicked.entry_id,
            Some(&playlist),
            ""
        )
        .unwrap()
        .1,
        0
    );
    assert_eq!(
        personal::get_playlist_items(core.db(), &playlist)
            .unwrap()
            .len(),
        1
    );
    let captured = core.playback().snapshot().window.unwrap().queue;
    assert_eq!(captured.selected_entry_id, Some(rows[1].entry_id.clone()));
    core.playback()
        .edit_queue_entry(
            &q.id,
            q.revision,
            &rows[0].entry_id,
            Action::Duplicate { next: false },
        )
        .unwrap();
    assert!(
        queue_playlist::append(
            core.db(),
            &q.id,
            q.revision,
            &rows[0].entry_id,
            Some(&playlist),
            ""
        )
        .is_err()
    );
    assert_eq!(
        personal::get_playlist_items(core.db(), &playlist)
            .unwrap()
            .len(),
        1
    );
    core.shutdown().unwrap();
    let reopened = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    assert_eq!(
        personal::get_playlist_items(reopened.db(), &playlist).unwrap()[0].track_id,
        "qq:2"
    );
    reopened.shutdown().unwrap();
}

#[test]
fn default_playlist_updates_authoritative_preferences_and_retains_cue_metadata() {
    use twilight_core::twilight_db::{
        self as db, library, music_preferences, personal, queue_playlist,
    };
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    library::upsert_tracks(
        core.db(),
        &[library::TrackInput {
            id: "cue-row".into(),
            source: "local".into(),
            file_path: "C:/Music/Album.flac".into(),
            title: "Cue selected".into(),
            cue_start_sec: Some(42.),
            cue_end_sec: Some(88.),
            ..Default::default()
        }],
    )
    .unwrap();
    let ext = serde_json::json!({"ncmSongId":321,"customAlbumVersion":"deluxe"}).to_string();
    core.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO track_ext(track_id,source_payload_json) VALUES(?1,?2)",
                rusqlite::params!["cue-row", ext],
            )?;
            Ok(())
        })
        .unwrap();
    music_preferences::set_track_preference(
        core.db(),
        "cue-row",
        personal::PreferenceState::Ban,
        1,
    )
    .unwrap();
    let q = core
        .playback()
        .load_tracks(
            &[QueueInsertItem {
                track_id: "cue-row".into(),
                snapshot_json: None,
            }],
            0,
            PlaybackOrderMode::Sequential,
            "test",
            false,
        )
        .unwrap()
        .window
        .unwrap()
        .queue;
    let row = read_queue_page(core.db(), &q.id, 0, 1)
        .unwrap()
        .items
        .remove(0);
    let original = core
        .db()
        .read(|c| queue_playlist::snapshot(c, &row))
        .unwrap();
    assert_eq!(original["cueRange"]["startSeconds"], 42.);
    assert_eq!(original["ncmSongId"], 321);
    assert_eq!(original["customAlbumVersion"], "deluxe");
    assert_eq!(original["queueEntryId"], row.entry_id);
    let favorites = personal::list_playlists(core.db())
        .unwrap()
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap();
    queue_playlist::append(
        core.db(),
        &q.id,
        q.revision,
        &row.entry_id,
        Some(&favorites.id),
        "",
    )
    .unwrap();
    assert!(core.playback().current_favorite().unwrap());
    assert_eq!(
        db::music_search::favorite_states(core.db(), &[original.clone()]).unwrap(),
        vec![true]
    );
    assert_eq!(
        music_preferences::get_track_preference(core.db(), "cue-row").unwrap(),
        personal::PreferenceState::Favorite
    );
    let saved = personal::get_playlist_items(core.db(), &favorites.id).unwrap();
    let payload: serde_json::Value =
        serde_json::from_str(saved[0].snapshot_json.as_deref().unwrap()).unwrap();
    assert_eq!(payload["cueRange"], original["cueRange"]);
    // An existing backing occurrence hidden by a later recording ban can be re-added.
    core.db().write(|tx|{tx.execute("UPDATE personal_preference_values SET state='ban',revision=revision+1 WHERE target_key LIKE '%recording%'",[])?;Ok(())}).unwrap();
    assert!(
        !queue_playlist::destinations(core.db(), "cue-row")
            .unwrap()
            .into_iter()
            .find(|p| p.id == favorites.id)
            .unwrap()
            .contains
    );
    queue_playlist::append(
        core.db(),
        &q.id,
        q.revision,
        &row.entry_id,
        Some(&favorites.id),
        "",
    )
    .unwrap();
    assert_eq!(
        db::music_search::favorite_states(core.db(), &[original.clone()]).unwrap(),
        vec![true]
    );
    assert_eq!(
        personal::get_playlist_items(core.db(), &favorites.id)
            .unwrap()
            .len(),
        1
    );
    let names_before = queue_playlist::destinations(core.db(), "cue-row")
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect::<Vec<_>>();
    let (new_id, _) =
        queue_playlist::append(core.db(), &q.id, q.revision, &row.entry_id, None, "Second")
            .unwrap();
    assert_eq!(
        queue_playlist::append(core.db(), &q.id, q.revision, &row.entry_id, None, "Second")
            .unwrap(),
        (new_id.clone(), 0)
    );
    let names_after = queue_playlist::destinations(core.db(), "cue-row")
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect::<Vec<_>>();
    assert_eq!(&names_after[..names_before.len()], names_before);
    assert_eq!(names_after.last(), Some(&new_id));
    let mut reversed = names_after.clone();
    reversed.reverse();
    db::playlist_order::reorder(core.db(), &names_after, &reversed, 100).unwrap();
    assert_eq!(
        queue_playlist::destinations(core.db(), "cue-row")
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        reversed
    );
    core.shutdown().unwrap();
}
