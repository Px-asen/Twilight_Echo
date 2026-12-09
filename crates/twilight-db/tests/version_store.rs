use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use twilight_db::{
    TwilightDb,
    legacy_sync::sync_from_legacy_userdata,
    version_catalog::Catalog,
    version_rules::{Operation as Op, Scope},
    version_store as store,
};
fn change(db: &TwilightDb, scope: Scope, op: Op, keys: &[&str], label: &str) -> store::Preview {
    store::preview(
        &store::read(db).unwrap(),
        scope,
        op,
        &keys.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        label,
    )
    .unwrap()
}
fn value(db: &TwilightDb, sql: &str) -> String {
    db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}
fn count(db: &TwilightDb, sql: &str) -> i64 {
    db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}
#[test]
fn preview_commit_projects_stable_manual_ids_and_rolls_back_a_late_failure() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    let db = TwilightDb::open(&file).unwrap();
    db.write(|tx|{tx.execute_batch("INSERT INTO catalog_entities VALUES('rec','recording','same','artist','source'),('phys','release','same','artist','source'),('proj','album_project','same','artist','source');
 INSERT INTO catalog_release_projects VALUES('phys','proj');INSERT INTO catalog_sources VALUES('src','k','local','id','rec','phys','a','{}','indexed');")?;Ok(())}).unwrap();
    let first = change(&db, Scope::Albums, Op::Label, &["a"], "限定");
    let stale = change(&db, Scope::Albums, Op::Label, &["b"], "竞争");
    assert_eq!(count(&db, "SELECT count(*) FROM catalog_versions"), 0);
    assert_eq!(store::confirm(&db, &first).unwrap(), 1);
    assert!(store::confirm(&db, &stale).is_err());
    let id = value(&db, "SELECT entity_id FROM catalog_versions");
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM metadata_identification_inputs WHERE entity_id IN('phys','proj')"
        ),
        2
    );
    assert_eq!(value(&db, "SELECT release_id FROM catalog_sources"), "phys");
    assert_eq!(
        value(&db, "SELECT release FROM catalog_native_bindings"),
        id
    );
    assert_eq!(
        value(
            &db,
            "SELECT identity FROM catalog_entities WHERE id=(SELECT project_id FROM catalog_release_projects WHERE release_id=(SELECT entity_id FROM catalog_versions))"
        ),
        "manual"
    );
    let redo = change(&db, Scope::Albums, Op::Label, &["a"], "新名称");
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_late BEFORE UPDATE ON app_kv_domains WHEN NEW.domain='core:versions' BEGIN SELECT RAISE(ABORT,'not saved');END;")?;Ok(())}).unwrap();
    assert!(store::confirm(&db, &redo).is_err());
    assert_eq!(value(&db, "SELECT label FROM catalog_versions"), "限定");
    assert_eq!(store::read(&db).unwrap().revision, 1);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_late")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(store::confirm(&db, &redo).unwrap(), 2);
    assert_eq!(value(&db, "SELECT entity_id FROM catalog_versions"), id);
    drop(db);
    let db = TwilightDb::open(&file).unwrap();
    assert_eq!(
        store::read(&db).unwrap().graph.albums.versions[0].label,
        "新名称"
    );
    let reset = change(&db, Scope::Albums, Op::Reset, &["a"], "");
    store::confirm(&db, &reset).unwrap();
    assert_eq!(
        value(&db, "SELECT release FROM catalog_native_bindings"),
        "phys"
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM catalog_aliases WHERE namespace='manual.version'"
        ),
        1
    );
}
#[test]
fn importing_core_and_catalog_is_atomic_and_preserves_independent_edits() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("legacy");
    std::fs::create_dir(&src).unwrap();
    let db = TwilightDb::open(dir.path().join("target")).unwrap();
    let core = Connection::open(src.join("core-state.sqlite")).unwrap();
    core.execute_batch("CREATE TABLE core_domain_revisions(domain TEXT PRIMARY KEY,revision INTEGER);INSERT INTO core_domain_revisions VALUES('versions',4);CREATE TABLE core_state(domain TEXT,key TEXT,value TEXT,PRIMARY KEY(domain,key));").unwrap();
    let row = |id: &str, label: &str| {
        json!({"id":id,"label":label,"sources":[id],"preferredSource":null}).to_string()
    };
    core.execute(
        "INSERT INTO core_state VALUES('versions','tracks:versions:a',?)",
        [row("a", "原名")],
    )
    .unwrap();
    let library = Connection::open(src.join("music-library.sqlite")).unwrap();
    library.execute_batch("CREATE TABLE catalog_state(key TEXT PRIMARY KEY,value TEXT);INSERT INTO catalog_state VALUES('revision','1');CREATE TABLE catalog_entities(id TEXT PRIMARY KEY,kind TEXT,title TEXT,artist TEXT,identity TEXT);INSERT INTO catalog_entities VALUES('physical','recording','初始曲名','','source');").unwrap();
    let import = || sync_from_legacy_userdata(&db, Some(&src));
    import().unwrap();
    let rename = change(&db, Scope::Tracks, Op::Label, &["a"], "原生编辑");
    store::confirm(&db, &rename).unwrap();
    core.execute(
        "INSERT INTO core_state VALUES('versions','tracks:versions:b',?)",
        [row("b", "乙")],
    )
    .unwrap();
    core.execute("UPDATE core_domain_revisions SET revision=5", [])
        .unwrap();
    import().unwrap();
    assert_eq!(store::read(&db).unwrap().graph.tracks.versions.len(), 2);
    assert_eq!(
        value(&db, "SELECT label FROM catalog_versions WHERE id='a'"),
        "原生编辑"
    );
    core.execute(
        "UPDATE core_state SET value=? WHERE key='tracks:versions:a'",
        [row("a", "旧端编辑")],
    )
    .unwrap();
    core.execute("UPDATE core_domain_revisions SET revision=6", [])
        .unwrap();
    library
        .execute_batch(
            "UPDATE catalog_entities SET title='外部曲名';UPDATE catalog_state SET value='2';",
        )
        .unwrap();
    assert!(import().is_err());
    assert_eq!(
        value(
            &db,
            "SELECT title FROM catalog_entities WHERE id='physical'"
        ),
        "初始曲名"
    );
    assert_eq!(
        count(&db, "SELECT revision FROM version_import_baselines"),
        5
    );
    core.execute(
        "UPDATE core_state SET value=? WHERE key='tracks:versions:a'",
        [row("a", "原生编辑")],
    )
    .unwrap();
    core.execute("DELETE FROM core_state WHERE key='tracks:versions:b'", [])
        .unwrap();
    import().unwrap();
    assert_eq!(
        value(
            &db,
            "SELECT title FROM catalog_entities WHERE id='physical'"
        ),
        "外部曲名"
    );
    assert_eq!(store::read(&db).unwrap().graph.tracks.versions.len(), 1);
}
#[test]
fn cached_nonmember_manual_and_resolved_sources_remain_distinct_and_play_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("source");
    std::fs::create_dir(&src).unwrap();
    let db = TwilightDb::open(dir.path().join("native")).unwrap();
    let song = |id: &str, name: &str| json!({"id":id,"title":name,"artist":"Singer","album":"One","albumId":"x","source":"test","duration":2.0});
    let retained = song("test:0", "Retained");
    let manual = song("test:1", "Bound");
    let resolved = song("test:2", "Matched");
    let doc = json!([{"id":"p","name":"P","trackIds":[],"trackSnapshots":{"test:0":retained}}]);
    std::fs::write(src.join("playlists.json"), doc.to_string()).unwrap();
    twilight_db::playlist_migration::migrate_from_userdata(&db, &src).unwrap();
    assert_eq!(
        count(&db, "SELECT count(*) FROM version_playlist_sources"),
        1
    );
    db.write(|tx|{
  tx.execute("INSERT INTO playlist_items(playlist_id,entry_id,position,track_id,snapshot_json,external_entry_json,added_at) VALUES('p','e',0,'test:2',?,?,0)",params![resolved.to_string(),json!({"manualBinding":manual,"resolution":{"state":"streaming","track":resolved}}).to_string()])?;Ok(())
 }).unwrap();
    let c = AtomicBool::new(false);
    let cat = Catalog::load(&db, Scope::Tracks, &c).unwrap();
    let rows = cat.page("", None, 0).items;
    assert_eq!(
        rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
        ["Retained", "Bound", "Matched"]
    );
    let album = Catalog::load(&db, Scope::Albums, &c).unwrap();
    let key = album.page("", None, 0).items[0].key.clone();
    let trace = album.playback_plan(&db, &key, &c).unwrap();
    assert_eq!(
        trace
            .iter()
            .map(|(_, v)| v["id"].clone())
            .collect::<Vec<Value>>(),
        [json!("test:0"), json!("test:1"), json!("test:2")]
    );
    let stale = change(
        &db,
        Scope::Tracks,
        Op::PreferSource,
        &[rows[0].key.as_str()],
        "",
    );
    store::confirm(&db, &stale).unwrap();
    assert!(album.details(&db, &key, 0).is_err());
    let cancel = AtomicBool::new(true);
    let current = album.reload(&db, &c).unwrap();
    assert!(current.playback_plan(&db, &key, &cancel).is_err());
}

