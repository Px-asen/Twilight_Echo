use rusqlite::{Connection, params};
use serde_json::{Value, json};
use twilight_db::{
    DbError, PreferenceState as S, TwilightDb,
    library::{TrackInput, upsert_tracks},
    music_preferences as prefs, music_ratings,
    personal::build_target_key,
    playlist_migration::source_key,
    sync_from_legacy_userdata,
};

#[test]
fn supported_low_level_setter_still_records_track_changes_but_a_release_id_collision_never_favorites_a_song()
 {
    let db = TwilightDb::open_in_memory().unwrap();
    catalog(&db);
    let t = "one";
    let colliding = build_target_key("entity", "release", t);
    twilight_db::personal::set_preference(&db, &colliding, S::Favorite, "external").unwrap();
    assert!(
        !twilight_db::library::get_track_by_id(&db, t)
            .unwrap()
            .unwrap()
            .is_favorite
    );
    let key = build_target_key("entity", "track", t);
    let old = prefs::detail(&db, "a").unwrap();
    twilight_db::personal::set_preference(&db, &key, S::Favorite, "external").unwrap();
    assert!(
        twilight_db::library::get_track_by_id(&db, t)
            .unwrap()
            .unwrap()
            .is_favorite
    );
    assert_eq!(
        n(
            &db,
            "SELECT count(*) FROM personal_preference_history WHERE source='external' AND revision=1 AND reason='set'"
        ),
        2
    );
    assert!(matches!(
        prefs::set(&db, "a", &old.token, S::None, 12),
        Err(DbError::StaleRevision { .. })
    ));
}

