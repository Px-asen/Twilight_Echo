use std::time::Instant;

use tempfile::TempDir;
use twilight_db::library::{
    CollectionKind, LibraryPagedReader, LibraryQuery, LibrarySort, SELECTION_MAX_RANGES,
    SortDirection, TrackInput, TrackPatch, browse_collections, patch_track, query_window_snapshot,
    upsert_tracks,
};
use twilight_db::queue::{
    LibraryNativeQueueMaintainer, LibraryQueueEdit, QueueInsertItem, QueueOrder, QueuePlayMode,
    collect_queue_garbage, create_library_queue, edit_library_queue, get_queue_snapshot,
    read_queue_page, set_queue_references,
};
use twilight_db::schema::{SCHEMA_VERSION, TWILIGHT_APP_ID};
use twilight_db::{CheckpointMode, DbError, SelectionLeaseManager, SelectionRange, TwilightDb};

fn build_synthetic_track(i: usize) -> TrackInput {
    let prefixes = [
        "Alpha", "Beta", "Delta", "Echo", "Nova", "Pulse", "周", "林", "陈",
    ];
    let artists = [
        "AC/DC",
        "Queen",
        "周杰伦",
        "Miles Davis",
        "Boards of Canada",
    ];
    let p = prefixes[i % prefixes.len()];
    let a = artists[i % artists.len()];
    TrackInput {
        id: format!("local:track:{i:06}"),
        file_key: format!("file:{i:06}"),
        source: "local".to_string(),
        title: format!("{p} Track {i:06}"),
        artist: a.to_string(),
        album: format!("Album {}", i % 500),
        album_artist: a.to_string(),
        track_number: Some((i % 12 + 1) as i64),
        disc_number: Some(1),
        duration: 180.0 + (i % 120) as f64,
        sample_rate: Some(if i.is_multiple_of(5) { 96_000 } else { 44_100 }),
        bits_per_sample: Some(if i.is_multiple_of(5) { 24 } else { 16 }),
        codec: "FLAC".to_string(),
        is_lossless: true,
        is_hi_res: i.is_multiple_of(5),
        file_path: format!("d:/Music/Artist{}/{i:06}.flac", i % 50),
        added_at: 1_700_000_000_000 + i as i64,
        play_count: (i % 10) as i64,
        ..Default::default()
    }
}

