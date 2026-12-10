use rusqlite::{Connection, params};
use twilight_db::{
    DbError, TwilightDb,
    library::{TrackInput, upsert_tracks},
    music_ratings::*,
    sync_from_legacy_userdata,
};

fn catalog(db: &TwilightDb) {
    upsert_tracks(
        db,
        &["a", "b", "c", "unindexed"].map(|id| TrackInput {
            id: id.into(),
            album: "Night".into(),
            source: "local".into(),
            file_path: format!("D:/music/{id}.flac"),
            ..Default::default()
        }),
    )
    .unwrap();
    db.write(|tx|{
        tx.execute_batch("INSERT INTO catalog_entities VALUES
            ('one','release','Night','Same','source'),('two','release','Night','Same','source'),
            ('online','release','Night','Same','source'),('manual','release','Night','Same','manual'),
            ('project','album_project','Night','Same','source'),('rec','recording','Song','Same','source');
            INSERT INTO catalog_sources VALUES
            ('s1','k1','local','a','rec','one','ak1','{}','indexed'),
            ('s2','k2','local','b','rec','two','ak2','{}','indexed'),
            ('s3','k3','local','c','rec','one','ak1','{}','indexed'),
            ('s4','k4','stream','a','rec','online','ak4','{}','indexed');
            INSERT INTO catalog_memberships SELECT 'lib',id FROM catalog_sources;
            INSERT INTO catalog_versions(scope,id,entity_id,label) VALUES('albums','version','manual','Night');
            INSERT INTO catalog_version_sources VALUES('albums','ak1','version');")?;
        Ok(())
    }).unwrap();
}
#[test]
fn member_targets_use_physical_release_not_project_manual_version_title_or_same_remote_track_id() {
    let db = TwilightDb::open_in_memory().unwrap();
    catalog(&db);
    let targets = album_release_targets(&db, &["b", "a", "c"].map(String::from)).unwrap();
    assert_eq!(
        targets
            .iter()
            .map(|t| t.entity_id.as_str())
            .collect::<Vec<_>>(),
        ["two", "one"]
    );
    assert!(
        album_release_targets(&db, &["unindexed".into()])
            .unwrap()
            .is_empty()
    );
    for id in ["manual", "project", "rec", "missing"] {
        assert!(detail(&db, id).is_err())
    }
    db.write(|tx|{tx.execute_batch("INSERT INTO catalog_pending VALUES('a');UPDATE catalog_sources SET availability='missing' WHERE track_id='c';DELETE FROM catalog_memberships WHERE source_id='s2';")?;Ok(())}).unwrap();
    assert!(
        album_release_targets(&db, &["a", "b", "c"].map(String::from))
            .unwrap()
            .is_empty()
    );
    // Retained entity ratings have no dependency on a file still being online.
    assert!(detail(&db, "one").is_ok());
}
#[test]
fn half_stars_tombstone_history_conflict_rollback_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("ratings.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    catalog(&db);
    let second = TwilightDb::open(&path).unwrap();
    let unseen = detail(&db, "one").unwrap();
    assert_eq!(unseen.value, None);
    let (lib, cat) = album_revisions(&db).unwrap();
    for (l, c) in [(lib + 1, cat), (lib, cat + 1)] {
        assert!(matches!(
            set_for_album(&db, "one", &unseen.token, Some(7), 123, l, c),
            Err(DbError::StaleRevision { .. })
        ));
    }
    assert!(set(&db, "two", &unseen.token, Some(7), 123).is_err());
    let other = detail(&second, "two").unwrap();
    let saved = set_for_album(&db, "one", &unseen.token, Some(7), 123, lib, cat).unwrap();
    assert_eq!(
        saved.value,
        Some(RatingValue {
            steps: Some(7),
            revision: 1,
            updated_at: 123
        })
    );
    assert!(matches!(
        set(&second, "two", &other.token, Some(9), 125),
        Err(DbError::StaleRevision { .. })
    ));
    assert_eq!(detail(&second, "two").unwrap().value, None);
    assert!(matches!(
        history_at(&second, "one", &unseen.token, 0, 5),
        Err(DbError::StaleRevision { .. })
    ));
    for bad in [0, 11] {
        assert!(set(&db, "one", &saved.token, Some(bad), 130).is_err())
    }
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_history BEFORE INSERT ON personal_rating_history BEGIN SELECT RAISE(ABORT,'history failed');END;")?;Ok(())}).unwrap();
    assert!(set(&db, "one", &saved.token, None, 135).is_err());
    assert_eq!(detail(&db, "one").unwrap(), saved);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_history;")?;
        Ok(())
    })
    .unwrap();
    let clear = set(&second, "one", &saved.token, None, 120).unwrap(); // wall-clock order is not history order
    drop(second);
    drop(db);
    let db = TwilightDb::open(path).unwrap();
    assert_eq!(detail(&db, "one").unwrap(), clear);
    assert_eq!(
        clear.value,
        Some(RatingValue {
            steps: None,
            revision: 2,
            updated_at: 120
        })
    );
    let h = history(&db, "one", 0, 1).unwrap();
    assert_eq!(
        (
            h.total,
            h.items[0].steps,
            h.items[0].reason.as_str(),
            h.items[0].revision
        ),
        (2, None, "clear", Some(2))
    );
    assert_eq!(history(&db, "one", 1, 1).unwrap().items[0].steps, Some(7));
    assert!(history(&db, "one", 0, 101).is_err());
}
#[test]
fn shared_confirmed_identity_and_detach_fence_restore_the_retained_local_value() {
    let db = TwilightDb::open_in_memory().unwrap();
    catalog(&db);
    let original = set(&db, "one", &detail(&db, "one").unwrap().token, Some(3), 10).unwrap();
    db.write(|tx|{tx.execute_batch("INSERT INTO identity_targets VALUES('shared','mb','release','mbid','Night');
      INSERT INTO metadata_identity_links VALUES('link1','one','release',5,'shared','confirmed'),('link2','two','release',2,'shared','confirmed');")?;Ok(())}).unwrap();
    assert!(set(&db, "one", &original.token, None, 11).is_err());
    let bound = detail(&db, "one").unwrap();
    assert_eq!(
        (
            &bound.scope[..],
            bound.token.link_revision,
            &bound.token.target_key[..]
        ),
        ("identity", 5, r#"["identity","release","shared"]"#)
    );
    let changed = set(&db, "two", &detail(&db, "two").unwrap().token, Some(9), 12).unwrap();
    assert_eq!(detail(&db, "one").unwrap().value, changed.value);
    db.write(|tx| {
        tx.execute(
            "UPDATE metadata_identity_links SET state='detached',revision=6 WHERE id='link1'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(detail(&db, "one").unwrap().value, original.value);
    assert_eq!(history(&db, "one", 0, 10).unwrap().items[0].steps, Some(3));
    assert!(
        set(&db, "two", &changed.token, None, 13).is_err(),
        "unrelated confirmed-link changes fence the editor"
    );
    db.write(|tx| {
        tx.execute(
            "UPDATE identity_targets SET kind='artist' WHERE id='shared'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(
        detail(&db, "two").is_err(),
        "a mismatched external target can never receive a release rating"
    );
}
#[test]
fn source_receipts_backfill_an_already_imported_value_and_do_not_overwrite_native_edits() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = Connection::open(dir.path().join("music-library.sqlite")).unwrap();
    let key = r#"["entity","release","one"]"#;
    legacy.execute_batch("CREATE TABLE personal_rating_values(profile_id TEXT,target_key TEXT,kind TEXT,steps INTEGER,revision INTEGER,updated_at INTEGER);
       CREATE TABLE personal_rating_history(seq INTEGER PRIMARY KEY,profile_id TEXT,target_key TEXT,kind TEXT,steps INTEGER,revision INTEGER,updated_at INTEGER,reason TEXT);
       CREATE TABLE personal_ratings_state(profile_id TEXT PRIMARY KEY,revision INTEGER);INSERT INTO personal_ratings_state VALUES('default',9);").unwrap();
    legacy
        .execute(
            "INSERT INTO personal_rating_values VALUES('default',?1,'release',NULL,2,6)",
            [key],
        )
        .unwrap();
    legacy.execute("INSERT INTO personal_rating_history VALUES(3,'default',?1,'release',7,1,10,'identity_current'),(6,'default',?1,'release',NULL,2,6,'clear')",[key]).unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    catalog(&db);
    // Exactly what a v7 importer retained before this source was edited again.
    db.write(|tx|{tx.execute("INSERT INTO personal_rating_values VALUES(?1,NULL,6,2)",[key])?;
        tx.execute("INSERT INTO legacy_sync_watermarks(domain,watermark_revision,watermark_ms,synced_at) VALUES('legacy_ratings',9,1,6)",[])?;Ok(())}).unwrap();
    sync_from_legacy_userdata(&db, Some(dir.path())).unwrap();
    let h = history(&db, "one", 0, 4).unwrap();
    assert_eq!(
        h.items
            .iter()
            .map(|s| (s.seq, s.reason.as_str(), s.revision))
            .collect::<Vec<_>>(),
        [(6, "clear", Some(2)), (3, "identity_current", Some(1))]
    );
    let saved = set(&db, "one", &detail(&db, "one").unwrap().token, Some(5), 20).unwrap();
    sync_from_legacy_userdata(&db, Some(dir.path())).unwrap();
    assert_eq!(detail(&db, "one").unwrap(), saved);
    assert_eq!(history(&db, "one", 0, 5).unwrap().total, 3);
    legacy
        .execute("UPDATE personal_ratings_state SET revision=10", [])
        .unwrap();
    legacy
        .execute(
            "UPDATE personal_rating_values SET steps=9,revision=3,updated_at=30",
            [],
        )
        .unwrap();
    legacy
        .execute(
            "INSERT INTO personal_rating_history VALUES(7,'default',?1,'release',9,3,30,'set')",
            params![key],
        )
        .unwrap();
    assert!(matches!(
        sync_from_legacy_userdata(&db, Some(dir.path())),
        Err(DbError::Sync(_))
    ));
    assert_eq!(detail(&db, "one").unwrap(), saved);
    assert_eq!(history(&db, "one", 0, 5).unwrap().total, 3);
}

#[test]
fn v7_backfill_preserves_preexisting_native_value_and_its_unversioned_history() {
    let root = tempfile::tempdir().unwrap();
    let source = Connection::open(root.path().join("music-library.sqlite")).unwrap();
    let key = r#"["entity","release","one"]"#;
    source.execute_batch("CREATE TABLE personal_rating_values(profile_id TEXT,target_key TEXT,kind TEXT,steps INTEGER,revision INTEGER,updated_at INTEGER);
        CREATE TABLE personal_rating_history(seq INTEGER PRIMARY KEY,profile_id TEXT,target_key TEXT,kind TEXT,steps INTEGER,revision INTEGER,updated_at INTEGER,reason TEXT);
        CREATE TABLE personal_ratings_state(profile_id TEXT PRIMARY KEY,revision INTEGER);INSERT INTO personal_ratings_state VALUES('default',4);").unwrap();
    source
        .execute(
            "INSERT INTO personal_rating_values VALUES('default',?1,'release',7,1,10)",
            [key],
        )
        .unwrap();
    source
        .execute(
            "INSERT INTO personal_rating_history VALUES(50,'default',?1,'release',7,1,10,'set')",
            [key],
        )
        .unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    catalog(&db);
    db.write(|tx| {
        tx.execute("INSERT INTO personal_rating_values VALUES(?1,9,20,2)",[key])?;
        tx.execute("INSERT INTO personal_rating_history(id,target_key,steps,changed_at,source,reason) VALUES(1,?1,9,20,'gpui','set')",[key])?;
        tx.execute("INSERT INTO legacy_sync_watermarks(domain,watermark_revision,watermark_ms,synced_at) VALUES('legacy_ratings',4,1,11)",[])?;
        Ok(())
    }).unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    assert_eq!(detail(&db, "one").unwrap().value.unwrap().steps, Some(9));
    let h = history(&db, "one", 0, 5).unwrap();
    assert_eq!(
        h.items
            .iter()
            .map(|e| (e.steps, e.seq, e.revision))
            .collect::<Vec<_>>(),
        [(Some(9), 1, None), (Some(7), 50, Some(1))]
    );
}