#[test]
fn saved_rules_follow_binary_row_order_after_reopening_but_keep_live_insertion_order() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("versions.sqlite");
    let db = TwilightDb::open(&file).unwrap();
    // Deterministic source row IDs inserted in reverse lexical order.
    let version = |id: &str| json!({"id":id,"label":id,"preferredSource":null,"sources":[id]});
    let raw =
        json!({"tracks:versions:z":version("z"),"tracks:versions:a":version("a")}).to_string();
    twilight_db::personal::upsert_app_kv_domain(&db, "core:versions", 2, &raw).unwrap();
    let old = store::read(&db).unwrap();
    assert_eq!(old.graph.tracks.versions[0].id, "a");
    let p = store::preview(&old, Scope::Tracks, Op::Label, &["new".into()], "new").unwrap();
    let new_id = p.after().tracks.versions.last().unwrap().id.clone();
    store::confirm(&db, &p).unwrap();
    assert_eq!(
        &store::read(&db)
            .unwrap()
            .graph
            .tracks
            .versions
            .last()
            .unwrap()
            .id,
        &new_id
    );
    drop(db);
    let db = TwilightDb::open(&file).unwrap();
    let new = store::read(&db).unwrap();
    assert!(
        new.graph
            .tracks
            .versions
            .windows(2)
            .all(|w| w[0].id < w[1].id)
    );
}

