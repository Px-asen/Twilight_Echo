use twilight_db::{
    DbError, TwilightDb,
    library::{self, TrackInput},
    queue,
};
#[test]
fn home_queue_uses_exact_source_and_disc_track_natural_order_rejects_stale_or_unknown() {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut tracks = Vec::new();
    for (id, name, disc, num, album) in [
        ("a", "take10.wav", 1, 1, "A"),
        ("b", "take2.wav", 1, 1, "A"),
        ("c", "ending.wav", 2, 1, "A"),
        ("d", "opening.wav", 1, 0, "A"),
        ("e", "take2.wav", 1, 1, "B"),
    ] {
        tracks.push(TrackInput {
            id: id.into(),
            source: "local".into(),
            file_path: format!("D:/fixture/{album}/{name}"),

            title: "Homonym".into(),
            album: album.into(),
            artist: "Artist".into(),
            disc_number: Some(disc),
            track_number: Some(num),
            ..Default::default()
        });
    }
    library::upsert_tracks(&db, &tracks).unwrap();
    let rev = library::get_browse_revision(&db, "library").unwrap();
    let key = library::get_track_by_id(&db, "a")
        .unwrap()
        .unwrap()
        .album_key;
    let page = |id: &str| {
        queue::read_queue_page(&db, id, 0, 99)
            .unwrap()
            .items
            .into_iter()
            .map(|e| e.track_id)
            .collect::<Vec<_>>()
    };
    let all = queue::create_home_shelf_queue(&db, rev, None, Some("b"), queue::QueuePlayMode::Loop)
        .unwrap();
    assert_eq!(page(&all.id), ["a", "b", "c", "d", "e"]);
    assert_eq!(all.index, 1);
    assert_eq!(all.play_mode, Some(queue::QueuePlayMode::Loop));
    let album =
        queue::create_home_shelf_queue(&db, rev, Some(&key), None, queue::QueuePlayMode::RepeatOne)
            .unwrap();
    assert_eq!(page(&album.id), ["d", "b", "a", "c"]);
    assert_eq!(album.index, 0);
    assert!(
        queue::create_home_shelf_queue(
            &db,
            rev,
            Some(&key),
            Some("e"),
            queue::QueuePlayMode::Sequential
        )
        .is_err()
    );
    library::remove_tracks(&db, &["b".into()]).unwrap();
    assert!(matches!(
        queue::create_home_shelf_queue(&db, rev, None, Some("b"), queue::QueuePlayMode::Loop),
        Err(DbError::StaleRevision { .. })
    ));
}
