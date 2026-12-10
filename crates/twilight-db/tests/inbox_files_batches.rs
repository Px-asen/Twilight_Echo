use twilight_db::{
    TwilightDb, inbox_files,
    inbox_store::{InboxKind, InboxStatus},
    library::{self, TrackInput},
};
#[test]
fn marks_across_three_pages_persist_and_a_concurrent_decision_cannot_be_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let tracks = (0..151)
        .map(|n| TrackInput {
            id: format!("track-{n}"),
            source: "local".into(),
            title: format!("Track number {n}"),
            artist: "Artist".into(),
            album: "Album".into(),
            file_path: format!("C:/Music/{n}.wav"),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    library::upsert_tracks(&db, &tracks).unwrap();
    let before = library::get_browse_revision(&db, "library").unwrap();
    let mut view = inbox_files::read(&db, None).unwrap();
    let indexes = view.filtered(Some(InboxKind::Cover), InboxStatus::Pending);
    assert_eq!(indexes.len(), 151);
    assert_eq!(
        indexes.chunks(50).map(|p| p.len()).collect::<Vec<_>>(),
        [50, 50, 50, 1]
    );
    assert!(inbox_files::mark(&db, &view, &indexes, InboxStatus::Done).is_err());
    for batch in indexes.chunks(128) {
        view = inbox_files::mark(&db, &view, batch, InboxStatus::Done).unwrap();
    }
    assert_eq!(view.counts(InboxStatus::Done).cover, 151);
    assert_eq!(
        library::get_browse_revision(&db, "library").unwrap(),
        before
    );
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    let persisted = inbox_files::read(&db, None).unwrap();
    assert_eq!(persisted.counts(InboxStatus::Done).cover, 151);
    let next = inbox_files::mark(&db, &persisted, &[indexes[50]], InboxStatus::Ignored).unwrap();
    assert_eq!(next.counts(InboxStatus::Ignored).cover, 1);
    assert!(inbox_files::mark(&db, &persisted, &[indexes[0]], InboxStatus::Pending).is_err());
    let fresh = inbox_files::read(&db, None).unwrap();
    assert_eq!(fresh.counts(InboxStatus::Done).cover, 150);
    assert_eq!(fresh.counts(InboxStatus::Ignored).cover, 1);
    assert_eq!(
        library::get_track_by_id(&db, "track-50")
            .unwrap()
            .unwrap()
            .title,
        "Track number 50"
    );
}
