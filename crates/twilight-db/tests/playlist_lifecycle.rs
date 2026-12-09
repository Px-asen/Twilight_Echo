use std::sync::atomic::AtomicBool;
use twilight_db::{
    TwilightDb, library::*, personal::*, playlist_lifecycle::*, playlist_view::*, queue::*,
};

fn fixture(db: &TwilightDb) {
    upsert_tracks(
        db,
        &(0..4)
            .map(|i| TrackInput {
                id: format!("track-{i}"),
                title: format!("Title {i}"),
                source: "local".into(),
                file_path: format!("D:/music/{i}.flac"),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let items = [0, 1, 0, 2]
        .into_iter()
        .enumerate()
        .map(|(i, track)| PlaylistItemInput {
            entry_id: Some(format!("entry-{i}")),
            track_id: format!("track-{track}"),
            source: "local".into(),
            file_path: format!("D:/music/{track}.flac"),
            snapshot_json: Some(format!("{{\"title\":\"Snapshot {track}\"}}")),
            added_at: 10 + i as i64,
        })
        .collect::<Vec<_>>();
    upsert_playlist(
        db,
        "original",
        "Original",
        "manual",
        "keep description",
        Some("cover://original"),
        false,
        None,
        None,
        &items,
    )
    .unwrap();
}

#[test]
fn rename_copy_delete_are_atomic_preserve_relationships_and_survive_restart() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("data.sqlite");
    let db = TwilightDb::open(&file).unwrap();
    fixture(&db);
    let original = get_playlist_items(&db, "original").unwrap();
    let view = open_playlist(&db, "original", &Default::default()).unwrap();
    let queue = create_playlist_queue(
        &db,
        &view,
        QueueOrder::Original,
        QueuePlayMode::Sequential,
        2,
    )
    .unwrap();
    let mutation = PlaylistMutation::Rename {
        id: "original".into(),
        name: "  新的   歌单  ".into(),
    };
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_rename BEFORE UPDATE OF name ON playlists BEGIN SELECT RAISE(ABORT,'injected rename failure'); END;")?;Ok(())}).unwrap();
    assert!(mutate_playlist(&db, &mutation, None).is_err());
    assert_eq!(list_playlists(&db).unwrap()[0].name, "Original");
    db.write(|tx|{tx.execute_batch("DROP TRIGGER fail_rename; UPDATE playlists SET description='concurrent description',cover_ref='cover://concurrent',revision=revision+1 WHERE id='original';")?;Ok(())}).unwrap();
    mutate_playlist(&db, &mutation, None).unwrap();
    let renamed = list_playlists(&db).unwrap().remove(0);
    assert_eq!(renamed.name, "新的 歌单");
    assert_eq!(renamed.description, "concurrent description");
    assert_eq!(renamed.cover_ref.as_deref(), Some("cover://concurrent"));
    assert_eq!(get_playlist_items(&db, "original").unwrap(), original);
    let copy = PlaylistMutation::Copy {
        id: "original".into(),
        name: "副本".into(),
    };
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_copy BEFORE INSERT ON playlist_items WHEN NEW.position=2 BEGIN SELECT RAISE(ABORT,'injected copy failure'); END;")?;Ok(())}).unwrap();
    assert!(mutate_playlist(&db, &copy, None).is_err());
    assert_eq!(list_playlists(&db).unwrap().len(), 1);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_copy")?;
        Ok(())
    })
    .unwrap();
    let copy_id = mutate_playlist(&db, &copy, None).unwrap();
    let copied = get_playlist_items(&db, &copy_id).unwrap();
    assert_eq!(copied.len(), 4);
    for (old, new) in original.iter().zip(&copied) {
        assert_ne!(old.entry_id, new.entry_id);
        assert_eq!(old.track_id, new.track_id);
        assert_eq!(old.snapshot_json, new.snapshot_json);
        assert_eq!(old.added_at, new.added_at);
        assert_eq!(old.position, new.position);
    }
    assert!(
        mutate_playlist(
            &db,
            &PlaylistMutation::Rename {
                id: copy_id.clone(),
                name: "新的 歌单".into()
            },
            None
        )
        .is_err()
    );
    upsert_playlist(
        &db,
        "aggregate",
        "聚合名称",
        "aggregate",
        "",
        None,
        false,
        Some("{}"),
        None,
        &[],
    )
    .unwrap();
    mutate_playlist(
        &db,
        &PlaylistMutation::Rename {
            id: copy_id.clone(),
            name: "聚合名称".into(),
        },
        None,
    )
    .unwrap();
    assert!(
        mutate_playlist(
            &db,
            &PlaylistMutation::Rename {
                id: copy_id.clone(),
                name: "😀".repeat(41)
            },
            None
        )
        .is_err()
    );
    let cancelled = AtomicBool::new(true);
    assert!(
        mutate_playlist(
            &db,
            &PlaylistMutation::Delete {
                id: "original".into()
            },
            Some(&cancelled)
        )
        .is_err()
    );
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_delete BEFORE DELETE ON playlist_items WHEN OLD.position=2 BEGIN SELECT RAISE(ABORT,'injected delete failure'); END;")?;Ok(())}).unwrap();
    assert!(
        mutate_playlist(
            &db,
            &PlaylistMutation::Delete {
                id: "original".into()
            },
            None
        )
        .is_err()
    );
    assert_eq!(get_playlist_items(&db, "original").unwrap(), original);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_delete")?;
        Ok(())
    })
    .unwrap();
    mutate_playlist(
        &db,
        &PlaylistMutation::Delete {
            id: "original".into(),
        },
        None,
    )
    .unwrap();
    assert!(get_playlist_items(&db, "original").unwrap().is_empty());
    assert_eq!(
        query_window_snapshot(&db, &Default::default())
            .unwrap()
            .total,
        4
    );
    assert_eq!(
        read_queue_page(&db, &queue.id, 0, 10).unwrap().items.len(),
        4
    );
    upsert_playlist(
        &db,
        "favorite",
        "Favorites",
        "manual",
        "",
        None,
        true,
        None,
        None,
        &[],
    )
    .unwrap();
    assert!(
        mutate_playlist(
            &db,
            &PlaylistMutation::Delete {
                id: "favorite".into()
            },
            None
        )
        .is_err()
    );
    drop(db);
    let db = TwilightDb::open(file).unwrap();
    assert_eq!(get_playlist_items(&db, &copy_id).unwrap(), copied);
    assert_eq!(
        read_queue_page(&db, &queue.id, 0, 1).unwrap().queue.index,
        2
    );
    assert!(mutate_playlist(&db, &mutation, None).is_err());
}

