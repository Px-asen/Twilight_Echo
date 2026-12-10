use serde_json::json;
use twilight_db::personal_backup::codec::contract;
#[test]
fn original_validators_merge_and_preview_run_in_the_native_realm() {
    let b = json!({"format":"twilight-personal-data","version":2,"createdAt":"2026-10-01T10:00:00Z","data":{"bookmarks":{"schemaVersion":1,"longTrackResumeSeconds":1200,"bookmarks":[]}}});
    assert_eq!(contract("validate", &b).unwrap(), true);
    let mut bad = b.clone();
    bad["data"]["bookmarks"]["bookmarks"] = json!([{"id":"x","positionSeconds":-1}]);
    assert!(contract("validate", &bad).is_err());
    let mut coll = b.clone();
    coll["data"]["playlists"] =
        json!([{"id":"p","name":"favorites","isDefault":true,"trackIds":["x"]}]);
    assert!(contract("validate", &coll).is_err());
    let p = contract(
        "preview",
        &json!({"backup":b,"current":{},"options":{"domains":["bookmarks"],"mappings":[]}}),
    )
    .unwrap();
    assert_eq!(p["rows"][0]["incoming"], 0);
}
#[test]
fn empty_profile_produces_a_source_accepted_v2_including_real_music_records() {
    use twilight_db::{TwilightDb, personal_backup as b};
    let db = TwilightDb::open_in_memory().unwrap();
    let data = b::export(
        &db,
        &b::DOMAINS.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        &Default::default(),
        "2026-10-01T00:00:00Z",
    )
    .unwrap();
    assert_eq!(data["version"], 2);
    assert_eq!(data["data"]["music"]["version"], 1);
    assert_eq!(contract("validate", &data).unwrap(), true);
}
#[test]
fn source_music_restores_to_live_native_owners_and_replays_once() {
    use twilight_db::{
        TwilightDb, music_preferences as pref, music_ratings, music_tags as tags,
        personal_backup as b,
    };
    let db = TwilightDb::open_in_memory().unwrap();
    let v: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/personal/electron-v2.json")).unwrap();
    let opts = b::Options::initial(&v);
    let p = b::preview(&db, &v, &Default::default(), &opts).unwrap();
    assert!(!p.conflict);
    let id = uuid::Uuid::new_v4().to_string();
    for _ in 0..2 {
        b::apply(
            &db,
            &id,
            &v,
            &Default::default(),
            &opts,
            p.receipt.as_deref(),
            &[],
        )
        .unwrap();
    }
    let s = music_ratings::RecordingSelection::read(&db, "local", "fixture-song", 0, None).unwrap();
    let detail = s.detail.as_ref().unwrap();
    assert_eq!(detail.value.as_ref().unwrap().steps, Some(7));
    assert_eq!(
        pref::recording_preference(&db, &s)
            .unwrap()
            .0
            .value
            .unwrap()
            .state,
        twilight_db::PreferenceState::Ban
    );
    assert_eq!(
        tags::snapshot_for_recording(&db, &s, &Default::default(), None)
            .unwrap()
            .assigned
            .items[0]
            .name,
        "After dark"
    );
    assert_eq!(
        music_ratings::recording_history(&db, &detail.entity_id, None, 0, 10)
            .unwrap()
            .total,
        1
    );
    let re = b::export(
        &db,
        &opts.domains,
        &Default::default(),
        "2026-11-25T00:00:00Z",
    )
    .unwrap();
    assert_eq!(contract("validate", &re).unwrap(), true);
}

