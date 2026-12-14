use twilight_db::library::{LibrarySort, SortDirection, TrackInput, upsert_tracks};
use twilight_db::personal::{PlaylistItemInput, upsert_playlist};
use twilight_db::playlist_view::*;
use twilight_db::queue::{QueueOrder, QueuePlayMode, create_playlist_queue, read_queue_page};
use twilight_db::{DbError, TwilightDb};

fn save(db: &TwilightDb, items: &[PlaylistItemInput]) {
    upsert_playlist(
        db,
        "mix",
        "混合歌单",
        "manual",
        "",
        None,
        false,
        None,
        None,
        items,
    )
    .unwrap();
}

#[test]
fn playlist_page_projects_live_payloads_and_preserves_snapshot_only_occurrences() {
    use serde_json::json;
    use twilight_db::music_search::{track_data, track_data_with_payload};

    let db = TwilightDb::open_in_memory().unwrap();
    let path = "D:/music/album.iso";
    let metadata = json!({"metadataMatch": {"providerId": "fixture", "confidence": "high"}});
    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "live".into(),
                source: "local".into(),
                title: "Current title".into(),
                file_path: path.into(),
                source_payload_json: Some(metadata.to_string()),
                ..Default::default()
            },
            TrackInput {
                id: "no-payload".into(),
                source: "local".into(),
                file_path: "d:/music/no-payload.flac".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    let saved = |entry: &str, id: &str, source: &str, path: &str, snapshot: serde_json::Value| {
        PlaylistItemInput {
            entry_id: Some(entry.into()),
            track_id: id.into(),
            source: source.into(),
            file_path: path.into(),
            snapshot_json: Some(snapshot.to_string()),
            added_at: 1,
        }
    };
    save(&db, &[
        saved("live-first", "live", "local", path, json!({"title":"Old title"})),
        saved("cue", "live", "local", path, json!({"cueRange":{"startSeconds":1.}})),
        saved("sacd", "live", "local", path, json!({"subTrack":"area:2"})),
        saved("path-mismatch", "live", "local", "D:/music/replaced.iso", json!({})),
        saved("source-mismatch", "live", "provider", "", json!({})),
        saved("external", "live", "local", path, json!({})),
        saved("no-payload", "no-payload", "local", "d:/music/no-payload.flac", json!({})),
        saved("missing-track", "missing", "provider", "", json!({})),
        saved("live-repeat", "live", "local", path, json!({"cueRange":null,"subTrack":null})),
    ]);
    db.write(|tx| {
        tx.execute("UPDATE playlist_items SET external_entry_json='{}' WHERE playlist_id='mix' AND entry_id='external'", [])?;
        Ok(())
    })
    .unwrap();

    let view = open_playlist(&db, "mix", &Default::default()).unwrap();
    let rows = read_playlist_rows_with_payload(&db, &view, 0..20).unwrap();
    let base = read_playlist_rows(&db, &view, 0..20).unwrap();
    assert_eq!(rows.len(), view.entry_ids.len());
    for ((index, row, payload), (base_index, base_row)) in rows.iter().zip(base) {
        assert_eq!(*index, base_index);
        assert_eq!(row.item.entry_id, view.entry_ids[*index]);
        assert_eq!(row.item, base_row.item);
        assert_eq!(row.track, base_row.track);
        if matches!(row.item.entry_id.as_str(), "live-first" | "live-repeat") {
            let track = row.track.as_ref().unwrap();
            let hydrated = track_data_with_payload(track, payload.as_deref()).unwrap();
            assert_eq!(hydrated["metadataMatch"], metadata["metadataMatch"]);
            assert_eq!(hydrated, db.read(|conn| track_data(conn, track)).unwrap());
        } else {
            assert_eq!(row.track.is_some(), row.item.entry_id == "no-payload");
            assert!(payload.is_none());
        }
    }

    let mut stale_occurrence = view;
    stale_occurrence.entry_ids = vec!["valid-but-removed".into()].into();
    assert!(matches!(
        read_playlist_rows_with_payload(&db, &stale_occurrence, 0..1),
        Err(DbError::NotFound(_))
    ));
}

