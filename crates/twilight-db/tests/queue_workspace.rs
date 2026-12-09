use serde_json::json;
use twilight_db::{TwilightDb, queue::*, queue_workspace::*};
fn queue(db: &TwilightDb) -> LibraryQueueSnapshot {
    create_library_queue(
        db,
        None,
        &[
            QueueInsertItem {
                track_id: "a".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "a".into(),
                snapshot_json: None,
            },
        ],
        QueueOrder::Original,
        Some(QueuePlayMode::Loop),
        Some(1),
        "test",
        None,
    )
    .unwrap()
}
fn save(q: &LibraryQueueSnapshot, name: &str, id: Option<String>) -> Edit {
    Edit::Save {
        id,
        name: name.into(),
        reference: QueueReference {
            id: q.id.clone(),
            revision: q.revision,
            entry_id: q.selected_entry_id.clone().unwrap(),
            index: q.index as usize,
        },
        position: 42.,
        play_mode: "listLoop".into(),
    }
}
#[test]
fn sessions_use_source_references_revision_names_and_atomic_failure_contract() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let q = queue(&db);
    let first = edit(&db, 0, save(&q, " Night ", None), 1795168800123).unwrap();
    let id = first.data.sessions[0].id.clone();
    assert_eq!(first.data.sessions[0].name, "Night");
    assert_eq!(
        first.data.sessions[0].library_queue.as_ref().unwrap().id,
        q.id
    );
    assert_eq!(
        first.data.sessions[0].created_at,
        "2026-11-20T10:00:00.123Z"
    );
    assert!(edit(&db, 0, save(&q, "Another", None), 1795168800124).is_err());
    assert!(edit(&db, 1, save(&q, "night", None), 1795168800124).is_err());
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_workspace BEFORE UPDATE ON app_kv_domains WHEN OLD.domain='queue_workspace' BEGIN SELECT RAISE(ABORT,'workspace write failure');END")?;Ok(())}).unwrap();
    assert!(edit(&db, 1, Edit::Remove { id: id.clone() }, 1795168800125).is_err());
    assert_eq!(read(&db).unwrap(), first);
    db.read(|c| {
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM queue_references WHERE owner='workspace'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            1
        );
        Ok(())
    })
    .unwrap();
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_workspace")?;
        Ok(())
    })
    .unwrap();
    let renamed = edit(
        &db,
        1,
        Edit::Rename {
            id: id.clone(),
            name: "夜间".into(),
        },
        1795168801123,
    )
    .unwrap();
    assert_eq!(
        renamed.data.sessions[0].created_at,
        first.data.sessions[0].created_at
    );
    assert_eq!(
        renamed.data.sessions[0].updated_at,
        "2026-11-20T10:00:01.123Z"
    );
    let replaced = edit(&db, 2, save(&q, "覆盖", Some(id.clone())), 1795168802123).unwrap();
    assert_eq!(replaced.data.sessions[0].id, id);
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(read(&db).unwrap(), replaced);
    edit(&db, 3, Edit::Remove { id }, 1795168803123).unwrap();
    db.read(|c| {
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM queue_references WHERE owner='workspace'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(get_queue_snapshot(&db, &q.id).unwrap().total, 2);
}
#[test]
fn source_document_retains_array_identity_history_and_local_edit_import_fence() {
    let db = TwilightDb::open_in_memory().unwrap();
    let track = |occurrence: &str| json!({"id":"same","queueEntryId":occurrence,"source":"local","title":"片段","artist":"作者","album":"专辑","duration":15.25,"filePath":"D:/music/disc.flac","cueRange":{"startSeconds":30.5,"endSeconds":45.75,"pregapSeconds":0.}});
    let original = json!({"version":2,"revision":30,"savedAt":"2026-11-20T10:00:00.123Z","data":{"version":1,"sessions":[{"id":"source-session","name":"原版","createdAt":"2026-11-19T01:02:03.004Z","updatedAt":"2026-11-19T02:03:04.005Z","playMode":"shuffle","entries":[track("second"),track("first")],"originalEntryIds":["first","second"],"currentEntryId":"first","position":3.5}],"history":[{"id":"h1","playedAt":"2026-11-20T03:04:05.006Z","track":track("second"),"playMode":"heart"}]}});
    let raw = original.to_string();
    assert!(import_document(&db, "source", &raw, 0).unwrap());
    assert_eq!(serde_json::to_value(read(&db).unwrap()).unwrap(), original);
    edit(
        &db,
        30,
        Edit::Rename {
            id: "source-session".into(),
            name: "本地修改".into(),
        },
        1795168800000,
    )
    .unwrap();
    assert!(!import_document(&db, "source", &raw, 0).unwrap());
    let mut changed = original.clone();
    changed["revision"] = 99999.into();
    changed["data"]["sessions"][0]["name"] = "原版修改".into();
    assert!(import_document(&db, "source", &changed.to_string(), 0).is_err());
    assert_eq!(read(&db).unwrap().data.sessions[0].name, "本地修改");
    let mut bad = track("one");
    bad["streamUrl"] = "https://invalid/ephemeral".into();
    assert!(validate_track(&bad).is_err());
    let mut bad = original;
    bad["data"]["sessions"][0]["originalEntryIds"] = json!(["first", "first"]);
    assert!(import_document(&db, "bad", &bad.to_string(), 0).is_err());
}
