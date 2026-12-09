use twilight_db::{
    TwilightDb,
    album_view::{AlbumSort, AlbumViewState},
    library::{SortDirection, TrackInput, catalog_table_window, upsert_tracks},
};
#[test]
fn whole_catalog_sorts_and_filters_without_sharing_album_preferences() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("library.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let mut rows = (0..415)
        .map(|i| TrackInput {
            id: format!("t{i}"),
            title: format!("Tide {:03}", i % 15),
            artist: "Same Artist".into(),
            album: format!("Release {}", i % 4),
            file_path: format!("D:/Catalog/table/{i}.flac"),
            source: "local".into(),
            duration: (i + 1) as f64,
            codec: if i % 3 == 0 {
                "DSF".into()
            } else {
                "FLAC".into()
            },
            bits_per_sample: Some(if i % 3 == 0 { 1 } else { 24 }),
            sample_rate: Some(if i % 3 == 0 { 2822400 } else { 44100 }),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    rows[414].title = "Different".into();
    upsert_tracks(&db, &rows).unwrap();
    let mut state = AlbumViewState::read_catalog(&db).unwrap();
    assert_eq!(state.sort_key, AlbumSort::Title);
    state.sort_key = AlbumSort::Duration;
    state.sort_direction = SortDirection::Desc;
    state.filters.dsd = true;
    state.filters.provider = Some("local".into());
    state.filters.sample_rate = Some(2822400);
    state.filters.bit_depth = Some(1);
    let view = catalog_table_window(&db, "tide", &state).unwrap();
    assert_eq!(view.ids.len(), 138);
    assert_eq!(view.ids[0], "t411");
    assert_eq!(view.ids[137], "t0");
    state.save_catalog(&db).unwrap();
    assert_eq!(
        AlbumViewState::read(&db, "allSongs:").unwrap(),
        AlbumViewState::default()
    );
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(AlbumViewState::read_catalog(&db).unwrap(), state);
    state.filters.provider = Some("absent".into());
    assert!(
        catalog_table_window(&db, "", &state)
            .unwrap()
            .ids
            .is_empty()
    );
}
