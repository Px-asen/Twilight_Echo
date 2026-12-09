use twilight_db::TwilightDb;
use twilight_db::library::{
    LibraryPagedReader, LibraryQuery, LibrarySort, SortDirection, TrackInput,
    query_window_snapshot, upsert_tracks,
};

#[test]
fn same_revision_different_queries_do_not_share_cached_rows() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    upsert_tracks(
        &db,
        &(0..4)
            .map(|i| TrackInput {
                id: format!("track-{i}"),
                title: format!("Song {i}"),
                file_path: format!("D:/music/{i}.flac"),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let asc = query_window_snapshot(&db, &LibraryQuery::default()).unwrap();
    let desc = query_window_snapshot(
        &db,
        &LibraryQuery {
            sort: LibrarySort::Title,
            direction: SortDirection::Desc,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(asc.library_revision, desc.library_revision);
    let mut reader = LibraryPagedReader::new(8);
    assert_eq!(
        reader.hydrate_page_cached(&db, &asc, 0).unwrap()[0].id,
        "track-0"
    );
    assert_eq!(
        reader.hydrate_page_cached(&db, &desc, 0).unwrap()[0].id,
        "track-3"
    );
    assert_eq!(
        reader.hydrate_page_cached(&db, &asc, 0).unwrap()[0].id,
        "track-0"
    );
}
