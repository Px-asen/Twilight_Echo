use twilight_db::{
    TwilightDb, file_tags,
    library::{self, TrackInput, TrackPatch},
};
fn track(id: &str, path: &str) -> TrackInput {
    TrackInput {
        id: id.into(),
        source: "local".into(),
        title: "Before".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        file_path: path.into(),
        ..Default::default()
    }
}
#[test]
fn physical_selection_keeps_incarnation_and_rejects_stale_preview() {
    let db = TwilightDb::open_in_memory().unwrap();
    let revision = library::upsert_tracks(
        &db,
        &[track("a", "C:/Music/a.wav"), track("b", "C:/Music/b.wav")],
    )
    .unwrap();
    let selected = file_tags::capture(&db, &["a".into(), "a".into()], revision).unwrap();
    assert_eq!(selected.local_tracks, 1);
    assert_eq!(selected.files.len(), 1);
    assert_eq!(selected.files[0].before["title"], "Before");
    file_tags::validate(&db, &selected).unwrap();
    library::patch_track(
        &db,
        "a",
        &TrackPatch {
            title: Some("Elsewhere".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(file_tags::validate(&db, &selected).is_err());
    assert!(file_tags::capture(&db, &["a".into()], revision).is_err());
    assert_eq!(
        library::get_track_by_id(&db, "a").unwrap().unwrap().title,
        "Elsewhere"
    );
}
#[test]
fn cue_segments_cannot_authorize_physical_tag_writes() {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut cue = track("cue", "C:/Music/album.flac");
    cue.cue_start_sec = Some(0.);
    cue.cue_end_sec = Some(42.);
    let revision = library::upsert_tracks(&db, &[cue]).unwrap();
    assert!(
        file_tags::capture(&db, &["cue".into()], revision)
            .unwrap_err()
            .to_string()
            .contains("CUE")
    );
}
#[test]
fn deduplicated_file_still_fences_every_selected_row() {
    let db = TwilightDb::open_in_memory().unwrap();
    let revision = library::upsert_tracks(
        &db,
        &[
            track("first", "C:/Music/shared.wav"),
            track("second", r"c:\music\shared.wav"),
        ],
    )
    .unwrap();
    let chosen = file_tags::capture(&db, &["first".into(), "second".into()], revision).unwrap();
    assert_eq!(chosen.local_tracks, 2);
    assert_eq!(chosen.files.len(), 1);
    library::patch_track(
        &db,
        "second",
        &TrackPatch {
            title: Some("Changed elsewhere".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(file_tags::validate(&db, &chosen).is_err());
}
