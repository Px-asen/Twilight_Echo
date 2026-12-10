use serde_json::json;
use twilight_db::{
    DbResult, TwilightDb,
    library::get_browse_revision,
    manual_members::{Edit, Members, open_projection, replace_reference},
    personal::{PlaylistItemInput, get_playlist_items, upsert_playlist},
    playlist_view::{PlaylistQuery, open_playlist},
};
fn row(key: &str, id: &str, source: &str, title: &str, duration: u32) -> PlaylistItemInput {
    PlaylistItemInput{entry_id:Some(key.into()),track_id:id.into(),source:source.into(),file_path:id.into(),snapshot_json:Some(json!({"id":id,"source":source,"title":title,"album":title,"duration":duration,"format":"flac","filePath":id,"sampleRate":duration*1000,"trackNumber":duration}).to_string()),added_at:1}
}
fn save(d: &TwilightDb, id: &str, v: &[PlaylistItemInput]) -> DbResult<()> {
    upsert_playlist(d, id, id, "manual", "", None, false, None, None, v)
}
#[test]
fn scoped_actions_keep_source_identity_and_do_not_retarget_reused_positions() -> DbResult<()> {
    let d = TwilightDb::open_in_memory()?;
    save(
        &d,
        "source",
        &[
            row("a", "one", "local", "Delta", 4),
            row("b", "mock:2", "mock", "Alpha", 2),
            row("c", "mock:2", "mock", "Alpha (repeat)", 2),
            row("d", "other", "local", "Last", 3),
        ],
    )?;
    save(&d, "target", &[row("pre", "one", "local", "Original", 4)])?;
    let q = PlaylistQuery::default();
    let view = open_playlist(&d, "source", &q)?;
    let m = Members::capture(&d, &view, 1, &[(0, 3)])?;
    assert!(m.uses_selection);
    assert_eq!(m.tracks.len(), 3);
    assert_eq!(m.snapshots()?[1]["source"], "mock");
    assert_eq!(m.edit(&d, Edit::Add("target".into()))?, 1);
    assert_eq!(m.edit(&d, Edit::Add("target".into()))?, 0);
    let target = get_playlist_items(&d, "target")?;
    assert_eq!(target[0].entry_id, "pre");
    assert_eq!(target[1].track_id, "mock:2");
    assert_eq!(target[1].source, "mock");
    assert_eq!(m.edit(&d, Edit::Move("target".into()))?, 3);
    assert_eq!(get_playlist_items(&d, "source")?[0].entry_id, "d");
    assert!(m.edit(&d, Edit::Remove).is_err());
    let original = get_playlist_items(&d, "target")?[1].entry_id.clone();
    let before = get_browse_revision(&d, "playlists")?;
    let replacement = json!({"id":"mock:9","source":"mock","filePath":"mock:9","title":"New","duration":9,"album":"A"});
    assert!(replace_reference(&d, before - 1, "mock:2", &replacement).is_err());
    assert_eq!(replace_reference(&d, before, "mock:2", &replacement)?, 1);
    let t = get_playlist_items(&d, "target")?;
    assert_eq!(t[1].entry_id, original);
    assert_eq!(t[1].track_id, "mock:9");
    Ok(())
}
#[test]
fn order_ties_and_fenced_replacement_across_repeated_occurrences() -> DbResult<()> {
    let d = TwilightDb::open_in_memory()?;
    save(
        &d,
        "a",
        &[
            row("e1", "old", "local", "Z", 4),
            row("e2", "new", "mock", "A", 2),
            row("e3", "other", "local", "B", 2),
        ],
    )?;
    save(&d, "b", &[row("keep", "old", "local", "Z", 4)])?;
    let cmp = |key: &str| -> Vec<String> {
        open_projection(&d, "a", &Default::default(), key)
            .unwrap()
            .entry_ids
            .to_vec()
    };
    for key in ["title", "album", "duration", "sampleRate", "trackNumber"] {
        assert_eq!(cmp(&format!("manual:{key}:asc")), ["e2", "e3", "e1"]);
    }
    assert_eq!(cmp("manual:playlist:desc"), ["e1", "e2", "e3"]);
    assert_eq!(cmp("manual:duration:desc"), ["e1", "e2", "e3"]);
    let rev = get_browse_revision(&d, "playlists")?;
    let snapshot =
        json!({"id":"new","title":"picked","source":"mock","filePath":"mock:new","lyrics":null});
    assert_eq!(replace_reference(&d, rev, "old", &snapshot)?, 2);
    let a = get_playlist_items(&d, "a")?;
    assert_eq!(
        a.iter().map(|v| v.entry_id.as_str()).collect::<Vec<_>>(),
        ["e1", "e3"]
    );
    assert_eq!(a[0].track_id, "new");
    assert_eq!(get_playlist_items(&d, "b")?[0].entry_id, "keep");
    Ok(())
}
