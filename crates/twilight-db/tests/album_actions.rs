use std::sync::{Arc, atomic::AtomicBool};
use twilight_db::{
    TwilightDb,
    album_actions::AlbumMembers,
    library::{TrackInput, get_browse_revision, upsert_tracks},
    music_search,
    personal::{ensure_default_favorites_playlist, get_playlist_items, list_playlists},
};

fn rev(db: &TwilightDb) -> i64 {
    get_browse_revision(db, "playlists").unwrap()
}
fn members(db: &TwilightDb, ids: impl Iterator<Item = String>) -> AlbumMembers {
    let version = music_search::page(db, "", 0, 1, None).unwrap();
    AlbumMembers {
        ids: Arc::from(ids.collect::<Vec<_>>()),
        library_revision: version.library_revision,
        versions: version.version_stamp,
        history_revision: None,
    }
}
#[test]
fn scoped_whole_query_partial_favorites_named_merge_conflicts_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("album.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    ensure_default_favorites_playlist(&db).unwrap();
    upsert_tracks(
        &db,
        &(0..402)
            .map(|i| TrackInput {
                id: format!("id-{i}"),
                title: format!("Track {i}"),
                album: "Night".into(),
                artist: "Artist".into(),
                source: "local".into(),
                file_path: format!("D:/music/{i}.flac"),
                duration: 100.,
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let no = AtomicBool::new(false);
    let yes = AtomicBool::new(true);
    let selected = members(&db, (0..31).rev().map(|n| format!("id-{}", n * 11)));
    let single = members(&db, selected.ids.iter().take(1).cloned());
    assert_eq!(
        single.toggle_favorites(&db, rev(&db), &no).unwrap(),
        (true, 1)
    );
    assert_eq!(selected.summarize(&db, &no).unwrap().all, Some(false));
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_album_fav BEFORE INSERT ON playlist_items WHEN NEW.track_id='id-308' BEGIN SELECT RAISE(ABORT,'fixture write error'); END")?;Ok(())}).unwrap();
    assert!(selected.toggle_favorites(&db, rev(&db), &no).is_err());
    let backing = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap()
        .id;
    assert_eq!(get_playlist_items(&db, &backing).unwrap().len(), 1);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_album_fav")?;
        Ok(())
    })
    .unwrap();
    let old = rev(&db);
    assert_eq!(
        selected.toggle_favorites(&db, old, &no).unwrap(),
        (true, 30)
    );
    assert!(selected.create_playlist(&db, "stale", old, &no).is_err());
    assert!(selected.toggle_favorites(&db, old, &no).is_err());
    assert_eq!(selected.summarize(&db, &no).unwrap().all, Some(true));
    assert_eq!(
        selected.toggle_favorites(&db, rev(&db), &no).unwrap(),
        (false, 31)
    );
    assert!(get_playlist_items(&db, &backing).unwrap().is_empty());
    assert!(
        selected
            .create_playlist(&db, "cancel", rev(&db), &yes)
            .is_err()
    );
    db.write(|tx|{tx.execute("INSERT INTO playlists(id,name,kind,description,is_favorites_backing,revision,created_at,updated_at) VALUES('aggregate','Night Set','aggregate','',0,1,1,1)",[])?; Ok(())}).unwrap();
    let (id, n) = single
        .create_playlist(&db, "Night Set", rev(&db), &no)
        .unwrap();
    assert_eq!(n, 1);
    assert_ne!(id, "aggregate");
    let first = get_playlist_items(&db, &id).unwrap()[0].entry_id.clone();
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_album_create BEFORE INSERT ON playlist_items WHEN NEW.track_id='id-308' BEGIN SELECT RAISE(ABORT,'fixture write error'); END")?;Ok(())}).unwrap();
    assert!(
        selected
            .create_playlist(&db, "Night Set", rev(&db), &no)
            .is_err()
    );
    assert_eq!(get_playlist_items(&db, &id).unwrap().len(), 1);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_album_create")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        selected
            .create_playlist(&db, "Night Set", rev(&db), &no)
            .unwrap(),
        (id.clone(), 30)
    );
    assert_eq!(
        selected
            .create_playlist(&db, "Night Set", rev(&db), &no)
            .unwrap()
            .1,
        0
    );
    // An all-liked preview of the first 200 tracks is not an all-liked 401-track album.
    let head = members(&db, (0..200).map(|n| format!("id-{n}")));
    let all = members(&db, (0..401).map(|n| format!("id-{n}")));
    assert_eq!(
        head.toggle_favorites(&db, rev(&db), &no).unwrap(),
        (true, 200)
    );
    assert_eq!(all.summarize(&db, &no).unwrap().all, None);
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    let entries = get_playlist_items(&db, &id).unwrap();
    assert_eq!(entries[0].entry_id, first);
    assert_eq!(
        entries.iter().map(|e| &e.track_id).collect::<Vec<_>>(),
        selected.ids.iter().collect::<Vec<_>>()
    );
    assert!(get_playlist_items(&db, "aggregate").unwrap().is_empty());
    assert_eq!(get_playlist_items(&db, &backing).unwrap().len(), 200);
    let mut invalid = selected;
    invalid.library_revision -= 1;
    assert!(
        invalid
            .create_playlist(&db, "invalid", rev(&db), &no)
            .is_err()
    );
}
