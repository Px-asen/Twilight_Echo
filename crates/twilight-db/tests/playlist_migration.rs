use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::fs;
use twilight_db::{
    TwilightDb, legacy_sync::sync_from_legacy_userdata, personal::*, playlist_lifecycle::*,
    playlist_migration::*,
};

fn list(id: &str, ids: &[&str]) -> Value {
    json!({"id":id,"name":id,"trackIds":ids,"createdAt":"2026-01-02T03:04:05.123Z","updatedAt":"2026-01-03T11:04:05.456+08:00"})
}
fn write_json(root: &std::path::Path, revision: i64, lists: &[Value]) {
    fs::write(
        root.join("playlists.json"),
        json!({"version":2,"revision":revision,"savedAt":"2026-01-03T03:04:05.456Z","data":lists})
            .to_string(),
    )
    .unwrap();
}
fn sql_source(root: &std::path::Path, revision: i64, lists: &[Value]) -> Connection {
    let conn = Connection::open(root.join("music-library.sqlite")).unwrap();
    conn.execute_batch("CREATE TABLE IF NOT EXISTS personal_preference_playlists(id INTEGER PRIMARY KEY,revision INTEGER,saved_at TEXT,payload TEXT,legacy_revision INTEGER,default_id TEXT,migration_receipt TEXT);").unwrap();
    conn.execute("INSERT OR REPLACE INTO personal_preference_playlists VALUES(1,?1,'2026-01-03T03:04:05.456Z',?2,1,'favorites','{}')",params![revision,serde_json::to_string(lists).unwrap()]).unwrap();
    conn
}
fn header(db: &TwilightDb, id: &str) -> twilight_db::PlaylistRecord {
    list_playlists(db)
        .unwrap()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap()
}

