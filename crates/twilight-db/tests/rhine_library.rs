use serde_json::{Value, json};
use twilight_db::{
    DbError, TwilightDb,
    library::{TrackInput, TrackPatch, patch_track, upsert_tracks},
    rhine_library::Reader,
};

fn source() -> Value {
    serde_json::from_str(include_str!("fixtures/rhine_library_reference.json")).unwrap()
}
fn seed(db: &TwilightDb, fixture: &Value) {
    let tracks: Vec<_> = fixture["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            let mut t = TrackInput::default();
            t.id = v["id"].as_str().unwrap().into();
            t.title = v["title"].as_str().unwrap().into();
            t.artist = v["artist"].as_str().unwrap().into();
            t.album = v["album"].as_str().unwrap().into();
            t.file_path = v["filePath"].as_str().unwrap().into();
            t.source = "local".into();
            t.genre = v["genre"].as_str().unwrap().into();
            t.duration = v["duration"].as_f64().unwrap();
            t.disc_number = v["discNumber"].as_i64();
            t.track_number = v["trackNumber"].as_i64();
            t.codec = v["format"].as_str().unwrap().into();
            t.bits_per_sample = v["bitDepth"].as_i64();
            t.sample_rate = v["sampleRate"].as_i64();
            t.bitrate = v["bitrate"].as_i64();
            t.cover_ref = v["cover"].as_str().map(str::to_owned);
            t.release_date = v["releaseDate"].as_str().map(str::to_owned);
            t.year = v["year"].as_i64();
            t.source_payload_json = Some(v.to_string());
            t
        })
        .collect();
    upsert_tracks(db, &tracks).unwrap();
}

#[test]
fn matches_original_ids_members_order_audio_and_three_pages() {
    let original = source();
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db, &original);
    let reader = Reader::new(db);
    let mut offset = 0;
    let mut revision = None;
    let mut albums = Vec::new();
    let mut sizes = Vec::new();
    loop {
        let page = reader.page(offset, 100, revision).unwrap();
        assert_eq!(page.total, original["total"].as_u64().unwrap() as usize);
        assert_eq!(
            json!(page.genres.iter().map(|g| &g.name).collect::<Vec<_>>()),
            original["genres"]
        );
        revision = Some(page.revision);
        offset += page.albums.len();
        sizes.push(page.albums.len());
        albums.extend(page.albums);
        if offset >= page.total {
            break;
        }
    }
    assert_eq!(sizes, [100, 100, 9]);
    let expected = original["albums"].as_array().unwrap();
    for (a, b) in albums.iter().zip(expected) {
        assert_eq!(a.id, b["id"], "{} stable ID", a.title);
        assert_eq!(a.collection_id, b["collectionId"]);
        assert_eq!(a.title, b["title"]);
        assert_eq!(a.artist, b["artist"]);
        assert_eq!(a.year, b["year"].as_i64());
        assert_eq!(a.genre_id, b["genreId"]);
        assert_eq!(json!(a.cover_url), b["cover"]);
        assert_eq!(json!(a.track_count), b["trackCount"]);
        assert_eq!(Some(a.total_duration), b["totalDuration"].as_f64());
        assert_eq!(json!(a.disc_count), b["discCount"]);
        assert_eq!(
            json!(a.tracks.iter().map(|t| &t.id).collect::<Vec<_>>()),
            b["trackIds"]
        );
        for t in &a.tracks {
            assert_eq!(t.album_id, a.id);
            assert_eq!(t.format, "flac");
            assert_eq!(t.sample_rate, Some(96000));
            assert_eq!(t.bits_per_sample, Some(24));
            assert_eq!(t.bitrate, Some(2_000_000));
            assert_eq!(t.duration, 123.5);
        }
    }
}

#[test]
fn refuses_changed_revision_and_retains_previous_snapshot() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db, &source());
    let reader = Reader::new(db.clone());
    let before = reader.page(0, 100, None).unwrap();
    patch_track(
        &db,
        "r0",
        &TrackPatch {
            title: Some("Changed".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(matches!(
        reader.page(100, 100, Some(before.revision)),
        Err(DbError::StaleRevision { .. })
    ));
    assert_eq!(before.albums.len(), 100);
    let after = reader.page(0, 100, None).unwrap();
    assert!(after.revision > before.revision);
    assert_eq!(
        after
            .albums
            .iter()
            .flat_map(|a| &a.tracks)
            .find(|t| t.id == "r0")
            .unwrap()
            .title,
        "Changed"
    );
}

#[test]
fn empty_library_and_out_of_range_are_complete_bounded_pages() {
    let db = TwilightDb::open_in_memory().unwrap();
    let reader = Reader::new(db);
    let empty = reader.page(0, 100, None).unwrap();
    assert_eq!(empty.total, 0);
    assert!(empty.albums.is_empty() && empty.genres.is_empty());
    assert!(reader.page(0, 101, None).is_err());
    assert!(reader.page(0, 0, None).is_err());
    assert!(reader.page(10_000_001, 1, None).is_err());
    assert!(reader.page(100, 1, None).unwrap().albums.is_empty());
}

#[test]
fn host_list_detail_and_search_match_original_album_identity_and_local_order() {
    let original: Value =
        serde_json::from_str(include_str!("fixtures/rhine_host_library_reference.json")).unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db, &source());
    let reader = Reader::new(db.clone());
    let page = reader.list(0, 500).unwrap();
    assert_eq!(page.total, 209);
    assert!(page.albums.iter().all(|a| a.tracks.is_empty()));
    assert_eq!(json!(page.albums.iter().map(|a|json!({"id":a.id,"title":a.title,"artist":a.artist,"trackCount":a.track_count})).collect::<Vec<_>>()),original["summaries"]);
    let detailed = reader
        .album(original["detailed"]["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        json!(detailed.tracks.iter().map(|t| &t.id).collect::<Vec<_>>()),
        original["detailed"]["tracks"]
    );
    assert!(reader.album("missing").unwrap().is_none());
    for expected in original["searches"].as_array().unwrap() {
        let query = expected["query"].as_str().unwrap();
        let albums = reader.search_albums(query).unwrap();
        assert_eq!(
            json!(albums.albums.iter().map(|a| &a.id).collect::<Vec<_>>()),
            expected["albums"],
            "album search: {query}"
        );
        let (_, tracks) = reader.search_tracks(query).unwrap();
        assert_eq!(
            json!(
                tracks
                    .iter()
                    .map(|t| json!({"id":t["id"],"albumId":t["albumId"]}))
                    .collect::<Vec<_>>()
            ),
            expected["tracks"],
            "track search: {query}"
        );
    }
    let revision = page.revision;
    patch_track(
        &db,
        "r0",
        &TrackPatch {
            album: Some("Changed album".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(reader.track_albums(&["r0".into()], revision).is_err());
}
