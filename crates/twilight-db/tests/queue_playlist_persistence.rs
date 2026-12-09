use twilight_db::TwilightDb;
use twilight_db::library::{TrackInput, upsert_tracks};
use twilight_db::personal::{
    get_playlist_items, list_playlists, save_queue_as_playlist, upsert_playlist,
};
use twilight_db::queue::{QueueInsertItem, QueueOrder, create_library_queue, read_queue_page};

#[test]
fn saving_queue_merges_manual_members_but_preserves_queue_occurrences_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "one".into(),
            source: "local".into(),
            title: "One".into(),
            file_path: "D:/music/one.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let mut entries: Vec<_> = (0..1207)
        .map(|_| QueueInsertItem {
            track_id: "one".into(),
            snapshot_json: None,
        })
        .collect();
    entries.push(QueueInsertItem {
        track_id: "online:42".into(),
        snapshot_json: Some(
            r#"{"id":"online:42","provider":"provider-x","title":"Remote"}"#.into(),
        ),
    });
    let queue = create_library_queue(
        &db,
        None,
        &entries,
        QueueOrder::Original,
        None,
        Some(0),
        "test",
        None,
    )
    .unwrap();
    assert!(save_queue_as_playlist(&db, &queue.id, queue.revision + 1, "stale").is_err());
    assert!(list_playlists(&db).unwrap().is_empty());
    let playlist = save_queue_as_playlist(&db, &queue.id, queue.revision, " Saved queue ").unwrap();
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    let items = get_playlist_items(&db, &playlist).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].track_id, "one");
    assert_ne!(items[0].entry_id, items[1].entry_id);
    assert_eq!(items[1].source, "provider-x");
    assert!(items[1].snapshot_json.as_ref().unwrap().contains("Remote"));
    assert_eq!(list_playlists(&db).unwrap()[0].name, "Saved queue");
    assert!(items[0].snapshot_json.as_deref().unwrap().contains("One"));
    let unchanged = read_queue_page(&db, &queue.id, 0, 2).unwrap();
    assert_eq!(unchanged.queue.total, 1208);
    assert_eq!(unchanged.queue.revision, queue.revision);
    assert_eq!(unchanged.items[0].track_id, unchanged.items[1].track_id);
    assert_ne!(unchanged.items[0].entry_id, unchanged.items[1].entry_id);
}

fn remote(id: &str) -> QueueInsertItem {
    QueueInsertItem {
        track_id: id.into(),
        snapshot_json: Some(serde_json::json!({"id":id,"source":"fixture","title":id,"cueStart":12.5,"cueEnd":30.0}).to_string()),
    }
}

#[test]
fn same_name_appends_in_order_and_preserves_existing_fields_without_duplicate_writes() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_playlist(
        &db,
        "aggregate",
        "Night mix",
        "aggregate",
        "aggregate",
        None,
        false,
        Some("{}"),
        None,
        &[],
    )
    .unwrap();
    upsert_playlist(
        &db,
        "manual",
        "Night mix",
        "manual",
        "keep description",
        Some("cover://existing"),
        false,
        None,
        None,
        &[],
    )
    .unwrap();
    db.write(|tx| {
        tx.execute(
            "UPDATE playlists SET metadata_json=?1 WHERE id='manual'",
            [r#"{"layout":"compact"}"#],
        )?;
        Ok(())
    })
    .unwrap();
    let first = create_library_queue(
        &db,
        None,
        &[remote("fixture:prior")],
        QueueOrder::Original,
        None,
        Some(0),
        "test",
        None,
    )
    .unwrap();
    assert_eq!(
        save_queue_as_playlist(&db, &first.id, first.revision, "Night mix").unwrap(),
        "manual"
    );
    let mut entries: Vec<_> = (0..405).map(|i| remote(&format!("fixture:{i}"))).collect();
    entries.insert(200, remote("fixture:0"));
    entries.push(remote("fixture:prior"));
    let queue = create_library_queue(
        &db,
        None,
        &entries,
        QueueOrder::Original,
        None,
        Some(0),
        "test",
        None,
    )
    .unwrap();
    let id = save_queue_as_playlist(&db, &queue.id, queue.revision, "  Night\t mix  ").unwrap();
    assert_eq!(id, "manual");
    let items = get_playlist_items(&db, &id).unwrap();
    assert_eq!(items.len(), 406);
    assert_eq!(items[0].track_id, "fixture:prior");
    for (i, item) in items[1..].iter().enumerate() {
        assert_eq!(item.track_id, format!("fixture:{i}"));
        assert_eq!(item.position, i as i64 + 1);
        let snapshot: serde_json::Value =
            serde_json::from_str(item.snapshot_json.as_deref().unwrap()).unwrap();
        assert_eq!(snapshot["cueStart"], 12.5);
    }
    let before = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap();
    assert_eq!(
        save_queue_as_playlist(&db, &queue.id, queue.revision, "Night mix").unwrap(),
        id
    );
    let after = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.cover_ref.as_deref(), Some("cover://existing"));
    assert_eq!(after.description, "keep description");
    assert_eq!(after.metadata_json, before.metadata_json);
    assert_eq!(list_playlists(&db).unwrap().len(), 2);
    assert!(get_playlist_items(&db, "aggregate").unwrap().is_empty());
    assert_eq!(
        read_queue_page(&db, &queue.id, 0, 1).unwrap().queue.total,
        407
    );
}