#[test]
fn playlist_pages_search_queue_and_restart_retain_occurrences_and_missing_sources() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("library.sqlite");
    let db = TwilightDb::open(&file).unwrap();
    let tracks = (0..1007)
        .map(|index| TrackInput {
            id: format!("track-{index:04}"),
            title: format!("歌曲 {index:04}"),
            artist: "歌手".into(),
            album: "专辑".into(),
            source: "local".into(),
            file_path: format!("D:/music/{index}.flac"),
            duration: 10.,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(&db, &tracks).unwrap();
    let mut items = tracks
        .iter()
        .rev()
        .enumerate()
        .map(|(index, track)| PlaylistItemInput {
            entry_id: Some(format!("occurrence-{index}")),
            track_id: track.id.clone(),
            source: track.source.clone(),
            file_path: track.file_path.clone(),
            snapshot_json: Some(serde_json::to_string(track).unwrap()),
            added_at: 1,
        })
        .collect::<Vec<_>>();
    let mut repeated = items[0].clone();
    repeated.entry_id = Some("repeated".into());
    items.push(repeated);
    items.push(PlaylistItemInput {
        entry_id: Some("missing".into()),
        track_id: "remote:42".into(),
        source: "provider".into(),
        file_path: "provider://42".into(),
        snapshot_json: Some(
            serde_json::json!({"title":"未入库歌曲","artist":"远程歌手","duration":23.})
                .to_string(),
        ),
        added_at: 1,
    });
    save(&db, &items);
    let view = open_playlist(&db, "mix", &PlaylistQuery::default()).unwrap();
    assert_eq!(view.entry_ids.len(), 1009);
    assert_eq!(view.total_duration, 1008. * 10. + 23.);
    let tail = read_playlist_rows(&db, &view, 998..1200).unwrap();
    assert_eq!(tail.len(), 11);
    assert_eq!(tail[9].1.item.entry_id, "repeated");
    assert!(tail[10].1.track.is_none());
    assert_eq!(
        snapshot_metadata(&tail[10].1).unwrap()["title"],
        "未入库歌曲"
    );
    let filtered = open_playlist(
        &db,
        "mix",
        &PlaylistQuery {
            search: "0001".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(filtered.entry_ids.as_ref(), ["occurrence-1005"]);
    let sorted = open_playlist(
        &db,
        "mix",
        &PlaylistQuery {
            sort: Some(LibrarySort::Title),
            direction: SortDirection::Asc,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        read_playlist_rows(&db, &sorted, 0..1).unwrap()[0]
            .1
            .item
            .track_id,
        "track-0000"
    );
    let (selected, uses_selection) =
        context_rows(&db, &view, 600, &[(499, 800), (700, 1008)]).unwrap();
    assert!(uses_selection);
    assert_eq!(selected.len(), 509);
    assert_eq!(
        context_rows(&db, &view, 0, &[(499, 800)]).unwrap().0.len(),
        1
    );
    let queue = create_playlist_queue(
        &db,
        &view,
        QueueOrder::Original,
        QueuePlayMode::Sequential,
        1007,
    )
    .unwrap();
    assert_eq!(queue.total, 1009);
    assert_eq!(queue.index, 1007);
    let tail = read_queue_page(&db, &queue.id, 1007, 3).unwrap();
    assert_eq!(tail.items[0].track_id, "track-1006");
    let snapshot: serde_json::Value =
        serde_json::from_str(tail.items[1].snapshot_json.as_ref().unwrap()).unwrap();
    assert_eq!(snapshot["source"], "provider");
    assert_eq!(snapshot["filePath"], "provider://42");
    let first = read_queue_page(&db, &queue.id, 0, 1).unwrap();
    assert_ne!(first.items[0].entry_id, tail.items[0].entry_id);
    // A stale membership view must never replace a live queue or partially create one.
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_playlist_queue BEFORE INSERT ON queue_entries WHEN NEW.position=525 BEGIN SELECT RAISE(ABORT,'injected queue failure'); END;")?;Ok(())}).unwrap();
    assert!(
        create_playlist_queue(
            &db,
            &view,
            QueueOrder::Original,
            QueuePlayMode::Sequential,
            0
        )
        .is_err()
    );
    let queue_count: i64 = db
        .read(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM queues", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(queue_count, 1);
    db.write(|tx|{tx.execute_batch("DROP TRIGGER fail_playlist_queue; UPDATE playlists SET name='并发修改',revision=revision+1 WHERE id='mix';")?;Ok(())}).unwrap();
    assert!(matches!(
        read_playlist_rows(&db, &view, 0..1),
        Err(DbError::StaleRevision { .. })
    ));
    assert!(
        create_playlist_queue(
            &db,
            &view,
            QueueOrder::Original,
            QueuePlayMode::Sequential,
            0
        )
        .is_err()
    );
    let refreshed = open_playlist(&db, "mix", &PlaylistQuery::default()).unwrap();
    assert_eq!(refreshed.playlist.name, "并发修改");
    upsert_tracks(
        &db,
        &[TrackInput {
            title: "最新标题".into(),
            ..tracks[0].clone()
        }],
    )
    .unwrap();
    assert!(read_playlist_rows(&db, &refreshed, 0..1).is_err());
    drop(db);
    let restarted = TwilightDb::open(&file).unwrap();
    let reopened = open_playlist(&restarted, "mix", &PlaylistQuery::default()).unwrap();
    assert_eq!(reopened.entry_ids, view.entry_ids);
    assert_eq!(
        read_playlist_rows(&restarted, &reopened, 1006..1007).unwrap()[0]
            .1
            .track
            .as_ref()
            .unwrap()
            .title,
        "最新标题"
    );
    assert_eq!(
        read_queue_page(&restarted, &queue.id, 1008, 1)
            .unwrap()
            .items[0]
            .track_id,
        "remote:42"
    );
}

#[test]
fn hundred_thousand_occurrences_remain_pageable_and_queue_all_in_source_order() {
    let directory = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(directory.path().join("scale.sqlite")).unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "track".into(),
            title: "长歌单".into(),
            source: "local".into(),
            file_path: "D:/music/one.flac".into(),
            duration: 2.,
            ..Default::default()
        }],
    )
    .unwrap();
    save(&db, &[]);
    db.write(|tx|{
        tx.execute_batch("WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<100000) INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,added_at) SELECT 'mix',i,printf('entry-%06d',i),'track','local','d:/music/one.flac','',1 FROM n;")?; Ok(())
    }).unwrap();
    let view = open_playlist(&db, "mix", &PlaylistQuery::default()).unwrap();
    assert_eq!(view.entry_ids.len(), 100001);
    assert_eq!(view.total_duration, 200002.);
    let tail = read_playlist_rows(&db, &view, 99990..100200).unwrap();
    assert_eq!(tail.len(), 11);
    assert_eq!(tail.last().unwrap().1.item.entry_id, "entry-100000");
    assert!(read_playlist_rows(&db, &view, 0..1001).is_err());
    let queue = create_playlist_queue(
        &db,
        &view,
        QueueOrder::Original,
        QueuePlayMode::Sequential,
        100000,
    )
    .unwrap();
    assert_eq!(queue.total, 100001);
    assert_eq!(queue.index, 100000);
    assert_eq!(
        read_queue_page(&db, &queue.id, 99999, 2)
            .unwrap()
            .items
            .len(),
        2
    );
}
#[test]
fn full_library_search_does_not_truncate_at_two_thousand_candidates() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &(0..10007)
            .map(|index| TrackInput {
                id: format!("search-{index}"),
                title: format!("Shared search result {index:05}"),
                artist: "Artist".into(),
                source: "local".into(),
                file_path: format!("D:/search/{index}.flac"),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let view = twilight_db::library::query_window_snapshot(
        &db,
        &twilight_db::library::LibraryQuery {
            search: Some("Shared search".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(view.total, 10007);
    let mut reader = twilight_db::library::LibraryPagedReader::new(2);
    assert_eq!(reader.hydrate_page_cached(&db, &view, 50).unwrap().len(), 7);
}

#[test]
fn playlist_search_requires_all_raw_terms_including_hyphenated_titles() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &(0..3)
            .map(|index| TrackInput {
                id: format!("t{index}"),
                title: format!("background-{index}"),
                source: "local".into(),
                file_path: format!("D:/background-1-test/{index}.wav"),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let items = (0..3)
        .map(|index| PlaylistItemInput {
            entry_id: None,
            track_id: format!("t{index}"),
            source: "local".into(),
            file_path: format!("D:/background-1-test/{index}.wav"),
            snapshot_json: None,
            added_at: 1,
        })
        .collect::<Vec<_>>();
    save(&db, &items);
    let view = open_playlist(
        &db,
        "mix",
        &PlaylistQuery {
            search: "background-1".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(view.entry_ids.len(), 1);
    assert_eq!(
        read_playlist_rows(&db, &view, 0..1).unwrap()[0]
            .1
            .item
            .track_id,
        "t1"
    );
    let empty = open_playlist(
        &db,
        "mix",
        &PlaylistQuery {
            search: "background-1 missing".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(empty.entry_ids.is_empty());
}