#[test]
fn disappeared_cached_file_does_not_play_an_unrelated_track_with_the_same_id() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(dir.path().join("cache.sqlite")).unwrap();
    use twilight_db::library::{TrackInput, upsert_tracks};
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "reused".into(),
            source: "local".into(),
            file_path: "D:/new.wav".into(),
            title: "New".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let old = json!({"id":"reused","source":"local","filePath":"D:/old.wav","title":"Old"});
    db.write(|tx| {
        tx.execute(
            "INSERT INTO playlists(id,name,created_at,updated_at) VALUES('p','p',0,0)",
            [],
        )?;
        tx.execute(
            "INSERT INTO version_playlist_sources VALUES('p','reused',1,?)",
            [old.to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    let c = AtomicBool::new(false);
    let cat = Catalog::load(&db, Scope::Tracks, &c).unwrap();
    let key = twilight_db::playlist_migration::source_key(&old).unwrap();
    assert_eq!(cat.page("Old", None, 0).total, 1);
    assert!(
        cat.playback_plan(&db, &key, &c)
            .unwrap_err()
            .to_string()
            .contains("另一个来源")
    );
    assert_eq!(count(&db, "SELECT count(*) FROM queue_entries"), 0);
}

#[test]
fn in_memory_readers_and_commits_share_the_writer_without_reversing_cache_locks() {
    use std::{
        sync::{Arc, Barrier, mpsc},
        thread,
        time::Duration,
    };
    let db = TwilightDb::open_in_memory().unwrap();
    let barrier = Arc::new(Barrier::new(5));
    let (done, rx) = mpsc::channel();
    for i in 0..5 {
        let db = db.clone();
        let barrier = barrier.clone();
        let done = done.clone();
        thread::spawn(move || {
            barrier.wait();
            for n in 0..32 {
                let current = store::read(&db).unwrap();
                if i == 0 {
                    let draft = store::preview(
                        &current,
                        Scope::Tracks,
                        Op::Label,
                        &["one".into()],
                        &format!("v{n}"),
                    )
                    .unwrap();
                    store::confirm(&db, &draft).unwrap();
                }
            }
            done.send(()).unwrap();
        });
    }
    for _ in 0..5 {
        rx.recv_timeout(Duration::from_secs(10))
            .expect("writer and readers completed");
    }
    assert_eq!(
        store::read(&db).unwrap().graph.tracks.versions[0].label,
        "v31"
    );
}