#[test]
fn empty_or_unavailable_queue_and_later_page_failure_leave_no_partial_playlist() {
    let db = TwilightDb::open_in_memory().unwrap();
    let empty = create_library_queue(
        &db,
        None,
        &[],
        QueueOrder::Original,
        None,
        None,
        "test",
        None,
    )
    .unwrap();
    assert!(save_queue_as_playlist(&db, &empty.id, empty.revision, "Empty").is_err());
    let missing = create_library_queue(
        &db,
        None,
        &[QueueInsertItem {
            track_id: "removed".into(),
            snapshot_json: None,
        }],
        QueueOrder::Original,
        None,
        Some(0),
        "test",
        None,
    )
    .unwrap();
    assert!(save_queue_as_playlist(&db, &missing.id, missing.revision, "Missing").is_err());
    assert!(list_playlists(&db).unwrap().is_empty());
    let entries: Vec<_> = (0..205).map(|i| remote(&format!("fixture:{i}"))).collect();
    let queue = create_library_queue(
        &db,
        None,
        &entries,
        QueueOrder::Original,
        None,
        Some(0),
        "test",
        None,
    )
    .unwrap();
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_late_queue_save BEFORE INSERT ON playlist_items WHEN NEW.track_id='fixture:204' BEGIN SELECT RAISE(ABORT,'late write failure'); END")?;Ok(())}).unwrap();
    assert!(save_queue_as_playlist(&db, &queue.id, queue.revision, "Failed").is_err());
    assert!(list_playlists(&db).unwrap().is_empty());
    upsert_playlist(
        &db,
        "existing",
        "Existing",
        "manual",
        "keep",
        None,
        false,
        None,
        None,
        &[],
    )
    .unwrap();
    let before = list_playlists(&db).unwrap()[0].revision;
    assert!(save_queue_as_playlist(&db, &queue.id, queue.revision, "Existing").is_err());
    assert!(get_playlist_items(&db, "existing").unwrap().is_empty());
    assert_eq!(list_playlists(&db).unwrap()[0].revision, before);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_late_queue_save")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        save_queue_as_playlist(&db, &queue.id, queue.revision, "Existing").unwrap(),
        "existing"
    );
    assert_eq!(get_playlist_items(&db, "existing").unwrap().len(), 205);
}

#[test]
fn same_name_imported_target_retains_its_occurrence_contract_and_source_lineage() {
    let db = TwilightDb::open_in_memory().unwrap();
    let metadata = serde_json::json!({"imported":{"version":1,"generation":"before-save","membershipRevision":0,"source":{"kind":"file","label":"Local M3U"},"complete":true,"importedAt":"2026-12-03"}});
    db.write(|tx|{tx.execute("INSERT INTO playlists(id,name,kind,description,revision,created_at,updated_at,metadata_json) VALUES('imported','Imported','imported','keep',1,1,1,?1)",[metadata.to_string()])?;Ok(())}).unwrap();
    let queue = create_library_queue(
        &db,
        None,
        &[remote("fixture:one"), remote("fixture:one")],
        QueueOrder::Original,
        None,
        Some(0),
        "test",
        None,
    )
    .unwrap();
    assert_eq!(
        save_queue_as_playlist(&db, &queue.id, queue.revision, "Imported").unwrap(),
        "imported"
    );
    let items = get_playlist_items(&db, "imported").unwrap();
    assert_eq!(items.len(), 2);
    assert_ne!(items[0].entry_id, items[1].entry_id);
    let record = list_playlists(&db).unwrap().remove(0);
    assert_eq!(record.kind, "imported");
    assert_eq!(record.description, "keep");
    let after: serde_json::Value = serde_json::from_str(&record.metadata_json).unwrap();
    assert_eq!(after["imported"]["source"], metadata["imported"]["source"]);
    assert_eq!(after["imported"]["refreshGeneration"], "before-save");
}