#[test]
fn current_documents_preserve_members_sources_dates_and_external_occurrences() {
    let root = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let path = target.path().join("twilight.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let favorites = list("favorites", &["missing"]);
    let mut manual = list("manual", &["local:one", "qq:2", "local:one", "missing"]);
    manual["trackSnapshots"] = json!({"local:one":{"id":"local:one","title":"中文 / English","duration":45.125,"source":"local","filePath":"D:\\Music\\一.flac","cueRange":{"startMs":10,"endMs":50}},"qq:2":{"id":"qq:2","source":"qq","title":"Online","filePath":"","ratingSteps":null}});
    manual["cover"] = json!("data:image/png;base64,AA==");
    let mut aggregate = list("aggregate", &["qq:2", "ncm:3"]);
    aggregate["kind"] = json!("aggregate");
    aggregate["pinnedAt"] = json!("2026-11-20T00:00:00.001Z");
    aggregate["hiddenSources"] = json!(["qq"]);
    aggregate["variantPreferences"] = json!({"qq:2":"ncm"});
    let mut imported = list("import", &["stale-legacy-id"]);
    let external = json!({"version":1,"source":{"kind":"platform","label":"QQ 音乐","platform":"qq","playlistId":"123","url":"https://y.qq.com/playlist/123"},"generation":"generation","refreshGeneration":"refresh","membershipRevision":7,"importedAt":"2026-01-03T03:04:05.456Z","complete":false,"expectedTotal":9,"readError":"断网","entries":[
        {"entryId":"e-one","position":0,"revision":4,"original":{"title":"Same","locations":["one","alternate"]},"manualBinding":{"id":"qq:2","source":"qq"},"resolution":{"state":"streaming","track":{"id":"qq:2","source":"qq","title":"Same","duration":125.5,"filePath":""}}},
        {"entryId":"e-two","position":1,"revision":0,"original":{"title":"Same"},"resolution":{"state":"streaming","track":{"id":"qq:2","source":"qq","title":"Same","filePath":""}}},
        {"entryId":"e-missing","position":2,"revision":2,"original":{"title":"未匹配"},"resolution":{"state":"ambiguous","message":"待选择"}}
    ]});
    imported["imported"] = external.clone();
    let lists = vec![favorites, manual, aggregate, imported];
    let source = sql_source(root.path(), 1024, &lists);
    write_json(root.path(), 9999, &[list("manual", &["WRONG"])]);
    assert_eq!(
        sync_from_legacy_userdata(&db, Some(root.path()))
            .unwrap()
            .playlists_synced,
        4
    );
    let items = get_playlist_items(&db, "manual").unwrap();
    assert_eq!(
        items
            .iter()
            .map(|i| i.track_id.as_str())
            .collect::<Vec<_>>(),
        ["local:one", "qq:2", "local:one", "missing"]
    );
    assert_ne!(items[0].entry_id, items[2].entry_id);
    assert_eq!(items[1].source, "qq");
    assert_eq!(
        serde_json::from_str::<Value>(items[0].snapshot_json.as_ref().unwrap()).unwrap()["cueRange"]
            ["startMs"],
        10
    );
    assert_eq!(header(&db, "manual").updated_at, 1767409445456);
    db.read(|c| {
        assert_eq!(
            c.query_row(
                "SELECT created_at FROM playlists WHERE id='manual'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            1767323045123
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(
        header(&db, "manual").revision,
        1,
        "local revision starts independently of envelope 1024"
    );
    assert!(header(&db, "favorites").is_favorites_backing);
    assert_eq!(header(&db, "aggregate").kind, "aggregate");
    let metadata: Value = serde_json::from_str(&header(&db, "aggregate").metadata_json).unwrap();
    assert_eq!(metadata["hiddenSources"], json!(["qq"]));
    assert_eq!(metadata["variantPreferences"]["qq:2"], "ncm");
    let entries = get_playlist_items(&db, "import").unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].entry_id, "e-one");
    assert_eq!(entries[1].track_id, "qq:2");
    assert_eq!(entries[2].source, "playlist-import");
    for (entry, original) in entries.iter().zip(external["entries"].as_array().unwrap()) {
        assert_eq!(
            serde_json::from_str::<Value>(entry.external_entry_json.as_ref().unwrap()).unwrap(),
            *original
        );
    }
    let copied = mutate_playlist(
        &db,
        &PlaylistMutation::Copy {
            id: "import".into(),
            name: "副本".into(),
        },
        None,
    )
    .unwrap();
    assert_eq!(
        header(&db, &copied).metadata_json,
        header(&db, "import").metadata_json
    );
    let copied_items = get_playlist_items(&db, &copied).unwrap();
    assert_eq!(copied_items.len(), 3);
    assert_eq!(
        copied_items[0].entry_id, entries[0].entry_id,
        "whole external playlist copy retains its internal occurrence identity as in the source"
    );
    assert_eq!(migrate_from_userdata(&db, root.path()).unwrap().applied, 0);
    assert_eq!(get_playlist_items(&db, "manual").unwrap(), items);
    assert_eq!(
        source
            .query_row(
                "SELECT payload FROM personal_preference_playlists",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        serde_json::to_string(&lists).unwrap()
    );
    drop(db);
    let reopened = TwilightDb::open(&path).unwrap();
    assert_eq!(get_playlist_items(&reopened, "manual").unwrap(), items);
}

#[test]
fn choosing_source_retains_a_restart_safe_recovery_and_rejects_stale_restore() {
    let root = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let path = target.path().join("twilight.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let mut lists = vec![list("a", &["one", "one"])];
    write_json(root.path(), 1, &lists);
    migrate_from_userdata(&db, root.path()).unwrap();
    mutate_playlist(
        &db,
        &PlaylistMutation::Rename {
            id: "a".into(),
            name: "我的版本".into(),
        },
        None,
    )
    .unwrap();
    let before = get_playlist_items(&db, "a").unwrap();
    lists[0]["name"] = json!("原版版本");
    lists[0]["trackIds"] = json!(["two"]);
    write_json(root.path(), 2, &lists);
    migrate_from_userdata(&db, root.path()).unwrap();
    let conflict = conflicts(&db).unwrap().pop().unwrap();
    let recovery = resolve_conflict(&db, &conflict, PlaylistConflictResolution::UseSource)
        .unwrap()
        .unwrap();
    assert_eq!(header(&db, "a").name, "原版版本");
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert!(replacements(&db).unwrap()[0].can_restore);
    restore_replacement(&db, recovery).unwrap();
    assert_eq!(header(&db, "a").name, "我的版本");
    assert_eq!(get_playlist_items(&db, "a").unwrap(), before);
    assert!(restore_replacement(&db, recovery).is_err());
    lists[0]["name"] = json!("再次变动");
    write_json(root.path(), 3, &lists);
    migrate_from_userdata(&db, root.path()).unwrap();
    assert_eq!(header(&db, "a").name, "我的版本");
}

#[test]
fn replacement_cannot_undo_subsequent_local_changes() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let mut lists = vec![list("a", &["one", "one"])];
    write_json(root.path(), 1, &lists);
    migrate_from_userdata(&db, root.path()).unwrap();
    let rename = |name: &str| {
        mutate_playlist(
            &db,
            &PlaylistMutation::Rename {
                id: "a".into(),
                name: name.into(),
            },
            None,
        )
        .unwrap();
    };
    rename("修改前");
    lists[0]["trackIds"] = json!(["two"]);
    write_json(root.path(), 2, &lists);
    migrate_from_userdata(&db, root.path()).unwrap();
    let token = conflicts(&db).unwrap().pop().unwrap();
    let recovery = resolve_conflict(&db, &token, PlaylistConflictResolution::UseSource)
        .unwrap()
        .unwrap();
    rename("替换后修改");
    let before = header(&db, "a");
    let items = get_playlist_items(&db, "a").unwrap();
    assert!(!replacements(&db).unwrap()[0].can_restore);
    assert!(restore_replacement(&db, recovery).is_err());
    assert_eq!(header(&db, "a").name, "替换后修改");
    assert_eq!(header(&db, "a").revision, before.revision);
    assert_eq!(get_playlist_items(&db, "a").unwrap(), items);
}

#[test]
fn conflict_tokens_preserve_local_changes_deletion_and_retry_without_comparing_revision_domains() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let mut lists = vec![
        list("a", &["one", "two", "one"]),
        list("b", &["other"]),
        list("c", &[]),
        list("d", &[]),
    ];
    write_json(root.path(), 100, &lists);
    assert_eq!(migrate_from_userdata(&db, root.path()).unwrap().applied, 4);
    let before = get_playlist_items(&db, "a").unwrap();
    mutate_playlist(
        &db,
        &PlaylistMutation::Rename {
            id: "b".into(),
            name: "本地修改".into(),
        },
        None,
    )
    .unwrap();
    mutate_playlist(&db, &PlaylistMutation::Delete { id: "d".into() }, None).unwrap();
    lists[0]["trackIds"] = json!(["two", "one", "one", "new"]);
    lists[0]["cover"] = Value::Null;
    lists[1]["name"] = json!("源端修改");
    lists[3]["name"] = json!("源端未删除");
    lists.remove(2);
    write_json(root.path(), 9999, &lists);
    let report = migrate_from_userdata(&db, root.path()).unwrap();
    assert_eq!(
        (report.applied, report.removed, report.conflicts),
        (1, 1, 2)
    );
    assert_eq!(header(&db, "b").name, "本地修改");
    assert!(
        !list_playlists(&db)
            .unwrap()
            .iter()
            .any(|p| p.id == "c" || p.id == "d")
    );
    let after = get_playlist_items(&db, "a").unwrap();
    assert_eq!(after[0].entry_id, before[1].entry_id);
    assert_eq!(after[1].entry_id, before[0].entry_id);
    assert_eq!(after[2].entry_id, before[2].entry_id);
    let conflict = conflicts(&db)
        .unwrap()
        .into_iter()
        .find(|c| c.playlist_id == "b")
        .unwrap();
    mutate_playlist(
        &db,
        &PlaylistMutation::Rename {
            id: "b".into(),
            name: "稍后修改".into(),
        },
        None,
    )
    .unwrap();
    assert!(resolve_conflict(&db, &conflict, PlaylistConflictResolution::UseSource).is_err());
    let current = conflicts(&db)
        .unwrap()
        .into_iter()
        .find(|c| c.playlist_id == "b")
        .unwrap();
    resolve_conflict(&db, &current, PlaylistConflictResolution::KeepLocal).unwrap();
    let deleted = conflicts(&db).unwrap().pop().unwrap();
    resolve_conflict(&db, &deleted, PlaylistConflictResolution::UseSource).unwrap();
    assert_eq!(header(&db, "d").name, "源端未删除");
    lists[1]["name"] = json!("源端再次修改");
    write_json(root.path(), 10000, &lists);
    assert_eq!(
        migrate_from_userdata(&db, root.path()).unwrap().conflicts,
        0
    );
    assert_eq!(header(&db, "b").name, "稍后修改");
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER reject_migration BEFORE INSERT ON playlist_items WHEN new.track_id='reject' BEGIN SELECT RAISE(ABORT,'write failed'); END;")?;Ok(())}).unwrap();
    lists[0]["trackIds"] = json!(["reject"]);
    write_json(root.path(), 10001, &lists);
    assert!(migrate_from_userdata(&db, root.path()).is_err());
    assert_eq!(get_playlist_items(&db, "a").unwrap(), after);
    db.read(|c| {
        assert_eq!(
            c.query_row(
                "SELECT source_revision FROM legacy_playlist_sources",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            10000
        );
        Ok(())
    })
    .unwrap();
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_migration")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(migrate_from_userdata(&db, root.path()).unwrap().applied, 1);
    lists[0]["trackSnapshots"] = json!({"reject":{"id":"different"}});
    write_json(root.path(), 10002, &lists);
    assert!(migrate_from_userdata(&db, root.path()).is_err());
}

#[test]
fn schema_v1_upgrade_is_atomic_and_sqlite_authority_never_falls_back_to_stale_json() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("twilight.sqlite");
    let conn = Connection::open(&path).unwrap();
    // A real v1 database has the genre graph, exclusions and tracks tables too.
    // The former partial mock stopped representing that shipped schema as later migrations grew.
    conn.execute_batch(include_str!("fixtures/schema_v1.sql")).unwrap();
    conn.execute_batch("PRAGMA user_version=1; INSERT INTO playlists VALUES('retained','保留','manual','',NULL,0,NULL,NULL,7,1,2);").unwrap();
    drop(conn);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(header(&db, "retained").revision, 7);
    assert_eq!(header(&db, "retained").metadata_json, "{}");
    let source = tempfile::tempdir().unwrap();
    let sql = sql_source(source.path(), 1, &[list("favorites", &[])]);
    write_json(source.path(), 100, &[list("WRONG", &[])]);
    assert_eq!(
        migrate_from_userdata(&db, source.path()).unwrap().applied,
        1
    );
    sql.execute("DELETE FROM personal_preference_playlists", [])
        .unwrap();
    assert!(migrate_from_userdata(&db, source.path()).is_err());
    assert!(!list_playlists(&db).unwrap().iter().any(|p| p.id == "WRONG"));
    drop(db);
    assert_eq!(
        Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        twilight_db::schema::SCHEMA_VERSION
    );
}

#[test]
fn favorites_follow_source_preference_identity_without_losing_offline_private_paths() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let mut favorites = list("favorites", &["qq:old", "missing", "qq:old", "qq:banned"]);
    favorites["trackSnapshots"] = json!({"qq:old":{"id":"qq:old","source":"qq","title":"Existing"},"qq:banned":{"id":"qq:banned","source":"qq"}});
    let sql = sql_source(root.path(), 42, &[favorites]);
    sql.execute_batch("CREATE TABLE catalog_sources(id TEXT,source_key TEXT,provider TEXT,track_id TEXT,recording_id TEXT,payload TEXT); CREATE TABLE personal_preference_values(profile_id TEXT,target_key TEXT,kind TEXT,state TEXT); CREATE TABLE metadata_identity_links(entity_id TEXT,kind TEXT,target_id TEXT,state TEXT); CREATE TABLE metadata_entities(id TEXT,kind TEXT);").unwrap();
    for (id, provider, track, recording, key, payload) in [
        (
            "1",
            "qq",
            "qq:old",
            "r-old",
            json!(["qq", "old"]),
            json!({"id":"qq:old","source":"qq"}),
        ),
        (
            "2",
            "qq",
            "qq:banned",
            "r-ban",
            json!(["qq", "banned"]),
            json!({"id":"qq:banned","source":"qq"}),
        ),
        (
            "3",
            "local",
            "offline",
            "r-off",
            json!(["local","d:/music/offline.flac","part-2",{"startMs":123,"endMs":456}]),
            json!({"id":"offline","source":"local","title":"Offline","filePath":""}),
        ),
    ] {
        sql.execute(
            "INSERT INTO catalog_sources VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                id,
                key.to_string(),
                provider,
                track,
                recording,
                payload.to_string()
            ],
        )
        .unwrap();
    }
    sql.execute("INSERT INTO metadata_identity_links VALUES('r-old','recording','identity-old','confirmed')",[]).unwrap();
    sql.execute(
        "INSERT INTO metadata_entities VALUES('identity-old','recording')",
        [],
    )
    .unwrap();
    for (key, state) in [
        (json!(["identity", "recording", "identity-old"]), "favorite"),
        (json!(["entity", "recording", "r-ban"]), "ban"),
        (json!(["entity", "recording", "r-off"]), "favorite"),
    ] {
        sql.execute(
            "INSERT INTO personal_preference_values VALUES('default',?1,'recording',?2)",
            params![key.to_string(), state],
        )
        .unwrap();
    }
    migrate_from_userdata(&db, root.path()).unwrap();
    let items = get_playlist_items(&db, "favorites").unwrap();
    assert_eq!(
        items
            .iter()
            .map(|p| p.track_id.as_str())
            .collect::<Vec<_>>(),
        ["qq:old", "missing", "qq:old", "offline"]
    );
    let offline: Value = serde_json::from_str(items[3].snapshot_json.as_ref().unwrap()).unwrap();
    assert_eq!(offline["filePath"], "d:/music/offline.flac");
    assert_eq!(offline["subTrack"], "part-2");
    assert_eq!(offline["cueRange"]["startMs"], 123);
}
