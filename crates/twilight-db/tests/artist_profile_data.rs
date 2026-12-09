use rusqlite::params;
use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    library::{PhysicalFileInput, TrackInput, commit_scanned_library},
    metadata_work::{self, Command},
};
fn profile(db: &TwilightDb, q: &Value) -> Value {
    metadata_work::execute(db, Command::ArtistProfile, json!([q, {}, 1700000000000i64])).unwrap()
}
fn edit(db: &TwilightDb, q: &Value, doc: &Value, op: Value) -> twilight_db::DbResult<Value> {
    metadata_work::execute(
        db,
        Command::ArtistProfileEdit,
        json!([q,{"entityId":doc["subject"],"targetId":doc["targetId"],"revision":doc["revision"]},op,{},1700000000000i64]),
    )
}
fn fixture() -> (TwilightDb, Value) {
    let db = TwilightDb::open_in_memory().unwrap();
    let tr = TrackInput {
        id: "local:a".into(),
        file_key: "artist01.flac".into(),
        file_path: "D:/fixture/artist01.flac".into(),
        source: "local".into(),
        artist: "澄海".into(),
        title: "北岸".into(),
        album: "潮汐表".into(),
        release_date: Some("2023-11-14".into()),
        ..Default::default()
    };
    let file = PhysicalFileInput {
        file_key: tr.file_key.clone(),
        abs_path: tr.file_path.clone(),
        size: 1000,
        mtime_ms: 12345,
        ..Default::default()
    };
    commit_scanned_library(&db, &[file], &[], &[tr]).unwrap();
    let key=db.write(|c|{
        let collection:String=c.query_row("SELECT artist_key FROM track_artist_credits WHERE track_id='local:a' LIMIT 1",[],|r|r.get(0))?;
        c.execute_batch("DELETE FROM catalog_pending;DELETE FROM catalog_source_artists WHERE source_id IN(SELECT id FROM catalog_sources WHERE track_id='local:a');
        INSERT INTO catalog_entities VALUES('artist-a','artist','澄海','','source'),('artist-b','artist','澄海','','source'),('artist-external','artist','澄海','','source'),('artist-collab','artist','北岸','','source');
        INSERT OR IGNORE INTO catalog_entities VALUES('rec','recording','北岸','','source'),('rel','release','潮汐表','','source');
        INSERT INTO catalog_sources VALUES('fixture-a','fixture-source','local','local:a','rec','rel','rel-key','{}','indexed');
        INSERT INTO catalog_source_artists VALUES('fixture-a','artist-a'),('fixture-a','artist-b'),('fixture-a','artist-collab');
        INSERT INTO catalog_memberships VALUES('local','fixture-a');
        INSERT INTO identity_targets VALUES('target-a','internal','artist','qa','澄海'),('target-b','internal','artist','qb','澄海');
        INSERT INTO metadata_subjects VALUES('artist-a',0,'target-a','', 'confirmed'),('artist-b',0,'target-b','','confirmed');
        INSERT INTO metadata_identity_links VALUES('link-a','artist-a','artist',1,'target-a','confirmed'),('link-b','artist-b','artist',1,'target-b','confirmed');")?;
        for (target,text) in [("target-a","A 的公开简介"),("target-b","B 的公开简介")] {
            let f=json!({"field":"introduction","value":text,"language":"zh-Hans","attribution":{"provider":"wikipedia","attribution":"Wikipedia","url":"https://zh.wikipedia.org/wiki/Example","license":"CC BY-SA 4.0","licenseUrl":"https://creativecommons.org/licenses/by-sa/4.0/","revision":"1"}});
            c.execute("INSERT INTO metadata_facts VALUES(?,'wikipedia','introduction','zh-Hans',?)",params![target,f.to_string()])?;
        }
        let private=json!({"mode":"value","value":"A 的私人笔记","language":"zh-Hans","updatedAt":100});
        c.execute("INSERT INTO metadata_overrides VALUES('artist-a',?)",[private.to_string()])?;
        Ok(collection)
    }).unwrap();
    (
        db,
        json!({"collection":key,"name":"澄海","language":"zh-Hans"}),
    )
}
#[test]
fn automatic_and_personal_profiles_preserve_same_name_people_and_authoring_receipts() {
    let (db, mut q) = fixture();
    let auto = profile(&db, &q);
    assert_eq!(auto["total"], 2);
    assert_eq!(auto["subject"], "artist-a");
    assert_eq!(auto["shared"], true);
    assert_eq!(auto["introduction"]["value"], "A 的公开简介");
    assert!(auto["editor"].is_null());
    assert!(edit(&db, &q, &auto, json!({"type":"text","mode":"clear"})).is_err());
    q["subject"] = "artist-a".into();
    let a = profile(&db, &q);
    assert_eq!(a["introduction"]["value"], "A 的私人笔记");
    let hidden = edit(&db, &q, &a, json!({"type":"text","mode":"clear"})).unwrap();
    assert_eq!(hidden["hiddenIntroduction"], true);
    assert!(hidden["introduction"].is_null());
    assert!(
        edit(
            &db,
            &q,
            &a,
            json!({"type":"text","mode":"value","language":"zh-Hans","value":"过期草稿"})
        )
        .is_err()
    );
    let auto_a = edit(&db, &q, &hidden, json!({"type":"text","mode":"reset"})).unwrap();
    assert_eq!(auto_a["introduction"]["value"], "A 的公开简介");
    let pic = edit(&db, &q, &auto_a, json!({"type":"image","mode":"clear"})).unwrap();
    assert_eq!(pic["hiddenImage"], true);
    let restored = edit(&db, &q, &pic, json!({"type":"image","mode":"reset"})).unwrap();
    assert_eq!(restored["hiddenImage"], false);
    assert!(
        edit(
            &db,
            &q,
            &restored,
            json!({"type":"source","provider":"unavailable"})
        )
        .is_err()
    );
    let pref = edit(
        &db,
        &q,
        &restored,
        json!({"type":"source","provider":"wikipedia"}),
    )
    .unwrap();
    assert_eq!(pref["editor"]["sourcePreference"]["provider"], "wikipedia");
    q["subject"] = "artist-b".into();
    let b = profile(&db, &q);
    assert_eq!(b["introduction"]["value"], "B 的公开简介");
    q["subject"] = "artist-external".into();
    assert!(
        metadata_work::execute(
            &db,
            Command::ArtistProfile,
            json!([&q, {}, 1700000000000i64])
        )
        .is_err()
    );
    q["subject"] = Value::Null;
    let expected = json!({"entityId":"artist-b","targetId":"target-b","revision":b["revision"]});
    let pinned = metadata_work::execute(
        &db,
        Command::ArtistProfileChoice,
        json!([&q, expected, false, {}, 1700000000000i64]),
    )
    .unwrap();
    assert_eq!(pinned["shared"], false);
    assert_eq!(profile(&db, &q)["subject"], "artist-b");
    db.write(|tx|{tx.execute("UPDATE metadata_identity_links SET state='detached',target_id=NULL,revision=revision+1 WHERE entity_id='artist-b'",[])?;tx.execute("UPDATE metadata_subjects SET state='detached',target_id=NULL,revision=revision+1 WHERE id='artist-b'",[])?;Ok(())}).unwrap();
    assert!(
        metadata_work::execute(
            &db,
            Command::ArtistProfile,
            json!([&q, {}, 1700000000000i64])
        )
        .is_err()
    );
    metadata_work::execute(
        &db,
        Command::ArtistProfileChoice,
        json!([&q, null, true, {}, 1700000000000i64]),
    )
    .unwrap();
    q["choice"] = Value::Null;
    q["name"] = "澄海 / 北岸".into();
    let collab = profile(&db, &q);
    assert_eq!(collab["exact"], false);
    assert!(collab["subject"].is_null());
}

#[test]
fn photo_rights_expiry_exact_sources_and_personal_bitmaps() {
    let (db, mut q) = fixture();
    let now = 1700000000000i64;
    let rights = json!({"public-artwork":"granted-commons-v1"});
    let art = json!({"field":"artwork","scope":"artist","resource":"https://upload.wikimedia.org/wikipedia/commons/a/ab/Artist.jpg","targetId":"c4dc8207-5131-4ac7-a012-f88c12b848be","attribution":{"provider":"public-artwork","url":"https://commons.wikimedia.org/wiki/File:Artist.jpg","license":"CC BY 4.0","licenseUrl":"https://creativecommons.org/licenses/by/4.0/","attribution":"Example photographer","revision":"2"},"usage":{"display":true,"cache":true,"export":false,"crossSource":true,"expiresAt":now+5000},"providerContext":"granted-commons-v1"});
    db.write(|tx| {
        tx.execute(
            "INSERT INTO metadata_facts VALUES('target-a','public-artwork','artwork','artist',?)",
            [art.to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    let read = |q: &Value, ctx: Value, t: i64| {
        metadata_work::execute(&db, Command::ArtistProfile, json!([q, ctx, t])).unwrap()
    };
    assert_eq!(
        read(&q, rights.clone(), now)["photo"]["attribution"]["license"],
        "CC BY 4.0"
    );
    assert!(read(&q, json!({"public-artwork":"other-account"}), now)["photo"].is_null());
    assert!(read(&q, rights.clone(), now + 5001)["photo"].is_null());
    db.write(|tx| {
        tx.execute(
            "INSERT INTO metadata_facts VALUES('target-a','public-artwork','artwork','artist',?)",
            [art.to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    q["subject"] = "artist-a".into();
    let single = read(&q, rights.clone(), now);
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(28, 36)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let picture =
        twilight_db::personal_artwork::Bitmap::decode(bytes.get_ref(), "image/png").unwrap();
    let saved = edit(
        &db,
        &q,
        &single,
        json!({"type":"image","mode":"value","dataUrl":picture.data_url()}),
    )
    .unwrap();
    assert_eq!(saved["photo"]["resource"], picture.data_url());
    assert_eq!(saved["photo"]["origin"], "manual");
    q["subject"] = Value::Null;
    assert_eq!(read(&q, rights.clone(), now)["photo"]["origin"], "public");
    assert!(read(&q, json!({}), now)["photo"].is_null());
    let shelves = metadata_work::execute(
        &db,
        Command::ArtistProfileShelf,
        json!([q, "albums", 0, {}, now]),
    )
    .unwrap();
    assert_eq!(shelves["total"], 1);
    assert_eq!(shelves["items"][0]["title"], "潮汐表");
    assert_eq!(shelves["items"][0]["releaseDate"], "2023-11-14");
    let works = metadata_work::execute(
        &db,
        Command::ArtistProfileShelf,
        json!([q, "participation", 0, {}, now]),
    )
    .unwrap();
    assert_eq!(works["available"], false);
}

#[test]
fn participation_uses_only_a_valid_confirmed_musicbrainz_artist_reference() {
    let (db, mut q) = fixture();
    q["subject"] = "artist-a".into();
    let reference = |value: &str| {
        db.write(|tx| {
            tx.execute("DELETE FROM metadata_identity_refs WHERE target_id='target-a'", [])?;
            tx.execute(
                "INSERT INTO metadata_identity_refs VALUES('musicbrainz','artist','mbid',?,'target-a')",
                [value],
            )?;
            Ok(())
        }).unwrap();
    };
    reference("C4DC8207-5131-4AC7-A012-F88C12B848BE");
    assert_eq!(profile(&db, &q)["participationId"], "c4dc8207-5131-4ac7-a012-f88c12b848be");
    for invalid in [
        "https://musicbrainz.org/artist/c4dc8207-5131-4ac7-a012-f88c12b848be",
        "c4dc8207-5131-4ac7-a012-f88c12b848b",
        "not-an-artist-id",
    ] {
        reference(invalid);
        assert!(profile(&db, &q)["participationId"].is_null(), "{invalid}");
        let shelf = metadata_work::execute(
            &db, Command::ArtistProfileShelf,
            json!([&q, "participation", 0, {}, 1700000000000i64]),
        ).unwrap();
        assert_eq!(shelf["available"], false, "{invalid}");
    }
    reference("c4dc8207-5131-4ac7-a012-f88c12b848be");
    db.write(|tx| {
        tx.execute("UPDATE metadata_identity_links SET state='detached',target_id=NULL,revision=revision+1 WHERE entity_id='artist-a'", [])?;
        tx.execute("UPDATE metadata_subjects SET state='detached',target_id=NULL,revision=revision+1 WHERE id='artist-a'", [])?;
        Ok(())
    }).unwrap();
    assert!(profile(&db, &q)["participationId"].is_null());
    let shelf = metadata_work::execute(
        &db, Command::ArtistProfileShelf,
        json!([&q, "participation", 0, {}, 1700000000000i64]),
    ).unwrap();
    assert_eq!(shelf["available"], false);
}

#[test]
fn a_saved_source_can_be_resaved_while_temporarily_unavailable() {
    let (db, mut q) = fixture();
    q["subject"] = "artist-a".into();
    let initial = profile(&db, &q);
    let saved = edit(&db, &q, &initial, json!({"type":"source","provider":"wikipedia"})).unwrap();
    db.write(|tx| {
        tx.execute("DELETE FROM metadata_facts WHERE target_id='target-a' AND provider='wikipedia'", [])?;
        Ok(())
    }).unwrap();
    let unavailable = profile(&db, &q);
    assert_eq!(unavailable["editor"]["sourcePreference"]["provider"], "wikipedia");
    assert!(!unavailable["editor"]["sourceOptions"].as_array().unwrap().iter().any(|v| v == "wikipedia"));
    let resaved = edit(&db, &q, &unavailable, json!({"type":"source","provider":"wikipedia"})).unwrap();
    assert_eq!(resaved["editor"]["sourcePreference"]["provider"], saved["editor"]["sourcePreference"]["provider"]);
    assert!(edit(&db, &q, &resaved, json!({"type":"source","provider":"unavailable"})).is_err());
    let reset = edit(&db, &q, &resaved, json!({"type":"source","provider":null})).unwrap();
    assert!(reset["editor"]["sourcePreference"].is_null());
}
#[test]
fn preference_follows_confirmed_person_not_another_equal_name() {
    use twilight_db::{music_preferences::artist_profile as pref, personal::PreferenceState};
    let (db, _) = fixture();
    let a = pref::detail(&db, "artist-a", "target-a").unwrap();
    assert_eq!(a.scope, "identity");
    assert_ne!(
        a.token.target_key,
        pref::detail(&db, "artist-b", "target-b")
            .unwrap()
            .token
            .target_key
    );
    let saved = pref::set(
        &db,
        "artist-a",
        "target-a",
        &a.token,
        PreferenceState::Favorite,
        899,
    )
    .unwrap();
    assert_eq!(saved.value.unwrap().state, PreferenceState::Favorite);
    assert!(
        pref::detail(&db, "artist-b", "target-b")
            .unwrap()
            .value
            .is_none()
    );
    assert!(
        pref::set(
            &db,
            "artist-a",
            "target-a",
            &a.token,
            PreferenceState::Ban,
            900
        )
        .is_err()
    );
    assert!(pref::detail(&db, "artist-a", "target-b").is_err());
    db.write(|tx|{tx.execute("UPDATE metadata_identity_links SET state='detached',target_id=NULL,revision=revision+1 WHERE entity_id='artist-a'",[])?;Ok(())}).unwrap();
    assert!(
        pref::set(
            &db,
            "artist-a",
            "target-a",
            &saved.token,
            PreferenceState::None,
            901
        )
        .is_err()
    );
}
