use rusqlite::params;
use serde_json::json;
use twilight_db::{DbError, TwilightDb, music_identity::*};
#[test]
fn detach_is_revision_fenced_atomic_and_persistent_with_candidate_and_history_updates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    db.write(|tx|{
        tx.execute_batch("INSERT INTO catalog_entities VALUES('artist','artist','Artist','','source'),('rec','recording','Song','Artist','source'); INSERT INTO identity_targets VALUES('target','internal','artist','target','Artist'); INSERT INTO metadata_identity_refs VALUES('musicbrainz','artist','mbid','22222222-2222-4222-8222-222222222222','target'); INSERT INTO metadata_identity_links VALUES('link','artist','artist',4,'target','confirmed'); INSERT INTO catalog_sources VALUES('source','[\"qq\",\"1\"]','qq','qq:1','rec',NULL,NULL,'{}','indexed'); INSERT INTO catalog_source_artists VALUES('source','artist'); INSERT INTO catalog_memberships VALUES('playlists','source');")?;
        let candidate=json!({"id":"candidate","entityId":"artist","kind":"artist","name":"Artist","inputVersion":"v1","revision":7,"state":"confirmed","suppressed":false,"references":[{"provider":"musicbrainz","kind":"artist","idType":"mbid","value":"22222222-2222-4222-8222-222222222222"}],"evidence":{"origin":"search"},"decision":{"mode":"automatic","rule":"typed_id"}}).to_string();
        tx.execute("INSERT INTO metadata_identity_candidates VALUES('candidate','artist','artist','key','confirmed',7,?1)",[&candidate])?;
        tx.execute("INSERT INTO metadata_identity_history(link_id,candidate_id,state,target_id,evidence,changed_at) VALUES('link','candidate','confirmed','target',?1,100)",[&candidate])?;
        tx.execute_batch("CREATE TRIGGER reject_detach BEFORE INSERT ON metadata_link_history BEGIN SELECT RAISE(ABORT,'test history failure');END;")?;Ok(())
    }).unwrap();
    assert!(matches!(
        detach(&db, "link", 3, 200),
        Err(DbError::StaleRevision { .. })
    ));
    assert!(detach(&db, "link", 4, 200).is_err());
    assert_eq!(
        detail(&db, "artist").unwrap().link.unwrap().state,
        "confirmed"
    );
    assert_eq!(
        candidates(&db, "artist", None, 0, 10).unwrap().items[0]["revision"],
        7
    );
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_detach")?;
        Ok(())
    })
    .unwrap();
    let updated = detach(&db, "link", 4, 200).unwrap();
    assert_eq!(updated.link.as_ref().unwrap().revision, 5);
    assert!(updated.references.is_empty());
    assert!(detach(&db, "link", 4, 201).is_err());
    let items = candidates(&db, "artist", None, 0, 10).unwrap().items;
    assert_eq!(items[0]["state"], "rejected");
    assert_eq!(items[0]["revision"], 8);
    assert_eq!(items[0]["suppressed"], true);
    let history = history(&db, "artist", 0, 10).unwrap();
    assert_eq!(history.total, 2);
    assert_eq!(history.items[0].name, "Artist");
    assert_eq!(history.items[0].references.len(), 1);
    assert!(!history.items[0].has_snapshot);
    assert!(history.items[1].has_snapshot);
    db.read(|conn| {
        assert_eq!(
            conn.query_row(
                "SELECT dirty FROM metadata_identification_schedule WHERE entity_id=?1",
                params!["artist"],
                |r| r.get::<_, i64>(0)
            )?,
            1
        );
        Ok(())
    })
    .unwrap();
    drop(db);
    let db = TwilightDb::open(path).unwrap();
    assert_eq!(detail(&db, "artist").unwrap(), updated);
}
