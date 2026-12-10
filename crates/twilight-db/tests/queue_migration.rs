use rusqlite::{Connection, params};
use serde_json::json;
use twilight_db::{TwilightDb, queue::*, sync_from_legacy_userdata};

fn fixture(root: &std::path::Path) -> Connection {
    let sql = Connection::open(root.join("music-library.sqlite")).unwrap();
    sql.execute_batch("CREATE TABLE queues(id TEXT PRIMARY KEY,revision INTEGER,created_at INTEGER,selected_entry TEXT,ordering TEXT,total_count INTEGER,state TEXT,play_mode TEXT); CREATE TABLE queue_entries(queue_id TEXT,position INTEGER,entry_id TEXT,track_id TEXT,original_position INTEGER); CREATE TABLE queue_snapshots(queue_id TEXT,entry_id TEXT,payload TEXT); CREATE TABLE queue_history(id INTEGER PRIMARY KEY,queue_id TEXT,revision INTEGER,kind TEXT,payload TEXT); CREATE TABLE queue_history_entries(history_id INTEGER,position INTEGER,original_position INTEGER,entry_id TEXT,track_id TEXT,snapshot TEXT); INSERT INTO queues VALUES('legacy-q',7,100,'e0','original',3,'ready','repeat'); INSERT INTO queue_entries VALUES('legacy-q',0,'e0','same',0),('legacy-q',1,'e2','same',1),('legacy-q',2,'e3','other',2);").unwrap();
    for (id, revision, kind, payload) in [
        (
            1,
            6,
            "insert",
            json!({"previousHistoryId":null,"total":3,"order":"original","playMode":"listLoop","selectedEntryId":"e0","entryIds":["e3"]}),
        ),
        (
            2,
            7,
            "remove",
            json!({"previousHistoryId":1,"total":4,"order":"original","playMode":"repeat","selectedEntryId":"e1"}),
        ),
    ] {
        sql.execute(
            "INSERT INTO queue_history VALUES(?1,'legacy-q',?2,?3,?4)",
            params![id, revision, kind, payload.to_string()],
        )
        .unwrap();
    }
    sql.execute(
        "INSERT INTO queue_history_entries VALUES(2,1,1,'e1','remote',?1)",
        [json!({"id":"remote","source":"qq","title":"Missing remote","filePath":""}).to_string()],
    )
    .unwrap();
    sql
}
fn ids(db: &TwilightDb, id: &str) -> Vec<String> {
    read_queue_page(db, id, 0, 200)
        .unwrap()
        .items
        .into_iter()
        .map(|e| e.entry_id)
        .collect()
}

