use rusqlite::{Connection, params};
use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    library::get_browse_revision,
    playlist_lifecycle::{PlaylistMutation, mutate_playlist},
    playlist_migration::{self as migration, PlaylistConflictResolution},
    playlist_order::{ordered_ids, reorder},
};

fn documents(ids: &[&str]) -> Vec<Value> {
    ids.iter()
        .map(|id| json!({"id":id,"name":id,"trackIds":[],"createdAt":10,"updatedAt":20}))
        .collect()
}
fn source(path: &std::path::Path, revision: i64, data: &[Value]) {
    std::fs::write(
        path.join("playlists.json"),
        json!({"version":2,"revision":revision,"data":data}).to_string(),
    )
    .unwrap();
}
fn insert(db: &TwilightDb, id: &str) {
    db.write(|tx| {
        tx.execute(
            "INSERT INTO playlists(id,name,kind,created_at,updated_at) VALUES(?1,?1,'manual',1,1)",
            [id],
        )?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn initial_import_source_only_reorder_native_append_and_restart_keep_their_order() {
    let root = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("order.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    source(root.path(), 1, &documents(&["c", "a", "b"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    assert_eq!(ordered_ids(&db).unwrap(), ["c", "a", "b"]);
    insert(&db, "native");
    let revision = get_browse_revision(&db, "playlists").unwrap();
    source(root.path(), 2, &documents(&["b", "c", "a"]));
    let report = migration::migrate_from_userdata(&db, root.path()).unwrap();
    assert_eq!(
        (report.applied, report.removed, report.conflicts),
        (0, 0, 0)
    );
    assert!(report.order_changed);
    assert_eq!(get_browse_revision(&db, "playlists").unwrap(), revision + 1);
    assert_eq!(ordered_ids(&db).unwrap(), ["b", "c", "a", "native"]);
    assert!(
        !migration::migrate_from_userdata(&db, root.path())
            .unwrap()
            .order_changed
    );
    assert_eq!(get_browse_revision(&db, "playlists").unwrap(), revision + 1);
    db.write(|tx| {
        tx.execute("UPDATE playlists SET updated_at=999 WHERE id='a'", [])?;
        Ok(())
    })
    .unwrap();
    drop(db);
    let reopened = TwilightDb::open(&path).unwrap();
    assert_eq!(ordered_ids(&reopened).unwrap(), ["b", "c", "a", "native"]);
}

#[test]
fn native_reorder_wins_over_later_source_orders_and_repeated_sync() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    source(root.path(), 1, &documents(&["a", "b", "c"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    insert(&db, "native");
    let old = ordered_ids(&db).unwrap();
    let desired = ["native", "c", "b", "a"].map(String::from);
    assert!(reorder(&db, &old, &desired, 100).unwrap());
    assert!(reorder(&db, &old, &desired, 101).is_err());
    source(root.path(), 2, &documents(&["b", "a", "c"]));
    assert!(
        !migration::migrate_from_userdata(&db, root.path())
            .unwrap()
            .order_changed
    );
    assert_eq!(ordered_ids(&db).unwrap(), desired);
    // Even a source order which temporarily matches does not take native ownership back.
    source(root.path(), 3, &documents(&["c", "b", "a"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    source(root.path(), 4, &documents(&["a", "b", "c"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    assert_eq!(ordered_ids(&db).unwrap(), desired);
    assert!(!reorder(&db, &desired, &desired, 102).unwrap());
}

#[test]
fn source_membership_changes_only_reorder_source_slots() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    insert(&db, "before");
    source(root.path(), 1, &documents(&["a", "b"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    insert(&db, "between");
    source(root.path(), 2, &documents(&["b", "new", "a"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    assert_eq!(
        ordered_ids(&db).unwrap(),
        ["before", "b", "new", "between", "a"]
    );
    source(root.path(), 3, &documents(&["new", "b"]));
    let report = migration::migrate_from_userdata(&db, root.path()).unwrap();
    assert_eq!(report.removed, 1);
    assert_eq!(ordered_ids(&db).unwrap(), ["before", "new", "b", "between"]);
    insert(&db, "after");
    assert_eq!(
        ordered_ids(&db).unwrap(),
        ["before", "new", "b", "between", "after"]
    );
}

#[test]
fn replacement_restore_returns_to_its_saved_slot_even_after_source_deletion() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    source(root.path(), 1, &documents(&["a", "b", "c"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    mutate_playlist(
        &db,
        &PlaylistMutation::Rename {
            id: "b".into(),
            name: "Native B".into(),
        },
        None,
    )
    .unwrap();
    source(root.path(), 2, &documents(&["a", "c"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    let conflict = migration::conflicts(&db).unwrap().remove(0);
    let recovery =
        migration::resolve_conflict(&db, &conflict, PlaylistConflictResolution::UseSource)
            .unwrap()
            .unwrap();
    assert_eq!(ordered_ids(&db).unwrap(), ["a", "c"]);
    insert(&db, "later");
    migration::restore_replacement(&db, recovery).unwrap();
    assert_eq!(ordered_ids(&db).unwrap(), ["a", "b", "c", "later"]);
}

#[test]
fn failed_source_reorder_keeps_the_last_source_and_applied_order_for_retry() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    source(root.path(), 1, &documents(&["a", "b"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER reject_order BEFORE UPDATE ON playlist_catalog_order BEGIN SELECT RAISE(ABORT,'disk full'); END")?;Ok(())}).unwrap();
    source(root.path(), 2, &documents(&["b", "a"]));
    assert!(migration::migrate_from_userdata(&db, root.path()).is_err());
    assert_eq!(ordered_ids(&db).unwrap(), ["a", "b"]);
    db.read(|c| {
        assert_eq!(
            c.query_row(
                "SELECT source_revision FROM legacy_playlist_sources",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            1
        );
        Ok(())
    })
    .unwrap();
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_order")?;
        Ok(())
    })
    .unwrap();
    assert!(
        migration::migrate_from_userdata(&db, root.path())
            .unwrap()
            .order_changed
    );
    assert_eq!(ordered_ids(&db).unwrap(), ["b", "a"]);
}

#[test]
fn version_nineteen_upgrade_preserves_rows_and_retains_the_source_baseline() {
    let root = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("order.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    source(root.path(), 1, &documents(&["b", "a"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    insert(&db, "native");
    drop(db);
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("DROP TRIGGER playlist_catalog_order_insert;DROP TABLE playlist_catalog_order;DROP TABLE legacy_playlist_order_baselines;PRAGMA user_version=19;").unwrap();
    drop(raw);
    let upgraded = TwilightDb::open(&path).unwrap();
    assert_eq!(ordered_ids(&upgraded).unwrap(), ["b", "a", "native"]);
    assert!(
        !migration::migrate_from_userdata(&upgraded, root.path())
            .unwrap()
            .order_changed
    );
    source(root.path(), 2, &documents(&["a", "b"]));
    assert!(
        migration::migrate_from_userdata(&upgraded, root.path())
            .unwrap()
            .order_changed
    );
    assert_eq!(ordered_ids(&upgraded).unwrap(), ["a", "b", "native"]);
    upgraded
        .read(|c| {
            assert_eq!(
                c.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))?,
                20
            );
            assert_eq!(
                c.query_row("SELECT count(*) FROM playlist_catalog_order", [], |r| r
                    .get::<_, i64>(0))?,
                3
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn detected_native_position_edits_are_not_overwritten_or_adopted_as_a_source_baseline() {
    let root = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    source(root.path(), 1, &documents(&["a", "b", "c"]));
    migration::migrate_from_userdata(&db, root.path()).unwrap();
    db.write(|tx| {
        for (id, pos) in [("c", 0), ("a", 1), ("b", 2)] {
            tx.execute(
                "UPDATE playlist_catalog_order SET position=?2 WHERE playlist_id=?1",
                params![id, pos],
            )?;
        }
        Ok(())
    })
    .unwrap();
    source(root.path(), 2, &documents(&["b", "c", "a"]));
    assert!(
        !migration::migrate_from_userdata(&db, root.path())
            .unwrap()
            .order_changed
    );
    assert_eq!(ordered_ids(&db).unwrap(), ["c", "a", "b"]);
    assert!(
        !migration::migrate_from_userdata(&db, root.path())
            .unwrap()
            .order_changed
    );
    assert_eq!(ordered_ids(&db).unwrap(), ["c", "a", "b"]);
}