#[test]
fn stable_order_targets_rebase_and_preserve_new_entries_and_source_snapshots() {
    let db = TwilightDb::open_in_memory().unwrap();
    fixture(&db);
    let view = open_playlist(&db, "original", &Default::default()).unwrap();
    let intent = PlaylistOrderIntent::capture(&db, &view, &[(0, 1)], true).unwrap();
    let track = get_track_by_id(&db, "track-3").unwrap().unwrap();
    append_tracks_to_manual_playlist(&db, Some("original"), "", &[track]).unwrap();
    assert!(reorder_playlist(&db, &intent, None).unwrap());
    let order = get_playlist_items(&db, "original").unwrap();
    assert_eq!(
        order
            .iter()
            .map(|i| i.track_id.as_str())
            .collect::<Vec<_>>(),
        ["track-1", "track-2", "track-3", "track-0", "track-0"]
    );
    assert_eq!(order[3].entry_id, "entry-0");
    assert_eq!(order[4].entry_id, "entry-2");
    assert!(!reorder_playlist(&db, &intent, None).unwrap());
    let view = open_playlist(
        &db,
        "original",
        &PlaylistQuery {
            search: "Title 2".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(view.entry_ids.len(), 1);
    let first = PlaylistOrderIntent::capture(&db, &view, &[(0, 1)], false).unwrap();
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_order BEFORE UPDATE OF position ON playlist_items WHEN OLD.track_id='track-3' BEGIN SELECT RAISE(ABORT,'injected reorder failure'); END;")?;Ok(())}).unwrap();
    assert!(reorder_playlist(&db, &first, None).is_err());
    assert_eq!(get_playlist_items(&db, "original").unwrap(), order);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_order")?;
        Ok(())
    })
    .unwrap();
    assert!(reorder_playlist(&db, &first, None).unwrap());
    assert_eq!(
        get_playlist_items(&db, "original").unwrap()[0].track_id,
        "track-2"
    );
    let before = get_playlist_items(&db, "original").unwrap();
    assert!(reorder_playlist(&db, &intent, Some(&AtomicBool::new(true))).is_err());
    assert_eq!(get_playlist_items(&db, "original").unwrap(), before);
    db.write(|tx| {
        tx.execute_batch("UPDATE playlists SET kind='aggregate' WHERE id='original'")?;
        Ok(())
    })
    .unwrap();
    assert!(reorder_playlist(&db, &intent, None).is_err());
}
#[test]
fn default_favorites_reconcile_existing_tracks_without_replacing_saved_identity() {
    let db = TwilightDb::open_in_memory().unwrap();
    fixture(&db);
    let track = get_track_by_id(&db, "track-1").unwrap().unwrap();
    toggle_track_favorites(&db, std::slice::from_ref(&track)).unwrap();
    ensure_default_favorites_playlist(&db).unwrap();
    let first = get_playlist_items(&db, "pl_favorites").unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].track_id, "track-1");
    let snapshot: serde_json::Value =
        serde_json::from_str(first[0].snapshot_json.as_ref().unwrap()).unwrap();
    assert_eq!(snapshot["title"], "Title 1");
    let revision = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap()
        .revision;
    mutate_playlist(
        &db,
        &PlaylistMutation::Rename {
            id: "pl_favorites".into(),
            name: "我的最爱".into(),
        },
        None,
    )
    .unwrap();
    ensure_default_favorites_playlist(&db).unwrap();
    assert_eq!(get_playlist_items(&db, "pl_favorites").unwrap(), first);
    assert_eq!(
        list_playlists(&db)
            .unwrap()
            .iter()
            .filter(|p| p.is_favorites_backing)
            .count(),
        1
    );
    toggle_track_favorites(&db, std::slice::from_ref(&track)).unwrap();
    assert!(get_playlist_items(&db, "pl_favorites").unwrap().is_empty());
    toggle_track_favorites(&db, std::slice::from_ref(&track)).unwrap();
    let header = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap();
    assert!(header.revision > revision);
    assert_eq!(header.name, "我的最爱");
    let row = &get_playlist_items(&db, "pl_favorites").unwrap()[0];
    assert_eq!(row.portable_path, track.portable_path);
    assert_eq!(row.source, "local");
    assert!(row.snapshot_json.is_some());
}