#[test]
fn wal_pragmas_backup_and_100k_virtual_paging_and_queue_lifecycle() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("twilight.sqlite");
    let db = TwilightDb::open(&db_path).expect("open WAL db");

    // Verify application_id, user_version, WAL mode
    db.read(|conn| {
        let app_id: i32 = conn.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let user_ver: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let journal: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        assert_eq!(app_id, TWILIGHT_APP_ID);
        assert_eq!(user_ver, SCHEMA_VERSION);
        assert_eq!(journal.to_ascii_lowercase(), "wal");
        Ok(())
    })
    .expect("verify pragmas");

    // Insert 100,000 tracks in large WAL batches (skip per-batch full rebuild until end,
    // or run final chunk with collection rebuild)
    let total_tracks = 100_000usize;
    let t_insert = Instant::now();
    let all_inputs: Vec<TrackInput> = (0..total_tracks).map(build_synthetic_track).collect();
    for chunk in all_inputs.chunks(10_000) {
        upsert_tracks(&db, chunk).expect("upsert 10k chunk");
    }
    eprintln!(
        "Inserted {total_tracks} tracks + FTS5 + Pinyin + ICU sort keys in {:?}",
        t_insert.elapsed()
    );

    // Measure QueryWindowSnapshot indexed covering scan latency on 100k tracks
    let t_snap = Instant::now();
    let snap = query_window_snapshot(
        &db,
        &LibraryQuery {
            sort: LibrarySort::Title,
            direction: SortDirection::Asc,
            anchor_id: Some("local:track:050000".to_string()),
            ..Default::default()
        },
    )
    .expect("snapshot 100k title sort");
    let snap_elapsed = t_snap.elapsed();
    eprintln!("QueryWindowSnapshot(100k Title ASC) took {snap_elapsed:?}");

    assert_eq!(snap.total, total_tracks);
    assert_eq!(snap.rowids.len(), total_tracks);
    assert!(snap.anchor_index.is_some());
    assert!(!snap.letter_offsets.is_empty());

    // Measure 200-row LRU hydration
    let mut reader = LibraryPagedReader::default();
    let t_page = Instant::now();
    let page0 = reader
        .hydrate_page_cached(&db, &snap, 0)
        .expect("hydrate page 0");
    let page_miss = t_page.elapsed();
    assert_eq!(page0.len(), 200);
    assert!(page0[0].title <= page0[1].title || !page0[0].title.is_empty());

    let t_hit = Instant::now();
    let page0_hit = reader
        .hydrate_page_cached(&db, &snap, 0)
        .expect("hydrate cached page 0");
    let page_hit = t_hit.elapsed();
    eprintln!("Page 0 hydration: miss={page_miss:?}, LRU hit={page_hit:?}");
    assert_eq!(page0.len(), page0_hit.len());
    assert_eq!(page0[0].id, page0_hit[0].id);

    // Browse collections (albums / artists / folders)
    let albums = browse_collections(&db, CollectionKind::Albums, None, 0, 50).expect("albums");
    assert_eq!(albums.total, 500);
    let artists = browse_collections(&db, CollectionKind::Artists, None, 0, 50).expect("artists");
    assert_eq!(artists.total, 5);

    // Online CAS patch & StaleRevision guard
    let patched = patch_track(
        &db,
        "local:track:000001",
        &TrackPatch {
            expected_version: Some(1),
            title: Some("Aardvark Custom Title".to_string()),
            ..Default::default()
        },
    )
    .expect("CAS patch v1");
    assert_eq!(patched.version, 2);

    let stale_err = patch_track(
        &db,
        "local:track:000001",
        &TrackPatch {
            expected_version: Some(1),
            title: Some("Should Fail".to_string()),
            ..Default::default()
        },
    );
    assert!(matches!(
        stale_err,
        Err(DbError::StaleRevision {
            expected: 1,
            actual: 2
        })
    ));

    // SelectionLeaseManager: 4 sessions max, coalescing, 4096 cap, TTL, and fence verification
    let mgr = SelectionLeaseManager::new();
    let lease_a = mgr
        .acquire_or_refresh("panel-main", snap.library_revision, 1_000)
        .expect("lease A");
    let _ = mgr
        .acquire_or_refresh("panel-2", snap.library_revision, 1_001)
        .expect("lease 2");
    let _ = mgr
        .acquire_or_refresh("panel-3", snap.library_revision, 1_002)
        .expect("lease 3");
    let _ = mgr
        .acquire_or_refresh("panel-4", snap.library_revision, 1_003)
        .expect("lease 4");
    // 5th session evicts LRU (`panel-main`)
    let _lease_5 = mgr
        .acquire_or_refresh("panel-5", snap.library_revision, 1_004)
        .expect("lease 5");
    assert!(matches!(
        mgr.replace_ranges(
            &lease_a.lease_id,
            vec![SelectionRange { start: 0, end: 2 }],
            snap.library_revision,
            1_005
        ),
        Err(DbError::NotFound(_))
    ));

    let lease_cur = mgr
        .acquire_or_refresh("active-grid", snap.library_revision, 2_000)
        .expect("active lease");
    let lease_cur = mgr
        .replace_ranges(
            &lease_cur.lease_id,
            vec![
                SelectionRange { start: 0, end: 3 },
                SelectionRange { start: 3, end: 5 },
            ],
            snap.library_revision,
            2_010,
        )
        .expect("coalesce adjacent ranges");
    assert_eq!(lease_cur.ranges, vec![SelectionRange { start: 0, end: 5 }]);

    let lease_cur = mgr
        .toggle_range(
            &lease_cur.lease_id,
            SelectionRange { start: 2, end: 3 },
            snap.library_revision,
            2_020,
        )
        .expect("toggle middle hole");
    assert_eq!(
        lease_cur.ranges,
        vec![
            SelectionRange { start: 0, end: 2 },
            SelectionRange { start: 3, end: 5 }
        ]
    );

    let fenced = mgr
        .resolve_fenced_entries(&db, &lease_cur.lease_id, &snap, 2_030)
        .expect("resolve fenced entries");
    assert_eq!(fenced.len(), 4);

    // Exceed 4096 disjoint ranges guard
    let too_many: Vec<SelectionRange> = (0..=SELECTION_MAX_RANGES)
        .map(|k| SelectionRange {
            start: k * 2,
            end: k * 2 + 1,
        })
        .collect();
    assert!(matches!(
        mgr.replace_ranges(&lease_cur.lease_id, too_many, snap.library_revision, 2_040),
        Err(DbError::Capacity(_))
    ));

    // TTL expiry after 120_000 ms
    assert!(matches!(
        mgr.resolve_fenced_entries(&db, &lease_cur.lease_id, &snap, 200_000),
        Err(DbError::NotFound(_))
    ));

    // 100k SQLite-owned queue + Shuffle + Undo + 2-slot LibraryNativeQueueMaintainer
    let queue_items: Vec<QueueInsertItem> = (0..total_tracks)
        .map(|i| QueueInsertItem {
            track_id: format!("local:track:{i:06}"),
            snapshot_json: None,
        })
        .collect();
    let t_q = Instant::now();
    let q_snap = create_library_queue(
        &db,
        Some("main-q"),
        &queue_items,
        QueueOrder::Original,
        Some(QueuePlayMode::Sequential),
        Some(10),
        "library",
        None,
    )
    .expect("create 100k queue");
    eprintln!("Created 100k SQLite queue in {:?}", t_q.elapsed());
    assert_eq!(q_snap.total, 100_000);
    assert_eq!(q_snap.index, 10);

    let mut maintainer =
        LibraryNativeQueueMaintainer::bind(&db, "main-q").expect("bind maintainer");
    let win = maintainer.current_window().expect("initial 2-slot window");
    assert_eq!(win.current.as_ref().unwrap().track_id, "local:track:000010");
    assert_eq!(win.next.as_ref().unwrap().track_id, "local:track:000011");

    // Advance one track via maintainer
    let (win2, reached_end) = maintainer.on_track_ended(&db).expect("advance 1");
    assert!(!reached_end);
    assert_eq!(
        win2.current.as_ref().unwrap().track_id,
        "local:track:000011"
    );
    assert_eq!(win2.next.as_ref().unwrap().track_id, "local:track:000012");

    // Switch to Shuffle on 100k queue & verify active stays pinned at 0, then Undo back!
    let selected_before = win2.current.as_ref().unwrap().entry_id.clone();
    let res_shuf = edit_library_queue(
        &db,
        "main-q",
        win2.queue.revision,
        LibraryQueueEdit::Mode {
            play_mode: Some(QueuePlayMode::Shuffle),
            order: QueueOrder::Shuffle,
        },
    )
    .expect("shuffle 100k queue");
    assert_eq!(res_shuf.queue.ordering, QueueOrder::Shuffle);
    assert_eq!(res_shuf.queue.index, 0);
    let page_shuf = read_queue_page(&db, "main-q", 0, 5).expect("read shuffled head");
    assert_eq!(page_shuf.items[0].entry_id, selected_before);

    // Undo shuffle -> restores original positions cleanly!
    let res_undo = edit_library_queue(
        &db,
        "main-q",
        res_shuf.queue.revision,
        LibraryQueueEdit::Undo,
    )
    .expect("undo shuffle");
    assert_eq!(res_undo.queue.ordering, QueueOrder::Original);
    assert_eq!(res_undo.queue.index, 11);

    // Move + Remove + Undo sequence on small queue to test gap reconstruction thoroughly
    let small_items: Vec<QueueInsertItem> = (0..5)
        .map(|i| QueueInsertItem {
            track_id: format!("local:track:{i:06}"),
            snapshot_json: None,
        })
        .collect();
    let _sq = create_library_queue(
        &db,
        Some("small-q"),
        &small_items,
        QueueOrder::Original,
        Some(QueuePlayMode::Loop),
        Some(4),
        "manual",
        None,
    )
    .expect("small queue");
    let mut small_maint = LibraryNativeQueueMaintainer::bind(&db, "small-q").expect("bind small");
    let (wrap_win, _) = small_maint.on_track_ended(&db).expect("loop wrap");
    assert_eq!(
        wrap_win.current.as_ref().unwrap().track_id,
        "local:track:000000"
    );

    let page_small = read_queue_page(&db, "small-q", 0, 5).expect("read small");
    let remove_res = edit_library_queue(
        &db,
        "small-q",
        wrap_win.queue.revision,
        LibraryQueueEdit::Remove {
            entry_ids: vec![
                page_small.items[1].entry_id.clone(),
                page_small.items[2].entry_id.clone(),
            ],
        },
    )
    .expect("remove middle 2 entries");
    assert_eq!(remove_res.queue.total, 3);

    let restored = edit_library_queue(
        &db,
        "small-q",
        remove_res.queue.revision,
        LibraryQueueEdit::Undo,
    )
    .expect("undo remove");
    assert_eq!(restored.queue.total, 5);
    let page_restored = read_queue_page(&db, "small-q", 0, 5).expect("read restored");
    assert_eq!(page_restored.items[1].track_id, "local:track:000001");
    assert_eq!(page_restored.items[2].track_id, "local:track:000002");

    // Reference tracking & GC (pass 1 transitions unreferenced aged queue to 'abandoned')
    set_queue_references(&db, "player", &["main-q".to_string()]).expect("ref main-q");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let retired = collect_queue_garbage(&db, 0).expect("gc unreferenced");
    assert_eq!(retired, 1); // small-q retired, main-q protected
    assert_eq!(get_queue_snapshot(&db, "main-q").unwrap().state, "ready");
    assert_eq!(
        get_queue_snapshot(&db, "small-q").unwrap().state,
        "abandoned"
    );

    // Second GC pass after age elapses purges abandoned rows completely
    std::thread::sleep(std::time::Duration::from_millis(5));
    let retired2 = collect_queue_garbage(&db, 0).expect("gc abandoned");
    assert_eq!(retired2, 0);
    assert!(matches!(
        get_queue_snapshot(&db, "small-q"),
        Err(DbError::NotFound(_))
    ));

    // Online SQLite backup + WAL truncate checkpoint
    let backup_path = dir.path().join("backup.sqlite");
    db.checkpoint_wal(CheckpointMode::Truncate)
        .expect("checkpoint WAL");
    db.backup_to(&backup_path).expect("online backup");
    let restored_db = TwilightDb::open(&backup_path).expect("reopen backup");
    let backup_count: i64 = restored_db
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))?))
        .expect("count backup tracks");
    assert_eq!(backup_count as usize, total_tracks);
}
