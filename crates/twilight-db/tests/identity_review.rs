use serde_json::json;
use twilight_db::{
    TwilightDb,
    music_identity::{self as id, review::*},
};
fn seed() -> (TwilightDb, Request) {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|c|{c.execute_batch("INSERT INTO catalog_entities VALUES('a','release','Album','A','source'),('p','album_project','Project','A','source'),('r','recording','Song','A','source');
 INSERT INTO catalog_release_projects VALUES('a','p'); INSERT INTO catalog_sources VALUES('s','[\"qq\",\"s\"]','qq','qq:s','r','a','k','{\"title\":\"Song\",\"artist\":\"A\"}','indexed');INSERT INTO catalog_memberships VALUES('lib','s'); INSERT INTO metadata_identity_links VALUES('l','a','release',0,NULL,'unresolved');")?;Ok(())}).unwrap();
    let stamp = id::history(&db, "a", 0, 6).unwrap().input_version;
    let a = json!({"id":"c","entityId":"a","kind":"release","provider":"ncm","name":"Album","references":[{"provider":"ncm","kind":"release","idType":"native","value":"901"}],"state":"candidate","revision":1,"linkRevision":0,"evidence":{"matches":["name"],"missing":["cross_reference"],"incomplete":true},"inputVersion":stamp});
    db.write(|c|{c.execute("INSERT INTO metadata_identity_candidates VALUES('c','a','release','key','candidate',1,?)",[a.to_string()])?;Ok(())}).unwrap();
    (
        db,
        Request {
            entity: "a".into(),
            origin: Origin::Candidate {
                id: "c".into(),
                revision: 1,
            },
            link_revision: 0,
        },
    )
}
fn replace(db: &TwilightDb, sql: &str) {
    db.write(|c| {
        c.execute_batch(sql)?;
        Ok(())
    })
    .unwrap()
}
fn candidate(db: &TwilightDb, req: &Request) -> Preview {
    preview(db, req).unwrap()
}
fn linked(db: &TwilightDb) -> String {
    id::detail(db, "a").unwrap().link.unwrap().state
}
fn col(db: &TwilightDb, sql: &str) -> String {
    db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}
#[test]
fn conflict_choices_rollback_detach_restore_and_reuse_immutable_history() {
    let (db, req) = seed();
    replace(
        &db,
        r#"INSERT INTO identity_targets VALUES('t','internal','release','t','Album');
 INSERT INTO metadata_identity_refs VALUES('ncm','release','native','901','t');
 INSERT INTO personal_rating_values(target_key,steps,updated_at,revision) VALUES('["entity","release","a"]',5,1,1),('["identity","release","t"]',9,1,1);
 INSERT INTO personal_preference_values(target_key,state,updated_at,revision) VALUES('["entity","release","a"]','ban',1,1),('["identity","release","t"]','favorite',1,1);"#,
    );
    let p = candidate(&db, &req);
    assert!(p.rating.as_ref().unwrap().conflict && p.preference.as_ref().unwrap().conflict);
    let c = Choices {
        rating: Some("current".into()),
        preference: None,
    };
    assert!(decide(&db, &p, Decision::Confirm, &c, 100).is_err());
    assert_eq!(linked(&db), "unresolved");
    assert_eq!(
        col(
            &db,
            "SELECT CAST(count(*) AS TEXT) FROM personal_rating_history"
        ),
        "0"
    );
    let choice = Choices {
        rating: Some("target".into()),
        preference: Some("target".into()),
    };
    decide(&db, &p, Decision::Confirm, &choice, 101).unwrap();
    assert_eq!(linked(&db), "confirmed");
    assert!(decide(&db, &p, Decision::Confirm, &choice, 102).is_err());
    let saved = col(
        &db,
        "SELECT evidence FROM metadata_identity_history WHERE seq=1",
    );
    id::detach(&db, "l", 1, 102).unwrap();
    assert_eq!(linked(&db), "detached");
    let h = id::history(&db, "a", 0, 6).unwrap();
    assert_eq!(h.items[0].name, "Album");
    assert!(h.items[1].has_snapshot);
    let restore = Request {
        entity: "a".into(),
        origin: Origin::History {
            seq: 1,
            input_version: h.input_version,
        },
        link_revision: 2,
    };
    let restore = preview(&db, &restore).unwrap();
    assert!(restore.can_confirm());
    assert!(restore.preference.as_ref().unwrap().conflict);
    decide(
        &db,
        &restore,
        Decision::Confirm,
        &Choices {
            rating: Some("current".into()),
            preference: Some("current".into()),
        },
        103,
    )
    .unwrap();
    assert_eq!(
        col(
            &db,
            r#"SELECT state FROM personal_preference_values WHERE target_key='["identity","release","t"]'"#
        ),
        "ban"
    );
    assert_eq!(
        col(
            &db,
            r#"SELECT CAST(steps AS TEXT) FROM personal_rating_values WHERE target_key='["identity","release","t"]'"#
        ),
        "5"
    );
    let h = id::history(&db, "a", 0, 6).unwrap();
    assert_eq!(h.total, 3);
    assert_eq!(h.items[0].restored_from, Some(1));
    assert_eq!(
        col(
            &db,
            "SELECT evidence FROM metadata_identity_history WHERE seq=1"
        ),
        saved
    );
    assert_eq!(
        col(
            &db,
            "SELECT CAST(count(*) AS TEXT) FROM metadata_identity_suppressions"
        ),
        "0"
    );
}
#[test]
fn source_aba_and_personal_receipts_are_fenced_but_enrichment_is_not() {
    let (db, r) = seed();
    let p = candidate(&db, &r);
    assert!(p.can_confirm());
    replace(
        &db,
        "UPDATE catalog_sources SET payload=json_set(payload,'$.cover','picture')",
    );
    assert_eq!(candidate(&db, &r), p);
    replace(
        &db,
        "INSERT INTO personal_rating_values(target_key,steps,updated_at,revision) VALUES('other',7,1,1)",
    );
    assert!(decide(&db, &p, Decision::Confirm, &Choices::default(), 100).is_err());
    let p = candidate(&db, &r);
    replace(
        &db,
        "UPDATE catalog_sources SET payload=json_set(payload,'$.title','TEMP'); UPDATE catalog_sources SET payload=json_set(payload,'$.title','Song')",
    );
    assert!(candidate(&db, &r).stale);
    assert!(decide(&db, &p, Decision::Reject, &Choices::default(), 100).is_err());
}
#[test]
fn reject_is_not_detach_and_attachment_keeps_original_target() {
    let (db, r) = seed();
    let p = candidate(&db, &r);
    decide(&db, &p, Decision::Reject, &Choices::default(), 105).unwrap();
    assert_eq!(linked(&db), "unresolved");
    let r = Request {
        origin: Origin::Candidate {
            id: "c".into(),
            revision: 2,
        },
        ..r
    };
    let p = candidate(&db, &r);
    assert!(!p.can_reject());
    assert!(p.can_confirm());
    assert_eq!(p.evidence["suppressed"], true);
    replace(
        &db,
        "INSERT INTO identity_targets VALUES('old','internal','release','old','Old');INSERT INTO metadata_identity_refs VALUES('qq','release','native','202','old');UPDATE metadata_identity_links SET state='confirmed',target_id='old',revision=1;UPDATE metadata_identity_candidates SET payload=json_set(payload,'$.linkRevision',1);",
    );
    let req = Request {
        link_revision: 1,
        ..r
    };
    let p = candidate(&db, &req);
    assert!(p.attach);
    decide(&db, &p, Decision::Attach, &Choices::default(), 106).unwrap();
    let i = id::detail(&db, "a").unwrap();
    assert_eq!(i.link.unwrap().target_id.as_deref(), Some("old"));
    assert_eq!(i.references.len(), 2);
    assert_eq!(
        col(
            &db,
            "SELECT CAST(count(*) AS TEXT) FROM personal_preference_history"
        ),
        "0"
    );
}
#[test]
fn namespaces_and_historical_target_changes_do_not_merge_by_name() {
    let (db, r) = seed();
    replace(
        &db,
        "INSERT INTO identity_targets VALUES('one','internal','release','one','Album');INSERT INTO metadata_identity_refs VALUES('ncm','release','native','901','one'),('ncm','release','native','902','one')",
    );
    let p = candidate(&db, &r);
    assert!(!p.can_confirm() && p.can_reject());
    assert_eq!(p.conflicts, ["conflicting_ids_in_same_namespace"]);
    assert!(decide(&db, &p, Decision::Confirm, &Choices::default(), 99).is_err());
    replace(&db, "DELETE FROM metadata_identity_refs WHERE value='902'");
    decide(
        &db,
        &candidate(&db, &r),
        Decision::Confirm,
        &Choices::default(),
        100,
    )
    .unwrap();
    id::detach(&db, "l", 1, 101).unwrap();
    replace(&db, "DELETE FROM metadata_identity_refs");
    let h = id::history(&db, "a", 0, 6).unwrap();
    let p = candidate(
        &db,
        &Request {
            entity: "a".into(),
            origin: Origin::History {
                seq: 1,
                input_version: h.input_version,
            },
            link_revision: 2,
        },
    );
    assert!(!p.can_confirm());
    assert!(p.conflicts.contains(&"history_references_changed".into()));
}

#[test]
fn persisted_legacy_candidate_is_rechecked_against_12_unfenced_edits() {
    let (dir, req) = {
        let (db, req) = seed();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("profile.sqlite");
        db.read(|c| {
            c.execute("VACUUM INTO ?", [file.to_string_lossy().as_ref()])?;
            Ok(())
        })
        .unwrap();
        (dir, req)
    };
    let schema12 = dir.path().join("profile.sqlite");
    {
        let c = rusqlite::Connection::open(&schema12).unwrap();
        let names=c.prepare("SELECT name FROM sqlite_master WHERE type='trigger' AND (name LIKE 'identity_input_%' OR name LIKE 'metadata_graph_%' OR name LIKE 'metadata_schedule_%')").unwrap().query_map([],|r|r.get::<_,String>(0)).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
        for n in names {
            assert!(n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'));
            c.execute_batch(&format!("DROP TRIGGER {n}")).unwrap();
        }
        c.execute_batch("DROP VIEW native_imported_history_catalog; DROP VIEW native_metadata_history_catalog; DROP VIEW native_metadata_auto_barrier; DROP TABLE metadata_history_imports; DROP TABLE metadata_history_sequences; DROP TABLE catalog_imports; DROP TABLE catalog_import_members; DROP INDEX metadata_identification_schedule_dirty; DROP TABLE identity_input_import_guard; DROP TABLE music_exploration_state; DROP INDEX music_exploration_sets_owner; DELETE FROM browse_revisions WHERE scope='metadataTasks'; PRAGMA user_version=12; INSERT INTO catalog_import_rows SELECT 'fixture','catalog_sources',json_array(id),json_array(id,source_key,provider,track_id,recording_id,release_id,album_key,payload,availability) FROM catalog_sources").unwrap();
    }
    let clean = dir.path().join("untouched.sqlite");
    std::fs::copy(&schema12, &clean).unwrap();
    let c = rusqlite::Connection::open(&schema12).unwrap();
    c.execute(
        "UPDATE catalog_sources SET payload=json_set(payload,'$.duration',73)",
        [],
    )
    .unwrap();
    drop(c);
    let c = rusqlite::Connection::open(&clean).unwrap();
    c.execute(
        "UPDATE catalog_sources SET payload=json_set(payload,'$.cover','elsewhere')",
        [],
    )
    .unwrap();
    drop(c);
    let clean = TwilightDb::open(&clean).unwrap();
    assert!(candidate(&clean, &req).can_confirm());
    let changed = TwilightDb::open(&schema12).unwrap();
    assert!(candidate(&changed, &req).stale);
}
#[test]
fn normalized_snapshots_do_not_invalidate_equivalent_numeric_and_credit_content() {
    let (db, _) = seed();
    replace(
        &db,
        r#"UPDATE catalog_sources SET payload='{"artists":[{"name":"Singer","id":1}],"duration":23,"artist":"A","title":"Song"}'"#,
    );
    let first = id::history(&db, "a", 0, 6).unwrap().input_version;
    replace(
        &db,
        r#"UPDATE catalog_sources SET payload='{"artists":[{"id":1.0,"name":"Singer"}],"title":"Song","artist":"A","duration":23.0,"cover":"new picture"}'"#,
    );
    assert_eq!(id::history(&db, "a", 0, 6).unwrap().input_version, first);
    replace(
        &db,
        r#"UPDATE catalog_sources SET payload=json_set(payload,'$.artists[0].id',3)"#,
    );
    assert_ne!(id::history(&db, "a", 0, 6).unwrap().input_version, first);
}
#[test]
fn matcher_uses_utf16_and_original_64_source_cap() {
    let (db, _) = seed();
    db.write(|c|{let mut add=c.prepare("INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,release_id,album_key,payload,availability) VALUES(?1,?2,'qq',?1,'r','a','k',?3,'indexed')")?;
 for i in 0..78 {let key=format!("src_{i:03}");let payload=json!({"title":"🌖".repeat(20000),"artist":"A"});add.execute(rusqlite::params![key,json!(["qq",key]).to_string(),payload.to_string()])?;}Ok(())}).unwrap();
    let series = |db: &TwilightDb| {
        let h = id::history(db, "a", 0, 6).unwrap();
        serde_json::from_str::<serde_json::Value>(&h.input_version).unwrap()[4]
            .as_array()
            .unwrap()
            .clone()
    };
    assert_eq!(
        series(&db),
        [
            json!("s"),
            json!("src_000"),
            json!("src_001"),
            json!("src_002")
        ],
        "matcher and its legacy tag copy each count 40,000 UTF-16 units, not scalar values"
    );
    replace(&db, "UPDATE catalog_sources SET payload='{}'");
    assert_eq!(series(&db).len(), 64);
}