#[test]
fn ambiguous_artist_reference_returns_an_error_not_permission_to_play() {
    let db = TwilightDb::open_in_memory().unwrap();
    catalog(&db);
    db.write(|c|{
        c.execute_batch("INSERT INTO identity_targets VALUES('p1','mb','artist','first','Person'),('p2','mb','artist','second','Person');
            INSERT INTO metadata_identity_links VALUES('c1','unrelated1','artist',1,'p1','confirmed'),('c2','unrelated2','artist',1,'p2','confirmed');
            INSERT INTO metadata_identity_refs VALUES('mb','artist','mbid','first','p1'),('mb','artist','mbid','second','p2');
            INSERT INTO music_exploration_refs VALUES('mb','artist','mbid','first','artist');
            INSERT INTO personal_preference_values VALUES('[\"identity\",\"artist\",\"p1\"]','ban',11,1);")?;
        Ok(())
    }).unwrap();
    let row = json!({"id":"remote:123","source":"remote","artists":[{"id":"singer"}]});
    assert_eq!(
        prefs::automatic_eligibility(&db, std::slice::from_ref(&row)).unwrap(),
        [false]
    );
    db.write(|c| {
        c.execute(
            "INSERT INTO music_exploration_refs VALUES('mb','artist','mbid','second','artist')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(prefs::automatic_eligibility(&db, &[row]).is_err());
}

fn catalog(db: &TwilightDb) {
    db.write(|tx|{
        for (id,kind,identity) in [("a","release","source"),("b","release","source"),("artist","artist","source"),("artist2","artist","source"),
            ("r1","recording","source"),("r2","recording","source"),("project","album_project","source"),("manual","release","manual"),("work","work","source")]{
            tx.execute("INSERT INTO catalog_entities VALUES(?1,?2,'Same title','Same artist',?3)",params![id,kind,identity])?;
        }
        for (id,recording,release) in [("one","r1","a"),("two","r2","b")]{
            let t=track(id);tx.execute("INSERT INTO catalog_sources VALUES(?1,?2,'local',?1,?3,?4,'album','{}','indexed')",params![id,source_key(&t)?,recording,release])?;
            tx.execute("INSERT INTO catalog_memberships VALUES('local',?1)",[id])?;
        }
        tx.execute_batch("INSERT INTO catalog_source_artists VALUES('one','artist');
          INSERT INTO catalog_aliases VALUES('source.release','[\"album\",\"remote\",\"id:A\"]','a');
          INSERT INTO catalog_aliases VALUES('source.artist','[\"remote\",\"singer\"]','artist');")?;Ok(())
    }).unwrap();
    upsert_tracks(
        db,
        &["one", "two"].map(|id| TrackInput {
            id: id.into(),
            source: "local".into(),
            file_path: format!("D:/music/{id}.flac"),
            title: "Same".into(),
            ..Default::default()
        }),
    )
    .unwrap();
}
fn track(id: &str) -> Value {
    json!({"id":id,"source":"local","filePath":format!("D:/music/{id}.flac"),"album":"Same title","artist":"Same artist"})
}
fn set(db: &TwilightDb, id: &str, state: S, now: i64) -> prefs::PreferenceDetail {
    prefs::set(db, id, &prefs::detail(db, id).unwrap().token, state, now).unwrap()
}
fn n(db: &TwilightDb, sql: &str) -> i64 {
    db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}

#[test]
fn release_states_are_mutually_exclusive_durable_and_do_not_add_tracks_to_favorites() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    catalog(&db);
    let empty = prefs::detail(&db, "a").unwrap();
    let other = prefs::detail(&db, "b").unwrap();
    assert!(empty.value.is_none());
    for id in ["r1", "artist", "work", "project", "manual", "Same title"] {
        assert!(prefs::detail(&db, id).is_err());
    }
    let rating = music_ratings::set(
        &db,
        "a",
        &music_ratings::detail(&db, "a").unwrap().token,
        Some(9),
        2,
    )
    .unwrap();
    let revs = music_ratings::album_revisions(&db).unwrap();
    for (lib, cat) in [(revs.0 + 1, revs.1), (revs.0, revs.1 + 1)] {
        assert!(matches!(
            prefs::set_for_album(&db, "a", &empty.token, S::Favorite, 5, lib, cat),
            Err(DbError::StaleRevision { .. })
        ));
    }
    assert!(prefs::set(&db, "b", &empty.token, S::Favorite, 5).is_err());
    let favorite =
        prefs::set_for_album(&db, "a", &empty.token, S::Favorite, 5, revs.0, revs.1).unwrap();
    assert_eq!(favorite.value.as_ref().unwrap().state, S::Favorite);
    assert_eq!(n(&db, "SELECT count(*) FROM tracks WHERE is_favorite=1"), 0);
    assert_eq!(n(&db, "SELECT count(*) FROM playlist_items"), 0);
    assert!(matches!(
        prefs::set(&db, "b", &other.token, S::Ban, 7),
        Err(DbError::StaleRevision { .. })
    ));
    assert!(matches!(
        prefs::history_at(&db, "a", &empty.token, 0, 20),
        Err(DbError::StaleRevision { .. })
    ));
    let ban = set(&db, "a", S::Ban, 4);
    assert_eq!(ban.value.unwrap().revision, 2);
    let clear = set(&db, "a", S::None, 6);
    assert_eq!(clear.value.unwrap().state, S::None);
    let again = set(&db, "a", S::None, 8);
    assert_eq!(again.value.as_ref().unwrap().revision, 4);
    assert_eq!(music_ratings::detail(&db, "a").unwrap(), rating);
    drop(db);
    let db = TwilightDb::open(path).unwrap();
    assert_eq!(prefs::detail(&db, "a").unwrap(), again);
    assert!(prefs::detail(&db, "b").unwrap().value.is_none());
    let page = prefs::history(&db, "a", 1, 2).unwrap();
    assert_eq!(page.total, 4);
    assert_eq!(
        page.items
            .iter()
            .map(|i| (i.state, i.revision, i.reason.as_str()))
            .collect::<Vec<_>>(),
        [(S::None, Some(3), "clear"), (S::Ban, Some(2), "set")]
    );
    db.write(|c|{c.execute_batch("CREATE TRIGGER fail_pref BEFORE INSERT ON personal_preference_history BEGIN SELECT RAISE(ABORT,'history failure'); END;")?;Ok(())}).unwrap();
    assert!(prefs::set(&db, "a", &again.token, S::Favorite, 12).is_err());
    assert_eq!(prefs::detail(&db, "a").unwrap(), again);
}
#[test]
fn confirmed_release_identity_shares_preferences_and_detach_restores_the_source_receipt() {
    let db = TwilightDb::open_in_memory().unwrap();
    catalog(&db);
    let local = set(&db, "a", S::Favorite, 5);
    db.write(|tx|{tx.execute_batch("INSERT INTO identity_targets VALUES('shared','remote','release','A','Album');
        INSERT INTO metadata_identity_links VALUES('l1','a','release',3,'shared','confirmed'),('l2','b','release',1,'shared','confirmed');")?;Ok(())}).unwrap();
    assert!(prefs::set(&db, "a", &local.token, S::None, 5).is_err());
    let shared = set(&db, "b", S::Ban, 8);
    let a = prefs::detail(&db, "a").unwrap();
    assert_eq!(a.value, shared.value);
    assert_eq!(
        a.token.target_key,
        build_target_key("identity", "release", "shared")
    );
    assert_eq!(a.token.link_revision, 3);
    db.write(|tx| {
        tx.execute(
            "UPDATE metadata_identity_links SET state='detached',revision=4 WHERE id='l1'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(prefs::detail(&db, "a").unwrap().value, local.value);
    assert_eq!(
        prefs::history(&db, "a", 0, 10).unwrap().items[0].state,
        S::Favorite
    );
    assert!(prefs::history_at(&db, "b", &shared.token, 0, 10).is_err());
    db.write(|tx| {
        tx.execute(
            "UPDATE identity_targets SET kind='artist' WHERE id='shared'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(prefs::detail(&db, "b").is_err());
}
#[test]
fn automatic_candidates_use_precise_current_release_recording_and_confirmed_main_artist_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    catalog(&db);
    let remote = json!({"id":"remote:unseen","source":"remote","albumId":"A","album":"Same title"});
    let nodata = json!({"id":"remote:unknown","source":"remote","album":"Same title","artist":"Same artist"});
    set(&db, "a", S::Ban, 5);
    assert_eq!(
        prefs::automatic_eligibility(
            &db,
            &[
                track("one"),
                track("two"),
                remote.clone(),
                nodata.clone(),
                track("one")
            ]
        )
        .unwrap(),
        [false, true, false, true, false]
    );
    assert!(prefs::automatic_eligibility(&db, &vec![nodata.clone(); 201]).is_err());
    let readonly =
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(
        prefs::automatic_eligibility_for_local_ids(&readonly, &["two".into(), "one".into()])
            .unwrap(),
        [true, false]
    );
    // An existing source's physical release outranks a stale albumId supplied by an upstream list.
    db.write(|tx|{tx.execute_batch("INSERT INTO catalog_sources VALUES('remote','[\"remote\",\"unseen\"]','remote','remote:unseen','r2','b','ignored','{}','unknown');")?;Ok(())}).unwrap();
    assert_eq!(
        prefs::automatic_eligibility(&db, std::slice::from_ref(&remote)).unwrap(),
        [true]
    );
    set(&db, "a", S::None, 6);
    db.write(|tx|{tx.execute_batch("INSERT INTO personal_preference_values VALUES('[\"entity\",\"artist\",\"artist\"]','ban',6,1),('[\"entity\",\"work\",\"work\"]','ban',6,1);")?;Ok(())}).unwrap();
    let singer = json!({"id":"remote:other","source":"remote","artists":[{"id":"singer","name":"Same artist"}]});
    assert_eq!(
        prefs::automatic_eligibility(&db, &[track("one"), singer.clone()]).unwrap(),
        [true, true]
    );
    db.write(|tx|{tx.execute_batch("INSERT INTO identity_targets VALUES('person','remote','artist','singer','Person');
      INSERT INTO metadata_identity_links VALUES('artistlink','artist','artist',2,'person','confirmed');
      INSERT INTO personal_preference_values VALUES('[\"identity\",\"artist\",\"person\"]','ban',8,1);
      INSERT INTO metadata_identity_refs VALUES('remote','artist','native','secondary','person');
      INSERT INTO metadata_identity_refs VALUES('remote','artist','native','singer','person');
      INSERT INTO metadata_identity_links VALUES('otherlink','artist2','artist',1,'person','confirmed');")?;Ok(())}).unwrap();
    let secondary =
        json!({"id":"remote:secondary","source":"remote","artists":[{"id":"secondary"}]});
    assert_eq!(
        prefs::automatic_eligibility(
            &db,
            &[
                track("one"),
                track("two"),
                singer.clone(),
                secondary.clone(),
                nodata
            ]
        )
        .unwrap(),
        [false, true, false, false, true]
    );
    db.write(|tx|{tx.execute_batch("UPDATE metadata_identity_links SET state='detached',revision=3 WHERE id='artistlink';
        INSERT INTO personal_preference_values VALUES('[\"entity\",\"recording\",\"r2\"]','ban',9,1);")?;Ok(())}).unwrap();
    assert_eq!(
        prefs::automatic_eligibility(&db, &[track("one"), singer, secondary, track("two")])
            .unwrap(),
        [true, true, false, false]
    );
    assert_eq!(
        n(&db, "SELECT count(*) FROM catalog_sources"),
        3,
        "eligibility does not retain candidates"
    );
}
#[test]
fn unchanged_v9_source_backfills_history_without_replacing_local_tombstones_and_conflicts_roll_back()
 {
    let tmp = tempfile::tempdir().unwrap();
    let source = Connection::open(tmp.path().join("music-library.sqlite")).unwrap();
    source.execute_batch("CREATE TABLE personal_preferences_state(profile_id TEXT PRIMARY KEY,revision INTEGER);
      INSERT INTO personal_preferences_state VALUES('default',8);
      CREATE TABLE personal_preference_values(profile_id TEXT,target_key TEXT,kind TEXT,state TEXT,revision INTEGER,updated_at INTEGER);
      CREATE TABLE personal_preference_history(seq INTEGER PRIMARY KEY,profile_id TEXT,target_key TEXT,kind TEXT,state TEXT,revision INTEGER,updated_at INTEGER,reason TEXT);").unwrap();
    let key = build_target_key("entity", "release", "a");
    source
        .execute(
            "INSERT INTO personal_preference_values VALUES('default',?1,'release','ban',2,20)",
            [&key],
        )
        .unwrap();
    source.execute("INSERT INTO personal_preference_history VALUES(2,'default',?1,'release','favorite',1,10,'identity_carry'),(5,'default',?1,'release','ban',2,20,'set')",[&key]).unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    catalog(&db);
    db.write(|tx|{tx.execute("INSERT INTO personal_preference_values VALUES(?1,'none',30,3)",[&key])?;
        tx.execute("INSERT INTO personal_preference_history(id,target_key,state,changed_at,source,reason) VALUES(1,?1,'none',30,'gpui','clear')",[&key])?;
        tx.execute("INSERT INTO legacy_sync_watermarks(domain,watermark_revision,watermark_ms,synced_at) VALUES('legacy_preferences',8,1,20)",[])?;Ok(())}).unwrap();
    sync_from_legacy_userdata(&db, Some(tmp.path())).unwrap();
    let saved = prefs::detail(&db, "a").unwrap();
    assert_eq!(saved.value.as_ref().unwrap().state, S::None);
    let h = prefs::history(&db, "a", 0, 8).unwrap();
    assert_eq!(
        h.items
            .iter()
            .map(|r| (r.state, r.revision, r.reason.as_str()))
            .collect::<Vec<_>>(),
        [
            (S::None, None, "clear"),
            (S::Ban, Some(2), "set"),
            (S::Favorite, Some(1), "identity_carry")
        ]
    );
    sync_from_legacy_userdata(&db, Some(tmp.path())).unwrap();
    assert_eq!(prefs::history(&db, "a", 0, 8).unwrap(), h);
    source.execute_batch("UPDATE personal_preferences_state SET revision=9;UPDATE personal_preference_values SET state='favorite',revision=3,updated_at=40;").unwrap();
    assert!(matches!(
        sync_from_legacy_userdata(&db, Some(tmp.path())),
        Err(DbError::Sync(_))
    ));
    assert_eq!(prefs::detail(&db, "a").unwrap(), saved);
}