#[test]
fn imported_undo_chain_maps_colliding_history_ids_retains_snapshots_and_restarts() {
    let root = tempfile::tempdir().unwrap();
    let _source = fixture(root.path());
    let target = tempfile::tempdir().unwrap();
    let path = target.path().join("db.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let other = create_library_queue(
        &db,
        Some("other"),
        &[QueueInsertItem {
            track_id: "unrelated".into(),
            snapshot_json: None,
        }],
        QueueOrder::Original,
        Some(QueuePlayMode::Sequential),
        Some(0),
        "test",
        None,
    )
    .unwrap();
    edit_library_queue(&db, "other", other.revision, LibraryQueueEdit::Clear).unwrap();
    assert_eq!(
        sync_from_legacy_userdata(&db, Some(root.path()))
            .unwrap()
            .queues_synced,
        1
    );
    let history=db.read(|conn|Ok(conn.query_row("SELECT local_id FROM legacy_queue_history_ids WHERE queue_id='legacy-q' AND source_id=1",[],|r|r.get::<_,i64>(0))?)).unwrap();
    assert_ne!(history, 1);
    assert_eq!(
        get_queue_snapshot(&db, "legacy-q").unwrap().play_mode,
        Some(QueuePlayMode::RepeatOne)
    );
    let before = get_queue_snapshot(&db, "legacy-q").unwrap();
    let first =
        edit_library_queue(&db, "legacy-q", before.revision, LibraryQueueEdit::Undo).unwrap();
    assert_eq!(ids(&db, "legacy-q"), ["e0", "e1", "e2", "e3"]);
    assert_eq!(first.queue.play_mode, Some(QueuePlayMode::RepeatOne));
    assert_eq!(first.queue.selected_entry_id.as_deref(), Some("e1"));
    assert!(
        read_queue_page(&db, "legacy-q", 1, 1).unwrap().items[0]
            .snapshot_json
            .as_ref()
            .unwrap()
            .contains("Missing remote")
    );
    drop(db);
    let db = TwilightDb::open(path).unwrap();
    assert_eq!(
        sync_from_legacy_userdata(&db, Some(root.path()))
            .unwrap()
            .queues_synced,
        0,
        "unchanged source never reinstates an undone queue"
    );
    let second = edit_library_queue(
        &db,
        "legacy-q",
        first.queue.revision,
        LibraryQueueEdit::Undo,
    )
    .unwrap();
    assert_eq!(ids(&db, "legacy-q"), ["e0", "e1", "e2"]);
    assert_eq!(second.queue.play_mode, Some(QueuePlayMode::Loop));
    assert_eq!(second.queue.selected_entry_id.as_deref(), Some("e0"));
    assert!(
        edit_library_queue(
            &db,
            "legacy-q",
            second.queue.revision,
            LibraryQueueEdit::Undo
        )
        .is_err()
    );
    let other = get_queue_snapshot(&db, "other").unwrap();
    edit_library_queue(&db, "other", other.revision, LibraryQueueEdit::Undo).unwrap();
    assert_eq!(ids(&db, "other").len(), 1);
}

#[test]
fn failed_history_import_rolls_back_and_changed_source_cannot_overwrite_local_edits() {
    let root = tempfile::tempdir().unwrap();
    let sql = fixture(root.path());
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_history_import BEFORE INSERT ON queue_history_entries BEGIN SELECT RAISE(ABORT,'history write failed');END")?;Ok(())}).unwrap();
    assert!(sync_from_legacy_userdata(&db, Some(root.path())).is_err());
    assert!(get_queue_snapshot(&db, "legacy-q").is_err());
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_history_import")?;
        assert_eq!(
            tx.query_row("SELECT COUNT(*) FROM legacy_queue_imports", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    })
    .unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    let before = get_queue_snapshot(&db, "legacy-q").unwrap();
    let cleared =
        edit_library_queue(&db, "legacy-q", before.revision, LibraryQueueEdit::Clear).unwrap();
    sql.execute("UPDATE queues SET revision=10000", []).unwrap();
    assert!(sync_from_legacy_userdata(&db, Some(root.path())).is_err());
    assert_eq!(get_queue_snapshot(&db, "legacy-q").unwrap(), cleared.queue);
    sql.execute("UPDATE queues SET revision=7", []).unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    assert_eq!(get_queue_snapshot(&db, "legacy-q").unwrap(), cleared.queue);
}

#[test]
fn unchanged_old_import_acquires_history_without_replacing_occurrences_or_revision() {
    let root = tempfile::tempdir().unwrap();
    let sql = fixture(root.path());
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{tx.execute_batch("INSERT INTO queues(id,state,ordering,play_mode,selected_entry,total_count,revision,source_kind,created_at,updated_at) VALUES('legacy-q','ready','original','repeat_one','e0',3,7,'legacy',100,200); INSERT INTO queue_entries VALUES('legacy-q',0,0,'e0','same'),('legacy-q',1,1,'e2','same'),('legacy-q',2,2,'e3','other');")?;Ok(())}).unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    assert_eq!(get_queue_snapshot(&db, "legacy-q").unwrap().revision, 7);
    sql.execute_batch("DELETE FROM queues; DELETE FROM queue_entries; DELETE FROM queue_history; DELETE FROM queue_history_entries;").unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    assert!(get_queue_snapshot(&db, "legacy-q").is_err());
    db.read(|conn| {
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM queue_history", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    })
    .unwrap();
}
