//! The inline presenter uses the original revision-fenced graph owner, including its soft delete.
use serde_json::{Value, json};
use twilight_db::{
    DbError, TwilightDb, exploration_store,
    metadata_work::{self, Command},
};
fn read(db: &TwilightDb, op: &str, q: Value) -> Value {
    metadata_work::execute(db, Command::ExplorationDetailRead, json!([op, q, {}])).unwrap()
}
fn write(db: &TwilightDb, op: &str, q: Value) -> Result<Value, DbError> {
    metadata_work::execute(db, Command::ExplorationPerformance, json!([op, q]))
}
fn rev(db: &TwilightDb) -> i64 {
    db.read(|c| {
        Ok(c.query_row(
            "SELECT revision FROM music_exploration_state WHERE id=1",
            [],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}
fn order(db: &TwilightDb, id: &str) -> Vec<String> {
    let p = read(
        db,
        "relations",
        json!({"entityId":id,"direction":"both","scope":"catalog","limit":100,"offset":0}),
    );
    let mut list: Vec<_> = p["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| {
            i["relation"]["kind"] == "performance_recording" && i["relation"]["origin"] == "manual"
        })
        .map(|i| {
            (
                i["relation"]["order"].as_i64().unwrap(),
                i["entity"]["id"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    list.sort();
    list.into_iter().map(|(_, v)| v).collect()
}
#[test]
fn manual_occurrences_survive_restart_stale_and_failed_writes_rollback_delete_only_owned_set() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("performances.db");
    let db = TwilightDb::open(&path).unwrap();
    db.write(|tx|{tx.execute_batch("INSERT INTO catalog_entities VALUES('w','work','Echo','','source'),('w2','work','Echo','','source'),('a','recording','Studio · II','Artist','source'),('b','recording','Studio · II','Artist','source'); INSERT INTO music_exploration_refs SELECT 'mb',kind,'id',id,id FROM catalog_entities WHERE id IN ('a','b','w','w2');")?;Ok(())}).unwrap();
    let saved=write(&db,"save",json!({"workId":"w","title":"First night","recordingIds":["b","a","b"],"revision":rev(&db)})).unwrap();
    let id = saved["entity"]["id"].as_str().unwrap().to_owned();
    assert_eq!(order(&db, &id), ["b", "a", "b"]);
    let before = rev(&db);
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(order(&db, &id), ["b", "a", "b"]);
    let save = |r: i64| json!({"id":id,"workId":"w2","title":"Second night","recordingIds":["a","b"],"revision":r});
    db.write(|tx|{tx.execute("INSERT INTO music_exploration_sets VALUES('other','w','provider','credits',1,0,'provider')",[])?;tx.execute("INSERT INTO music_exploration_relations VALUES('receipt','other','w',?1,'work_performance',0,'{}')",[&id])?;Ok(())}).unwrap();
    assert!(matches!(
        write(&db, "save", save(before)),
        Err(DbError::ExplorationChanged)
    ));
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_relation BEFORE INSERT ON music_exploration_relations WHEN NEW.to_id='b' BEGIN SELECT RAISE(ABORT,'unavailable');END")?;Ok(())}).unwrap();
    let old = rev(&db);
    assert!(write(&db, "save", save(old)).is_err());
    assert_eq!(rev(&db), old);
    assert_eq!(order(&db, &id), ["b", "a", "b"]);
    assert_eq!(
        read(&db, "detail", json!({"entityId":id}))["entity"]["title"],
        "First night"
    );
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_relation")?;
        Ok(())
    })
    .unwrap();
    let changed = write(&db, "save", save(rev(&db))).unwrap();
    assert_eq!(changed["entity"]["title"], "Second night");
    assert_eq!(order(&db, &id), ["a", "b"]);
    let edges = read(
        &db,
        "relations",
        json!({"entityId":id,"scope":"catalog","direction":"both"}),
    );
    assert!(
        edges["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["relation"]["origin"] == "manual" && i["entity"]["id"] == "w2")
    );
    assert!(matches!(
        write(&db, "delete", json!({"id":id,"revision":old})),
        Err(DbError::ExplorationChanged)
    ));
    assert_eq!(
        write(&db, "delete", json!({"id":id,"revision":rev(&db)})).unwrap(),
        true
    );
    drop(db);
    let db = TwilightDb::open(path).unwrap();
    assert_eq!(
        read(&db, "detail", json!({"entityId":id}))["entity"]["id"],
        id
    );
    assert!(order(&db, &id).is_empty());
    assert_eq!(
        db.read(|c| Ok(c.query_row(
            "SELECT count(*) FROM music_exploration_relations WHERE id='receipt'",
            [],
            |r| r.get::<_, i64>(0)
        )?))
        .unwrap(),
        1
    );
    assert!(write(&db, "save", save(rev(&db))).is_err());
    assert_eq!(
        write(&db, "delete", json!({"id":id,"revision":rev(&db)})).unwrap(),
        false
    );
    exploration_store::save_performance(&db, "w", Some("legacy"), "Existing", &["a".into()])
        .unwrap();
    write(&db,"save",json!({"id":"legacy","workId":"w","title":"Edited","recordingIds":["a","a"],"revision":rev(&db)})).unwrap();
    assert_eq!(order(&db, "legacy"), ["a", "a"]);
    assert_eq!(
        db.read(|c| Ok(c.query_row(
            "SELECT count(*) FROM music_exploration_sets WHERE owner_id='legacy'",
            [],
            |r| r.get::<_, i64>(0)
        )?))
        .unwrap(),
        1
    );
    exploration_store::save_performance(
        &db,
        "w",
        Some("legacy"),
        "Workbench",
        &["a".into(), "a".into(), "b".into()],
    )
    .unwrap();
    assert_eq!(order(&db, "legacy"), ["a", "a", "b"]);
    assert!(exploration_store::delete_performance(&db, "legacy").unwrap());
    assert_eq!(
        read(&db, "detail", json!({"entityId":"legacy"}))["entity"]["id"],
        "legacy"
    );
    assert!(order(&db, "legacy").is_empty());
}
