use twilight_db::{
    TwilightDb,
    folder_browse::summaries,
    library::{LibraryPagedReader, LibraryQuery, TrackInput, query_window_snapshot, upsert_tracks},
};

#[test]
fn rooted_counts_search_and_queue_snapshot_share_literal_windows_membership() {
    let db = TwilightDb::open_in_memory().unwrap();
    let tracks = [
        (
            "a",
            "D:/Library/100%_Live/Set/01.wav",
            "Glass",
            "",
            Some("first"),
        ),
        ("b", "d:/library/100%_live/02.wav", "Drums", "", Some("zzz")),
        ("c", "D:/Library/100XXLive/03.wav", "Other", "", None),
        (
            "d",
            "D:/Library/100%_Live/Set/04.wav",
            "Bass",
            "D:/Outside",
            None,
        ),
        (
            "e",
            "C:/Outside/05.wav",
            "Other",
            "D:/Library/100%_Live",
            None,
        ),
        (
            "f",
            "D:/Library/Rooted/06.wav",
            "Redirected",
            "D:/Library/100%_Live",
            None,
        ),
    ]
    .map(|(id, file, title, dir, cover)| TrackInput {
        id: id.into(),
        title: title.into(),
        file_path: file.into(),
        duration: 60.,
        source_payload_json: Some(serde_json::json!({"dir":dir}).to_string()),
        cover_ref: cover.map(str::to_owned),
        ..Default::default()
    });
    upsert_tracks(&db, &tracks).unwrap();
    let roots = vec!["D:\\Library".into(), "d:/LIBRARY/100%_Live/Set".into()];
    let all = summaries(&db, &roots, "").unwrap();
    assert_eq!(all.len(), 4);
    let parent = all
        .iter()
        .find(|g| g.name.eq_ignore_ascii_case("100%_Live"))
        .unwrap();
    assert_eq!(
        (
            parent.track_count,
            parent.total_duration,
            parent.cover_ref.as_deref()
        ),
        (4, 240., Some("first"))
    );
    assert_eq!(
        all.iter()
            .find(|g| g.name == "Library")
            .unwrap()
            .track_count,
        5
    );
    let hits = summaries(&db, &roots, "G-lass").unwrap();
    assert_eq!(hits.len(), 3);
    assert!(hits.iter().any(|s| s.track_count == 4));
    let ids = |roots: Vec<String>, q: Option<String>| {
        let snapshot = query_window_snapshot(
            &db,
            &LibraryQuery {
                folder_roots: Some(roots),
                dir_path: Some("D:/LIBRARY/100%_Live".into()),
                search: q,
                ..Default::default()
            },
        )
        .unwrap();
        let pager = LibraryPagedReader::new(2);
        pager
            .hydrate_window(&db, &snapshot, 0, snapshot.total)
            .unwrap()
            .items
            .into_iter()
            .map(|x| x.id)
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        ids(roots.clone(), None),
        ["a", "b", "d", "f"].map(String::from).into()
    );
    assert_eq!(
        ids(roots, Some("Glass".into())),
        ["a"].map(String::from).into()
    );
    assert_eq!(ids(vec![], None), ["b", "e", "f"].map(String::from).into());
}
#[test]
fn folder_filter_and_sort_survive_reopen_without_overwriting_other_table_preferences() {
    use twilight_db::{
        album_view::AlbumViewState,
        library::{SortDirection, folder_table_window},
    };
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("music.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let root = "D:/Sessions";
    let folder = "D:/Sessions/Set";
    let tracks = [
        ("a", "Glass", "Set", 96000),
        ("b", "Arrival", "Set/Live", 96000),
        ("c", "Outside", "Not Set", 96000),
        ("d", "Prelude", "Set", 44100),
    ]
    .map(|(id, title, dir, hz)| TrackInput {
        id: id.into(),
        title: title.into(),
        duration: 12.,
        file_path: format!("{root}/{dir}/{id}.wav"),
        sample_rate: Some(hz),
        ..Default::default()
    });
    upsert_tracks(&db, &tracks).unwrap();
    let roots = vec![root.into()];
    let mut prefs = AlbumViewState::catalog_default();
    prefs.sort_direction = SortDirection::Desc;
    prefs.filters.sample_rate = Some(96000);
    prefs.save_folder(&db, folder).unwrap();
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    let restored = AlbumViewState::read_folder(&db, "d:\\SESSIONS\\SET").unwrap();
    assert_eq!(restored, prefs);
    assert_eq!(
        AlbumViewState::read_catalog(&db).unwrap(),
        AlbumViewState::catalog_default()
    );
    assert_eq!(
        AlbumViewState::read_folder(&db, root).unwrap(),
        AlbumViewState::catalog_default()
    );
    let w = folder_table_window(&db, folder, &roots, "", &restored).unwrap();
    assert_eq!(w.ids, ["a", "b"]);
    assert_eq!(w.snapshot.total_duration, 24.);
    assert_eq!(
        folder_table_window(&db, folder, &roots, "arrival", &restored)
            .unwrap()
            .ids,
        ["b"]
    );
}