#[test]
fn confirming_a_default_shelf_card_is_a_noop_without_weakening_strict_deletion() {
    let db = TwilightDb::open_in_memory().unwrap();
    fixture(&db);
    ensure_default_favorites_playlist(&db).unwrap();
    let track = get_track_by_id(&db, "track-1").unwrap().unwrap();
    toggle_track_favorites(&db, std::slice::from_ref(&track)).unwrap();
    let header = || {
        list_playlists(&db)
            .unwrap()
            .into_iter()
            .find(|p| p.is_favorites_backing)
            .unwrap()
    };
    let before = header();
    let entries = get_playlist_items(&db, &before.id).unwrap();
    let deletion = PlaylistMutation::Delete {
        id: before.id.clone(),
    };
    assert!(mutate_playlist(&db, &deletion, None).is_err());
    assert_eq!(
        apply_shelf_mutation(&db, &deletion, None).unwrap(),
        before.id
    );
    assert_eq!(header().revision, before.revision);
    assert_eq!(get_playlist_items(&db, &before.id).unwrap(), entries);
    apply_shelf_mutation(
        &db,
        &PlaylistMutation::Delete {
            id: "original".into(),
        },
        None,
    )
    .unwrap();
    assert_eq!(list_playlists(&db).unwrap().len(), 1);
    assert!(get_track_by_id(&db, "track-1").unwrap().is_some());
}
