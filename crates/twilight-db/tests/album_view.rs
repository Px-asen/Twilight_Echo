use std::sync::atomic::AtomicBool;
use twilight_db::{
    TwilightDb,
    album_view::{AlbumFilters, AlbumSort, AlbumViewState},
    collection_search::{CollectionIndexCache, Kind},
    library::{SortDirection, TrackInput, album_member_window, upsert_tracks},
};

#[test]
fn album_genres_preserve_summary_and_configured_separator_across_search() {
    let db = TwilightDb::open_in_memory().unwrap();
    let tracks = [
        ("last", 3, "Ambient|Techno|Jazz|Rock|Pop|Folk|Soul"),
        ("first", 1, "AC/DC|Ambient|未知"),
        ("middle", 2, "Ambient|Electronic|Jazz"),
    ].into_iter().map(|(id, number, genre)| TrackInput {
        id: id.into(), source: "local".into(), title: id.into(), artist: "Artist".into(),
        album: "Genres".into(), file_path: format!("D:/Genres/{id}.wav"),
        track_number: Some(number), genre: genre.into(), ..Default::default()
    }).collect::<Vec<_>>();
    upsert_tracks(&db, &tracks).unwrap();
    let cache = CollectionIndexCache::new(db.clone());
    let page = cache.page(Kind::Albums, "Genres", 0, 30, None).unwrap();
    let item = &page.items[0];
    let query = |search| album_member_window(&db, &item.members, page.revision, search, &AlbumViewState::default()).unwrap();
    assert_eq!(query("").facts.album_genre.as_deref(), Some("AC/DC|Ambient|未知"));
    assert_eq!(query("").facts.album_genres("|"), ["AC/DC", "Ambient", "Electronic", "Jazz", "Techno", "Rock"]);
    assert_eq!(query("middle").facts.album_genres("|"), ["AC/DC", "Ambient", "Electronic", "Jazz"]);
    assert_eq!(query("absent").facts.album_genres("|"), ["AC/DC", "Ambient"]);
    assert_eq!(query("absent").facts.album_genres("/|"), ["AC", "DC", "Ambient"]);
}
#[test]
fn album_query_full_members_ten_orders_six_filters_and_per_album_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("music.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let tracks = (0..402)
        .map(|i| {
            let matched = i < 31;
            let folder = if i == 401 {
                "other"
            } else if i % 2 == 0 {
                "disc-a"
            } else {
                "disc-b"
            };
            TrackInput {
                id: format!("t{i:03}"),
                source: "local".into(),
                title: format!("Title {:03}", 401 - i),
                artist: "Band".into(),
                album: "Shared title".into(),
                file_path: format!(
                    "D:/Music/{folder}/{i}.{}",
                    if matched { "dsf" } else { "mp3" }
                ),
                codec: if matched { "dsf" } else { "mp3" }.into(),
                bits_per_sample: Some(if matched { 24 } else { 8 }),
                sample_rate: Some(if matched { 88200 } else { 44100 }),
                added_at: i + 1,
                disc_number: Some(1),
                track_number: Some(402 - i),
                cover_ref: Some(
                    if i == 401 {
                        "cover://other.png"
                    } else {
                        "cover://shared.png"
                    }
                    .into(),
                ),
                duration: if matched { 3. } else { 2. },
                ..Default::default()
            }
        })
        .collect::<Vec<_>>();
    upsert_tracks(&db, &tracks).unwrap();
    let cache = CollectionIndexCache::new(db.clone());
    let page = cache.page(Kind::Albums, "Shared", 0, 30, None).unwrap();
    assert_eq!(page.total, 2);
    let item = page.items.iter().find(|i| i.members.len() == 401).unwrap();
    let other = page.items.iter().find(|i| i.members.len() == 1).unwrap();
    let id = item.summary["id"].as_str().unwrap().to_owned();
    let oid = other.summary["id"].as_str().unwrap().to_owned();
    let query =
        |s: &AlbumViewState| album_member_window(&db, &item.members, page.revision, "", s).unwrap();
    let default = AlbumViewState::default();
    assert_eq!(default.sort_key, AlbumSort::TrackNumber);
    assert_eq!(query(&default).ids.first().unwrap(), "t400");
    let mut state = AlbumViewState {
        filters: AlbumFilters {
            lossless: true,
            dsd: true,
            sample_rate: Some(88200),
            bit_depth: Some(24),
            provider: Some("local".into()),
            folder: None,
        },
        ..Default::default()
    };
    let f = query(&state);
    assert_eq!(f.ids.len(), 31);
    assert_eq!(f.facts.duration_sec, 833.);
    assert_eq!(
        f.facts.quality_label.as_deref(),
        Some("MP3 · 44.1 kHz · 8 bit")
    );
    assert_eq!(f.snapshot.total_duration, 93.);
    assert!(!f.ids.iter().any(|k| k == "t401"));
    assert_eq!(f.ids[0], "t030");
    state.filters.folder = Some("d:\\MUSIC\\disc-A".into());
    assert_eq!(state.filters.count(), 6);
    assert_eq!(query(&state).ids.len(), 16);
    state.filters.folder = None;
    state.filters.provider = Some("webdav".into());
    assert!(query(&state).ids.is_empty());
    state.filters.provider = Some("local".into());
    state.sort_key = AlbumSort::Title;
    state.sort_direction = SortDirection::Desc;
    state.save(&db, &id).unwrap();
    assert_eq!(AlbumViewState::read(&db, &oid).unwrap(), default);
    use AlbumSort::*;
    for (sort, asc, desc) in [
        (Playlist, "t000", "t400"),
        (Title, "t400", "t000"),
        (Artist, "t000", "t000"),
        (Album, "t000", "t000"),
        (TrackNumber, "t400", "t000"),
        (Duration, "t031", "t000"),
        (Format, "t000", "t031"),
        (SampleRate, "t031", "t000"),
        (AddedAt, "t000", "t400"),
    ] {
        for (direction, expected) in [(SortDirection::Asc, asc), (SortDirection::Desc, desc)] {
            let view = query(&AlbumViewState {
                sort_key: sort,
                sort_direction: direction,
                ..Default::default()
            });
            assert_eq!(view.ids[0], expected, "{sort:?} {direction:?}");
            assert!(view.history_revision.is_none());
        }
    }
    db.write(|tx|{tx.execute(r#"INSERT INTO listening_track_stats(stat_key,last_played_at,source_ids_json,updated_at) VALUES('merged',1234,'[{"trackId":"t276"}]',1234)"#,[])?;Ok(())}).unwrap();
    let by_play = || {
        query(&AlbumViewState {
            sort_key: LastPlayed,
            sort_direction: SortDirection::Desc,
            ..Default::default()
        })
    };
    let initial = by_play();
    assert_eq!(initial.ids[0], "t276");
    db.write(|tx| {
        tx.execute(
            "UPDATE listening_track_stats SET last_played_at=2345 WHERE stat_key='merged'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert_ne!(by_play().history_revision, initial.history_revision);
    let err = twilight_db::music_search::create_search_queue_for_order(
        &db,
        page.revision,
        &initial.versions,
        &[twilight_db::queue::QueueInsertItem {
            track_id: "t276".into(),
            snapshot_json: None,
        }],
        0,
        None,
        Some(&AtomicBool::new(false)),
        twilight_db::queue::QueuePlayMode::Sequential,
        initial.history_revision,
    )
    .unwrap_err();
    assert!(matches!(err, twilight_db::DbError::StaleRevision { .. }));
    let stamp = by_play().history_revision;
    let start:twilight_db::queue_workspace::HistoryEntry=serde_json::from_value(serde_json::json!({
        "id":"actual-native-start","playedAt":"2026-11-21T00:35:00.000Z","playMode":"sequential","track":{"id":"t042","source":"local","title":"Selected","artist":"Band","queueEntryId":"native-row","album":"Shared title","duration":2.0}
    })).unwrap();
    twilight_db::queue_workspace::append_history(&db, start.clone(), 1770000000000).unwrap();
    let played = by_play();
    assert_eq!(played.ids[0], "t042");
    assert_ne!(played.history_revision, stamp);
    twilight_db::queue_workspace::append_history(&db, start, 1770000000001).unwrap();
    assert_eq!(by_play().history_revision, played.history_revision);
    drop(cache);
    drop(db);
    let reopened = TwilightDb::open(&path).unwrap();
    assert_eq!(AlbumViewState::read(&reopened, &id).unwrap(), state);
    default.save(&reopened, &id).unwrap();
    assert_eq!(AlbumViewState::read(&reopened, &id).unwrap(), default);
}
