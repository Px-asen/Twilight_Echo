use twilight_db::library::{
    LibraryPagedReader, LibraryQuery, LibrarySort, SelectionRange, SortDirection, TrackInput,
    TrackRecord, capture_selection_tracks, query_device_recent, query_library_overview,
    query_track_preview, query_window_snapshot, upsert_tracks,
};
use twilight_db::{DbError, TwilightDb};

fn track(i: usize) -> TrackInput {
    TrackInput {
        id: format!("track-{i}"),
        file_path: format!("D:/music/{i}.flac"),
        title: format!("Song {}", (i * 7) % 13),
        artist: "Band".into(),
        genre: "Rock|Jazz".into(),
        duration: 120.25 + (i % 17) as f64,
        added_at: 1000 + (i % 5) as i64,
        last_played_at: (i % 9) as i64,
        ..Default::default()
    }
}

fn full_prefix(db: &TwilightDb, query: &LibraryQuery, limit: usize) -> Vec<TrackRecord> {
    let snapshot = query_window_snapshot(db, query).unwrap();
    LibraryPagedReader::default()
        .hydrate_window(db, &snapshot, 0, limit)
        .unwrap()
        .items
}

#[test]
#[ignore = "manual timing comparison; run alone with --ignored --nocapture"]
fn overview_timing_10k() {
    use std::time::Instant;
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(&db, &(0..10_000).map(track).collect::<Vec<_>>()).unwrap();
    let query = LibraryQuery::default();
    let added = LibraryQuery {
        sort: LibrarySort::AddedAt,
        direction: SortDirection::Asc,
        ..Default::default()
    };
    let recent = LibraryQuery {
        sort: LibrarySort::LastPlayed,
        direction: SortDirection::Desc,
        ..Default::default()
    };
    let full = || {
        let all = query_window_snapshot(&db, &query).unwrap();
        let tracks = LibraryPagedReader::default()
            .hydrate_window(&db, &all, 0, 24)
            .unwrap()
            .items;
        let added = full_prefix(&db, &added, 30);
        let mut recent = full_prefix(&db, &recent, 100);
        recent.retain(|t| t.last_played_at > 0);
        (all.total, all.total_duration, tracks, added, recent)
    };
    let bounded = || {
        let o = query_library_overview(&db, &query, true).unwrap();
        (
            o.total,
            o.total_duration,
            o.tracks,
            o.added_tracks,
            o.device_recent.unwrap(),
        )
    };
    let expected = full();
    assert_eq!(expected, bounded());
    let mut samples = [Vec::new(), Vec::new()];
    for round in 0..9 {
        for path in [round % 2, 1 - round % 2] {
            let start = Instant::now();
            let result = if path == 0 { full() } else { bounded() };
            samples[path].push(start.elapsed().as_micros());
            assert_eq!(expected, result);
        }
    }
    for (label, mut times) in ["full", "bounded"].into_iter().zip(samples) {
        times.sort_unstable();
        eprintln!("{label}: median={} us, samples (us)={times:?}", times[4]);
    }
}

#[test]
fn empty_overview_and_optional_history_are_distinct() {
    let db = TwilightDb::open_in_memory().unwrap();
    let query = LibraryQuery::default();
    let empty = query_library_overview(&db, &query, true).unwrap();
    assert_eq!(empty.total, 0);
    assert_eq!(empty.total_duration, 0.0);
    assert!(empty.tracks.is_empty() && empty.added_tracks.is_empty());
    assert_eq!(empty.device_recent, Some(vec![]));

    let revision = upsert_tracks(&db, &[track(1)]).unwrap();
    let one = query_library_overview(&db, &query, false).unwrap();
    assert_eq!(one.library_revision, revision);
    assert_eq!(one.total, 1);
    assert_eq!(one.total_duration, 121.25);
    assert_eq!(one.tracks, one.added_tracks);
    assert!(one.device_recent.is_none());
    assert_eq!(query_device_recent(&db).unwrap(), one.tracks);
}

#[test]
fn overview_matches_full_orders_totals_and_offscreen_selection() {
    let db = TwilightDb::open_in_memory().unwrap();
    let inputs: Vec<_> = (0..253).map(track).collect();
    let revision = upsert_tracks(&db, &inputs).unwrap();
    let query = LibraryQuery::default();
    let overview = query_library_overview(&db, &query, true).unwrap();
    assert_eq!(overview.library_revision, revision);
    assert_eq!(overview.total, inputs.len());
    assert_eq!(
        overview.total_duration,
        inputs.iter().map(|t| t.duration).sum::<f64>()
    );
    assert_eq!(overview.tracks, full_prefix(&db, &query, 24));
    let added = LibraryQuery {
        sort: LibrarySort::AddedAt,
        direction: SortDirection::Asc,
        ..Default::default()
    };
    assert_eq!(overview.added_tracks, full_prefix(&db, &added, 30));
    let last_played = LibraryQuery {
        sort: LibrarySort::LastPlayed,
        direction: SortDirection::Desc,
        ..Default::default()
    };
    let mut recent = full_prefix(&db, &last_played, 100);
    recent.retain(|t| t.last_played_at > 0);
    assert_eq!(recent.len(), 71);
    assert_eq!(overview.device_recent.as_ref().unwrap(), &recent);
    assert_eq!(query_device_recent(&db).unwrap(), recent);

    let full = query_window_snapshot(&db, &query).unwrap();
    assert_eq!(full.total, overview.total);
    assert!(!full.letter_offsets.is_empty());
    let selected = capture_selection_tracks(
        &db,
        &full,
        vec![SelectionRange {
            start: 0,
            end: full.total,
        }],
    )
    .unwrap();
    assert_eq!(selected.len(), inputs.len());
    assert_eq!(&selected[..24], overview.tracks);
    let tail = selected.last().unwrap();
    let anchored = LibraryQuery {
        anchor_id: Some(tail.id.clone()),
        ..Default::default()
    };
    assert_eq!(
        query_window_snapshot(&db, &anchored).unwrap().anchor_index,
        Some(252)
    );
    upsert_tracks(&db, &[track(253)]).unwrap();
    assert!(matches!(
        capture_selection_tracks(
            &db,
            &full,
            vec![SelectionRange {
                start: 252,
                end: 253
            }]
        ),
        Err(DbError::StaleRevision { .. })
    ));
}