#[test]
fn historical_rights_are_bound_to_exact_snapshot_and_revision() {
    use twilight_db::{TwilightDb, personal_backup::provenance};
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{tx.execute_batch(r#"INSERT INTO metadata_legacy_documents VALUES('editor','published',1,7,1,0,'{}',0);
 INSERT INTO metadata_legacy_albums VALUES('editor','a','{"title":"Rain","description":"Program notes","descriptionSource":{"method":"platform","name":"Import"}}','bound');
 INSERT INTO metadata_legacy_history(plugin_id,revision,bindings,payload) VALUES('editor',4,'{}','{"albums":{"a":{"title":"Rain","description":"Earlier notes","descriptionSource":{"method":"platform"}}}}');
 "#)?;Ok(())}).unwrap();
    let list = || provenance(&db, "editor", "provenance.list", json!({})).unwrap();
    let page = list();
    assert_eq!(page["total"], 2);
    let request = json!({"albumId":"a","snapshotRevision":-1,"description":"Program notes","expectedRevision":7,"disposition":"manual"});
    let read = provenance(
        &db,
        "editor",
        "provenance.read",
        json!({"albumId":"a","snapshotRevision":-1}),
    )
    .unwrap();
    assert_eq!(read["item"]["truncated"], false);
    let r = provenance(&db, "editor", "provenance.review", request.clone()).unwrap();
    assert_eq!(r["revision"], 8);
    assert_eq!(r["total"], 1);
    assert!(provenance(&db, "editor", "provenance.review", request).is_err());
    let r=provenance(&db,"editor","provenance.review",json!({"albumId":"a","snapshotRevision":4,"description":"Earlier notes","expectedRevision":8,"disposition":"excluded"})).unwrap();
    assert_eq!(r["total"], 0);
    let r = provenance(
        &db,
        "editor",
        "provenance.list",
        json!({"includeReviewed":true}),
    )
    .unwrap();
    let a = r["items"].as_array().unwrap();
    assert!(
        a.iter()
            .any(|i| i["snapshotRevision"] == -1 && i["disposition"] == "manual")
    );
    assert!(
        a.iter()
            .any(|i| i["snapshotRevision"] == 4 && i["disposition"] == "excluded")
    );
}

#[test]
fn source_favorite_reaches_the_existing_native_default_list_and_track_preference() {
    use twilight_db::{
        PreferenceState, TwilightDb, music_preferences as pref, personal_backup as b,
    };
    let db = TwilightDb::open_in_memory().unwrap();
    twilight_db::personal::ensure_default_favorites_playlist(&db).unwrap();
    let v: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/personal/electron-favorite-v2.json")).unwrap();
    let o = b::Options::initial(&v);
    let p = b::preview(&db, &v, &Default::default(), &o).unwrap();
    b::apply(
        &db,
        &uuid::Uuid::new_v4().to_string(),
        &v,
        &Default::default(),
        &o,
        p.receipt.as_deref(),
        &[],
    )
    .unwrap();
    let local=db.read(|c|Ok(c.query_row("SELECT count(*),sum(i.track_id='fixture-song') FROM playlists p JOIN playlist_items i ON i.playlist_id=p.id WHERE p.is_favorites_backing=1",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?)))?)).unwrap();
    assert_eq!(local, (1, 1));
    assert!(
        twilight_db::library::get_track_by_id(&db, "fixture-song")
            .unwrap()
            .unwrap()
            .is_favorite
    );
    assert_eq!(
        pref::get_track_preference(&db, "fixture-song").unwrap(),
        PreferenceState::Favorite
    );
}

#[test]
fn old_favorite_members_restore_to_the_modern_recording_authority() {
    use twilight_db::{
        PreferenceState, TwilightDb, music_preferences as pref, personal_backup as b,
    };
    let db = TwilightDb::open_in_memory().unwrap();
    let v2: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/personal/electron-v2.json")).unwrap();
    let v = json!({"format":"twilight-personal-data","version":1,"createdAt":v2["createdAt"],"data":{"library":v2["data"]["library"],"playlists":[{"id":"favorites-old","name":"Old favorite","isDefault":true,"trackIds":["fixture-song"]}]}});
    let o = b::Options::initial(&v);
    let p = b::preview(&db, &v, &Default::default(), &o).unwrap();
    b::apply(
        &db,
        &uuid::Uuid::new_v4().to_string(),
        &v,
        &Default::default(),
        &o,
        p.receipt.as_deref(),
        &[],
    )
    .unwrap();
    assert_eq!(
        pref::get_track_preference(&db, "fixture-song").unwrap(),
        PreferenceState::Favorite
    );
}
