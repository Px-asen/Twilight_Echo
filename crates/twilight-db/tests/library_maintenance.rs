use twilight_db::identity::{
    DEFAULT_GENRE_SEPARATORS, normalize_genre_separators, split_genre_values,
    split_genre_values_with_separators,
};
use twilight_db::library::*;
use twilight_db::personal::{get_playlist_items, get_rating, save_queue_as_playlist, set_rating};
use twilight_db::queue::{QueueInsertItem, QueueOrder, create_library_queue, read_queue_page};
use twilight_db::{DbError, TwilightDb};

fn track(id: &str, genre: &str) -> TrackInput {
    TrackInput {
        id: id.into(),
        title: id.into(),
        file_path: format!("D:/music/{id}.wav"),
        source: "local".into(),
        genre: genre.into(),
        artist: "Artist".into(),
        album: "Album".into(),
        duration: 10.,
        ..Default::default()
    }
}

#[test]
fn configured_genres_match_original_splitting_exact_queries_and_cache_identity() {
    assert_eq!(
        split_genre_values("Rock，Jazz；Fusion、Electronic / Ambient;Pop,Indie"),
        [
            "Rock",
            "Jazz",
            "Fusion",
            "Electronic",
            "Ambient",
            "Pop",
            "Indie"
        ]
    );
    assert_eq!(
        split_genre_values("Alternative Rock / rock / ROCK"),
        ["Alternative Rock", "rock"]
    );
    assert_eq!(
        split_genre_values_with_separators("Rock|Jazz+Fusion", "|+"),
        ["Rock", "Jazz", "Fusion"]
    );
    assert_eq!(
        split_genre_values_with_separators("Rock/Jazz", "|+"),
        ["Rock/Jazz"]
    );
    assert_eq!(
        normalize_genre_separators("\t\n\r"),
        DEFAULT_GENRE_SEPARATORS
    );
    assert_eq!(normalize_genre_separators("||+\n"), "|+");
    assert_eq!(normalize_genre_separators(" "), " ");
    let many: String = (0x4e00..0x4e40)
        .map(|c| char::from_u32(c).unwrap())
        .collect();
    assert_eq!(normalize_genre_separators(&many).chars().count(), 32);
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[
            track("a", "Rock|Jazz"),
            track("b", "Rock/Jazz"),
            track("c", "Post-Rock"),
            track("d", ""),
            track("e", "rock/ROCK"),
        ],
    )
    .unwrap();
    let query = |value: &str, separators: &str| LibraryQuery {
        genre: Some(value.into()),
        genre_separators: Some(separators.into()),
        ..Default::default()
    };
    let a = query_window_snapshot(&db, &query("Rock", "|+")).unwrap();
    let b = query_window_snapshot(&db, &query("Rock", "")).unwrap();
    assert_eq!(a.total, 1);
    assert_eq!(b.total, 1);
    let mut reader = LibraryPagedReader::new(2);
    assert_eq!(reader.hydrate_page_cached(&db, &a, 0).unwrap()[0].id, "a");
    assert_eq!(reader.hydrate_page_cached(&db, &b, 0).unwrap()[0].id, "b");
    assert_eq!(
        query_window_snapshot(&db, &query("rock", ""))
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        query_window_snapshot(&db, &query("genre:jazz", ""))
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        query_window_snapshot(&db, &query("未知流派", ""))
            .unwrap()
            .total,
        1
    );
    let genres =
        browse_collections_with_genre_separators(&db, CollectionKind::Genres, None, 0, 100, "|+")
            .unwrap();
    for item in genres.items {
        let snapshot = query_window_snapshot(&db, &query(&item.name, "|+")).unwrap();
        assert_eq!(snapshot.total as i64, item.track_count, "{}", item.name);
        assert_eq!(item.key, item.name);
        assert_eq!(snapshot.total_duration, item.total_duration);
    }
}

#[test]
fn reset_is_atomic_revision_fenced_and_preserves_non_index_records() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let mut second = track("cue-b", "Jazz");
    second.file_path = "D:/music/cue-a.wav".into();
    let mut online = track("online", "Rock");
    online.source = "ncm".into();
    let revision = upsert_tracks(&db, &[track("cue-a", "Rock"), second, online]).unwrap();
    upsert_physical_files(
        &db,
        &[PhysicalFileInput {
            abs_path: "D:/music/cue-a.wav".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let entries = vec![
        QueueInsertItem {
            track_id: "cue-a".into(),
            snapshot_json: None
        };
        2
    ];
    let queue = create_library_queue(
        &db,
        None,
        &entries,
        QueueOrder::Original,
        None,
        Some(0),
        "test",
        None,
    )
    .unwrap();
    let playlist =
        save_queue_as_playlist(&db, &queue.id, queue.revision, "Preserved playlist").unwrap();
    let rating_target = twilight_db::personal::build_target_key("entity", "track", "cue-a");
    set_rating(&db, &rating_target, Some(7), "test").unwrap();
    db.write(|tx| { tx.execute_batch("INSERT INTO library_exclusions(path,reason,created_at) VALUES ('D:/excluded', 'user', 0); CREATE TRIGGER reject_reset BEFORE DELETE ON tracks BEGIN SELECT RAISE(ABORT, 'disk failure'); END;")?; Ok(()) }).unwrap();
    assert!(matches!(
        reset_local_library(&db, revision - 1),
        Err(DbError::StaleRevision { .. })
    ));
    assert!(reset_local_library(&db, revision).is_err());
    assert_eq!(
        query_window_snapshot(&db, &LibraryQuery::default())
            .unwrap()
            .total,
        3
    );
    assert_eq!(library_reset_epoch(&db).unwrap(), 0);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_reset;")?;
        Ok(())
    })
    .unwrap();
    let result = reset_local_library(&db, revision).unwrap();
    assert_eq!(result.removed_tracks, 2);
    assert_eq!(result.removed_files, 1);
    assert_eq!(result.revision, revision + 1);
    assert_eq!(result.reset_epoch, 1);
    assert_eq!(get_playlist_items(&db, &playlist).unwrap().len(), 1);
    assert_eq!(
        read_queue_page(&db, &queue.id, 0, 10).unwrap().items.len(),
        2
    );
    assert_eq!(get_rating(&db, &rating_target).unwrap(), Some(7));
    assert!(get_track_by_id(&db, "online").unwrap().is_some());
    db.read(|conn| {
        assert_eq!(
            conn.query_row::<i64, _, _>("SELECT count(*) FROM physical_files", [], |r| r.get(0))?,
            0
        );
        assert_eq!(
            conn.query_row::<i64, _, _>("SELECT count(*) FROM library_exclusions", [], |r| r
                .get(0))?,
            1
        );
        Ok(())
    })
    .unwrap();
    drop(db);
    let reopened = TwilightDb::open(path).unwrap();
    assert_eq!(library_reset_epoch(&reopened).unwrap(), 1);
    assert_eq!(
        query_window_snapshot(&reopened, &LibraryQuery::default())
            .unwrap()
            .total,
        1
    );
    assert_eq!(get_playlist_items(&reopened, &playlist).unwrap().len(), 1);
    assert_eq!(
        read_queue_page(&reopened, &queue.id, 0, 10)
            .unwrap()
            .items
            .len(),
        2
    );
}
