use twilight_db::{TwilightDb, library::*, personal::*};

#[test]
fn context_playlist_append_preserves_identity_rebases_and_rolls_back() {
    let db = TwilightDb::open_in_memory().unwrap();
    let input = (0..605)
        .map(|index| TrackInput {
            id: format!("track-{index:04}"),
            title: format!("Track {index}"),
            artist: "Artist".into(),
            album: "Album".into(),
            source: "local".into(),
            file_path: format!("D:/music/{index}.flac"),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(&db, &input).unwrap();
    let view = query_window_snapshot(&db, &LibraryQuery::default()).unwrap();
    let tracks =
        capture_selection_tracks(&db, &view, vec![SelectionRange { start: 0, end: 605 }]).unwrap();
    let (id, count) =
        append_tracks_to_manual_playlist(&db, None, "  夜间   音乐  ", &tracks[..2]).unwrap();
    assert_eq!(count, 2);
    let original = get_playlist_items(&db, &id).unwrap();
    db.write(|tx|{tx.execute("UPDATE playlists SET name='Renamed',description='keep description',cover_ref='cover://user',revision=revision+1 WHERE id=?1",[&id])?;Ok(())}).unwrap();
    append_tracks_to_manual_playlist(&db, Some(&id), "ignored", &tracks[604..]).unwrap();
    let (_, count) = append_tracks_to_manual_playlist(&db, Some(&id), "", &tracks).unwrap();
    assert_eq!(count, 602);
    let items = get_playlist_items(&db, &id).unwrap();
    assert_eq!(items.len(), 605);
    assert_eq!(items[0].entry_id, original[0].entry_id);
    assert_eq!(items[1].entry_id, original[1].entry_id);
    assert_eq!(items[2].track_id, "track-0604");
    assert_eq!(items[3].track_id, "track-0002");
    let metadata = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|playlist| playlist.id == id)
        .unwrap();
    assert_eq!(metadata.name, "Renamed");
    assert_eq!(metadata.description, "keep description");
    assert_eq!(metadata.cover_ref.as_deref(), Some("cover://user"));
    assert_eq!(
        append_tracks_to_manual_playlist(&db, Some(&id), "", &tracks)
            .unwrap()
            .1,
        0
    );
    assert_eq!(get_playlist_items(&db, &id).unwrap(), items);
    upsert_playlist(
        &db,
        "aggregate",
        "Same",
        "aggregate",
        "",
        None,
        false,
        Some("{}"),
        None,
        &[],
    )
    .unwrap();
    let (manual, _) = append_tracks_to_manual_playlist(&db, None, "Same", &[]).unwrap();
    assert_ne!(manual, "aggregate");
    assert_eq!(
        append_tracks_to_manual_playlist(&db, None, "Same", &tracks[..1])
            .unwrap()
            .0,
        manual
    );
    assert!(append_tracks_to_manual_playlist(&db, Some("aggregate"), "", &tracks).is_err());
    assert!(append_tracks_to_manual_playlist(&db, Some("deleted"), "", &tracks).is_err());
    assert!(append_tracks_to_manual_playlist(&db, None, &"😀".repeat(41), &[]).is_err());

    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_playlist_context BEFORE INSERT ON playlist_items WHEN NEW.track_id='track-0501' BEGIN SELECT RAISE(ABORT,'injected playlist failure'); END")?;Ok(())}).unwrap();
    assert!(append_tracks_to_manual_playlist(&db, None, "Rollback", &tracks).is_err());
    assert!(
        list_playlists(&db)
            .unwrap()
            .iter()
            .all(|playlist| playlist.name != "Rollback")
    );
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_playlist_context")?;
        Ok(())
    })
    .unwrap();
    let retry = append_tracks_to_manual_playlist(&db, None, "Rollback", &tracks).unwrap();
    assert_eq!(retry.1, 605);
    upsert_tracks(&db, &[input[500].clone()]).unwrap();
    assert!(append_tracks_to_manual_playlist(&db, None, "Stale", &tracks).is_err());
    assert!(
        list_playlists(&db)
            .unwrap()
            .iter()
            .all(|playlist| playlist.name != "Stale")
    );
    let cancelled = std::sync::atomic::AtomicBool::new(true);
    assert!(
        append_tracks_to_manual_playlist_cancellable(&db, None, "Cancelled", &[], Some(&cancelled))
            .is_err()
    );
    assert!(
        list_playlists(&db)
            .unwrap()
            .iter()
            .all(|playlist| playlist.name != "Cancelled")
    );
}
#[test]
fn playlist_removal_rebases_preserves_other_occurrences_and_rolls_back() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &(0..3)
            .map(|i| TrackInput {
                id: format!("t{i}"),
                source: "local".into(),
                file_path: format!("D:/{i}.flac"),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let tracks = (0..3)
        .map(|i| get_track_by_id(&db, &format!("t{i}")).unwrap().unwrap())
        .collect::<Vec<_>>();
    let (id, _) = append_tracks_to_manual_playlist(&db, None, "Remove", &tracks).unwrap();
    let old = get_playlist_items(&db, &id).unwrap();
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_remove BEFORE DELETE ON playlist_items WHEN OLD.track_id='t1' BEGIN SELECT RAISE(ABORT,'injected removal failure'); END;")?;Ok(())}).unwrap();
    assert!(remove_tracks_from_manual_playlist(&db, &id, &tracks[..2]).is_err());
    assert_eq!(get_playlist_items(&db, &id).unwrap(), old);
    db.write(|tx| {
        tx.execute_batch(
            "DROP TRIGGER fail_remove; UPDATE playlists SET name='并发重命名',revision=revision+1;",
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        remove_tracks_from_manual_playlist(&db, &id, &tracks[..2]).unwrap(),
        2
    );
    let retained = get_playlist_items(&db, &id).unwrap();
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].position, 0);
    assert_eq!(retained[0].entry_id, old[2].entry_id);
    assert_eq!(list_playlists(&db).unwrap()[0].name, "并发重命名");
    assert_eq!(
        query_window_snapshot(&db, &Default::default())
            .unwrap()
            .total,
        3
    );
}
