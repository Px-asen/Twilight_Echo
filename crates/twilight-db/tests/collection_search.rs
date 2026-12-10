use serde_json::json;
use std::{fs, sync::Arc};
use twilight_db::{
    TwilightDb,
    collection_search::{CollectionIndexCache, Kind},
    library::{TrackInput, TrackPatch, patch_track, upsert_tracks},
    playlist_migration::migrate_from_userdata,
};

#[test]
fn query_changes_reuse_memberships_until_the_catalog_changes() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &(0..32)
            .map(|i| TrackInput {
                id: format!("edge:{i}"),
                title: format!("Track {i}"),
                artist: "Guest".into(),
                album: "Cross Roots".into(),
                file_path: format!("D:/Folder{}/{i}.flac", i % 2),
                cover_ref: Some("cover://same".into()),
                track_number: Some(32 - i),
                source: "local".into(),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let cache = CollectionIndexCache::new(db.clone());
    let a = cache.page(Kind::Albums, "Cross", 0, 30, None).unwrap();
    let b = cache
        .page(Kind::Albums, "Guest Roots", 0, 30, None)
        .unwrap();
    assert_eq!(a.total, 1);
    assert!(Arc::ptr_eq(&a.items[0], &b.items[0]));
    assert_eq!(a.items[0].members.len(), 32);
    assert_eq!(a.items[0].members[0], "edge:31");
    patch_track(
        &db,
        "edge:0",
        &TrackPatch {
            album: Some("Moved".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let c = cache.page(Kind::Albums, "Cross", 0, 30, None).unwrap();
    assert!(c.revision > a.revision);
    assert!(!Arc::ptr_eq(&a.items[0], &c.items[0]));
    assert_eq!(c.items[0].members.len(), 31);
    assert!(
        twilight_db::collection_search::tracks(
            &db,
            &a,
            a.items[0].summary["id"].as_str().unwrap(),
            0,
            1
        )
        .is_err()
    );
}

#[test]
fn committed_ordinary_playlists_keep_document_order_and_occurrences() {
    let db = TwilightDb::open_in_memory().unwrap();
    let source = tempfile::tempdir().unwrap();
    let documents = [
        json!({"id":"z","name":"Blue Moon","createdAt":200,"trackIds":["a","a","b"]}),
        json!({"id":"agg","name":"Blue Aggregate","kind":"aggregate","trackIds":["c"]}),
        json!({"id":"a","name":"Blue Morning","createdAt":100,"trackIds":[]}),
    ];
    fs::write(
        source.path().join("playlists.json"),
        json!({"version":2,"revision":1,"data":documents}).to_string(),
    )
    .unwrap();
    migrate_from_userdata(&db, source.path()).unwrap();
    let cache = CollectionIndexCache::new(db);
    let first = cache.page(Kind::Playlists, "bLuE", 0, 1, None).unwrap();
    let next = cache.page(Kind::Playlists, "Blue", 1, 2, None).unwrap();
    assert_eq!(first.total, 2);
    assert_eq!(
        first.items[0].summary,
        json!({"id":"z","name":"Blue Moon","cover":null,"trackCount":3})
    );
    assert_eq!(next.items[0].summary["id"], "a");
    assert_eq!(
        cache
            .page(Kind::Playlists, "!!!", 0, 10, None)
            .unwrap()
            .total,
        0
    );
}