#[test]
fn overview_filters_precede_limits_and_ties_use_row_order() {
    let db = TwilightDb::open_in_memory().unwrap();
    let inputs: Vec<_> = (0..420)
        .map(|i| TrackInput {
            title: "Same".into(),
            added_at: 7,
            last_played_at: 8,
            source: if i % 4 == 1 { "webdav" } else { "local" }.into(),
            genre: if i % 4 == 2 { "Rock" } else { "Rock|Jazz" }.into(),
            is_favorite: i % 4 != 3,
            ..track(i)
        })
        .collect();
    upsert_tracks(&db, &inputs).unwrap();
    let query = LibraryQuery {
        genre: Some("Jazz".into()),
        genre_separators: Some("|".into()),
        source: Some("local".into()),
        favorites_only: true,
        direction: SortDirection::Desc,
        ..Default::default()
    };
    let overview = query_library_overview(&db, &query, true).unwrap();
    let expected: Vec<_> = inputs.iter().step_by(4).collect();
    assert_eq!(overview.total, expected.len());
    assert_eq!(
        overview.total_duration,
        expected.iter().map(|t| t.duration).sum::<f64>()
    );
    let ids = |tracks: &[TrackRecord]| tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    let expected_ids: Vec<_> = expected.iter().map(|t| t.id.clone()).collect();
    assert_eq!(
        ids(&overview.tracks),
        expected_ids
            .iter()
            .rev()
            .take(24)
            .cloned()
            .collect::<Vec<_>>()
    );
    assert_eq!(ids(&overview.added_tracks), expected_ids[..30]);
    assert_eq!(ids(&overview.device_recent.unwrap()), expected_ids[..100]);
    let first = LibraryQuery {
        sort: LibrarySort::RowOrder,
        direction: SortDirection::Asc,
        ..query
    };
    assert_eq!(
        ids(&query_track_preview(&db, &first, 6).unwrap()),
        expected_ids[..6]
    );
}

#[test]
fn overview_keeps_unplayed_rows_in_the_first_hundred_slots() {
    let db = TwilightDb::open_in_memory().unwrap();
    let inputs: Vec<_> = (0..120)
        .map(|i| TrackInput {
            last_played_at: if i % 10 == 0 { 42 } else { 0 },
            ..track(i)
        })
        .collect();
    upsert_tracks(&db, &inputs).unwrap();
    let overview = query_library_overview(&db, &LibraryQuery::default(), true).unwrap();
    assert_eq!(overview.device_recent, Some(vec![]));
    assert!(query_device_recent(&db).unwrap().is_empty());
}

#[test]
fn overview_pins_totals_and_hydration_to_the_revision_before_a_concurrent_commit() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_with_readers(dir.path().join("library.sqlite"), 1).unwrap();
    let revision = upsert_tracks(&db, &[track(1)]).unwrap();
    let before = full_prefix(&db, &LibraryQuery::default(), 1);

    // Make the first predicate evaluation commit a change on the WAL writer.
    // Using one reader puts this hook on the overview connection without timing races.
    db.read(|conn| {
        let mut writer = Some(db.clone());
        conn.create_scalar_function(
            "library_has_genre",
            3,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            move |_| {
                if let Some(writer) = writer.take() {
                    let changed = TrackInput {
                        title: "Renamed".into(),
                        ..track(1)
                    };
                    upsert_tracks(&writer, &[changed, track(2)]).unwrap();
                }
                Ok(true)
            },
        )?;
        Ok(())
    })
    .unwrap();

    let query = LibraryQuery {
        genre: Some("Jazz".into()),
        ..Default::default()
    };
    let overview = query_library_overview(&db, &query, true).unwrap();
    assert_eq!(overview.library_revision, revision);
    assert_eq!(overview.total, 1);
    assert_eq!(overview.total_duration, before[0].duration);
    assert_eq!(overview.tracks, before);
    assert_eq!(overview.added_tracks, before);
    assert_eq!(overview.device_recent, Some(before));
    let after = query_library_overview(&db, &query, false).unwrap();
    assert!(after.library_revision > revision);
    assert_eq!(after.total, 2);
}

#[test]
fn overview_does_not_silently_drop_search_or_anchor_requests() {
    let db = TwilightDb::open_in_memory().unwrap();
    for query in [
        LibraryQuery {
            search: Some("Song".into()),
            ..Default::default()
        },
        LibraryQuery {
            anchor_id: Some("track-1".into()),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            query_library_overview(&db, &query, false),
            Err(DbError::InvalidArgument(_))
        ));
    }
}
