use std::sync::atomic::AtomicBool;
use twilight_db::{
    TwilightDb,
    library::{TrackInput, TrackPatch, patch_track, upsert_tracks},
    music_search,
    personal::upsert_app_kv_domain,
};
#[test]
fn search_pages_respect_preferences_bans_and_changed_version_or_library_snapshots() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(root.path().join("library.sqlite")).unwrap();
    let tracks = (0..1207)
        .map(|i| TrackInput {
            id: format!("track-{i}"),
            source: "local".into(),
            title: format!("Moon {i}"),
            artist: "Artist".into(),
            album: "Album".into(),
            file_path: format!("D:/Music/{i}.flac"),
            codec: "flac".into(),
            is_lossless: true,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(&db, &tracks).unwrap();
    let preference = serde_json::json!({"tracks:versions:one":{"id":"one","label":"test","sources":["[\"local\",\"d:/music/1001.flac\",null,null]"],"preferredSource":"[\"local\",\"d:/music/1001.flac\",null,null]"}});
    upsert_app_kv_domain(&db, "core:versions", 7, &preference.to_string()).unwrap();
    let first = music_search::page(&db, "Moon", 0, 20, None).unwrap();
    assert_eq!(first.items[0].0.id, "track-1001");
    assert_eq!(first.total, 1207);
    assert!(first.has_more);
    let tail = music_search::page(&db, "Moon", 1200, 20, None).unwrap();
    assert_eq!(tail.items.len(), 7);
    assert!(!tail.has_more);
    assert!(music_search::page(&db, "Moon", 0, 20, Some(&AtomicBool::new(true))).is_err());
    music_search::confirm(&db, first.library_revision, &first.version_stamp).unwrap();
    // A migration can retain a revision number; changed payload must still invalidate the result.
    upsert_app_kv_domain(&db, "core:versions", 7, "{}").unwrap();
    assert!(music_search::confirm(&db, first.library_revision, &first.version_stamp).is_err());
    let second = music_search::page(&db, "Moon", 0, 20, None).unwrap();
    patch_track(
        &db,
        "track-1",
        &TrackPatch {
            title: Some("New title".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(music_search::confirm(&db, second.library_revision, &second.version_stamp).is_err());
}

#[test]
fn hundred_thousand_track_search_keeps_totals_and_tail_pages() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(root.path().join("large.sqlite")).unwrap();
    let tracks = (0..100_000)
        .map(|i| TrackInput {
            id: format!("large-{i:06}"),
            source: "local".into(),
            title: format!("Scale {i:06}"),
            artist: "Artist".into(),
            album: "Album".into(),
            file_path: format!("D:/Scale/{i}.flac"),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(&db, &tracks).unwrap();
    let first_start = std::time::Instant::now();
    let first = music_search::page(&db, "Scale", 0, 20, None).unwrap();
    let first_ms = first_start.elapsed().as_millis();
    assert_eq!(first.total, 100_000);
    assert_eq!(first.items[0].0.id, "large-000000");
    assert!(first.has_more);
    let tail_start = std::time::Instant::now();
    let tail = music_search::page(&db, "Scale", 99_980, 20, None).unwrap();
    let tail_ms = tail_start.elapsed().as_millis();
    assert_eq!(tail.total, 100_000);
    assert_eq!(tail.items.len(), 20);
    assert_eq!(tail.items.last().unwrap().0.id, "large-099999");
    assert!(!tail.has_more);
    println!("100000 tracks: first page {first_ms} ms, tail page {tail_ms} ms");
}

#[test]
fn favorites_keep_source_snapshots_identity_deduplication_and_atomic_failure() {
    use serde_json::json;
    use twilight_db::personal::{
        ensure_default_favorites_playlist, get_playlist_items, list_playlists,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("favorites.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    ensure_default_favorites_playlist(&db).unwrap();
    let page = music_search::page(&db, "", 0, 30, None).unwrap();
    let cancel = AtomicBool::new(false);
    let one = json!({"id":"qq:1","source":"qq","title":"Same","artist":"Artist","album":"Studio","duration":100,"filePath":""});
    let same = json!({"id":"other:1","source":"other","title":"Same","artist":"Artist","album":"Studio","duration":105,"filePath":""});
    let distinct = json!({"id":"qq:2","source":"qq","title":"Same","artist":"Artist","album":"Studio","duration":100,"filePath":""});
    let set = |tracks: &[serde_json::Value], fav| {
        music_search::set_favorites(
            &db,
            tracks,
            page.library_revision,
            &page.version_stamp,
            fav,
            &cancel,
        )
    };
    set(std::slice::from_ref(&one), true).unwrap();
    set(std::slice::from_ref(&same), true).unwrap();
    let favorites = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap();
    assert_eq!(favorites.item_count, 1);
    assert_eq!(
        music_search::favorite_states(&db, &[one.clone(), same.clone(), distinct.clone()]).unwrap(),
        vec![true, true, false]
    );
    set(std::slice::from_ref(&distinct), true).unwrap();
    let rows = get_playlist_items(&db, &favorites.id).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(rows[0].snapshot_json.as_ref().unwrap()).unwrap(),
        one
    );
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_favorite BEFORE DELETE ON playlist_items BEGIN SELECT RAISE(ABORT,'test failure'); END;")?;Ok(())}).unwrap();
    assert!(set(std::slice::from_ref(&one), false).is_err());
    assert_eq!(get_playlist_items(&db, &favorites.id).unwrap().len(), 2);
    assert_eq!(
        music_search::favorite_states(&db, std::slice::from_ref(&one)).unwrap(),
        vec![true]
    );
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_favorite")?;
        Ok(())
    })
    .unwrap();
    set(std::slice::from_ref(&one), false).unwrap();
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(
        music_search::favorite_states(&db, &[one, distinct]).unwrap(),
        vec![false, true]
    );
    assert_eq!(get_playlist_items(&db, &favorites.id).unwrap().len(), 1);
}

#[test]
fn favorite_batch_keeps_explicit_opt_out_and_rejects_colliding_track_id() {
    use serde_json::json;
    use twilight_db::personal::{
        ensure_default_favorites_playlist, get_playlist_items, list_playlists,
    };
    let db = TwilightDb::open_in_memory().unwrap();
    ensure_default_favorites_playlist(&db).unwrap();
    let stamp = music_search::page(&db, "", 0, 1, None).unwrap();
    let stop = AtomicBool::new(false);
    let one = json!({"id":"qa:1","source":"qa","title":"Track","artist":"Echo","duration":100});
    let two = json!({"id":"qb:2","source":"qb","title":"Track","artist":"Echo","duration":100});
    let other = json!({"id":"qc:3","source":"qc","title":"Third","artist":"Echo","duration":100});
    let collision =
        json!({"id":"qa:1","source":"qd","title":"Elsewhere","artist":"Other","duration":222});
    let set = |tracks: &[serde_json::Value], enabled| {
        music_search::set_favorites(
            &db,
            tracks,
            stamp.library_revision,
            &stamp.version_stamp,
            enabled,
            &stop,
        )
    };
    let list = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap()
        .id;
    set(std::slice::from_ref(&two), true).unwrap();
    set(std::slice::from_ref(&two), false).unwrap();
    set(std::slice::from_ref(&one), true).unwrap();
    assert_eq!(
        music_search::favorite_states(&db, &[one.clone(), two.clone()]).unwrap(),
        vec![true, false]
    );
    set(std::slice::from_ref(&two), true).unwrap();
    let rows = get_playlist_items(&db, &list).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        set(&[other, collision], true)
            .unwrap_err()
            .to_string()
            .contains("相同 ID")
    );
    assert_eq!(get_playlist_items(&db, &list).unwrap().len(), 2);
    set(std::slice::from_ref(&two), false).unwrap();
    assert!(get_playlist_items(&db, &list).unwrap().is_empty());
}

#[test]
fn a_forty_thousand_source_version_is_shared_across_result_pages() {
    use twilight_db::{
        logical_tracks::{RecordingVersion, Versions},
        playlist_migration::source_key,
    };
    let track = |i: usize| serde_json::json!({"id":format!("local:{i}"),"source":"local","filePath":format!("D:/Music/{i}.flac")});
    let source = |i| source_key(&track(i)).unwrap();
    let versions = Versions::new(vec![RecordingVersion {
        id: "one master".into(),
        sources: (0..40_000).map(source).collect(),
        preferred_source: Some(source(39_999)),
    }]);
    let second_page = versions.clone();
    let master = versions.version(&track(0)).unwrap().unwrap();
    assert_eq!(master.sources.len(), 40_000);
    assert!(std::ptr::eq(
        master,
        second_page.version(&track(39_999)).unwrap().unwrap()
    ));
    assert!(second_page.preferred(&track(39_999)).unwrap());
    assert!(!second_page.preferred(&track(0)).unwrap());
    assert_eq!(
        versions.preferred_keys().collect::<Vec<_>>(),
        [source(39_999)]
    );
}

#[test]
fn playing_favorite_stamp_detects_replaced_version_payload_at_the_same_revision() {
    let db = TwilightDb::open_in_memory().unwrap();
    let initial = music_search::favorite_stamp(&db, None).unwrap();
    upsert_app_kv_domain(&db, "core:versions", 7, "{}").unwrap();
    let first = music_search::favorite_stamp(&db, Some(&initial)).unwrap();
    assert_ne!(first, initial);
    assert_eq!(music_search::favorite_stamp(&db, Some(&first)).unwrap(), first);
    upsert_app_kv_domain(&db, "core:versions", 7, r#"{"retained":true}"#).unwrap();
    let replaced = music_search::favorite_stamp(&db, Some(&first)).unwrap();
    assert_ne!(replaced, first);
    assert_eq!(music_search::favorite_stamp(&db, Some(&replaced)).unwrap(), replaced);
}
