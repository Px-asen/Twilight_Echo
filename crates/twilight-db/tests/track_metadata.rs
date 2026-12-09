use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use twilight_db::{
    TwilightDb,
    library::{self, TrackInput, TrackPatch, metadata_match},
};

fn seed(db: &TwilightDb) {
    library::upsert_tracks(db, &[TrackInput {
        id:"local:cue".into(), source:"local".into(), title:"海".into(), artist:"Unknown".into(),
        file_path:"D:/Music/disc.flac".into(), duration:180., cue_start_sec:Some(30.), cue_end_sec:Some(210.),
        source_payload_json:Some(json!({"custom":{"retain":true},"lyrics":"embedded","lyricsSource":"embedded","cueRange":{"startSeconds":30,"endSeconds":210}}).to_string()),
        ..Default::default()
    }]).unwrap();
}

#[test]
fn enrichment_and_clear_keep_identity_embedded_fields_extensions_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    seed(&db);
    let cancel = AtomicBool::new(false);
    metadata_match::apply(&db,"local:cue",1,&json!({"artist":"Artist","album":"Album","genre":"Jazz","cover":"https://example.org/cover.jpg","coverSource":"https://example.org/cover.jpg","metadataMatch":{"providerId":"fixture","trackId":"online:1","score":90,"confidence":"high"}}),&cancel).unwrap();
    let row = library::get_track_by_id(&db, "local:cue").unwrap().unwrap();
    assert_eq!(row.version, 2);
    assert_eq!(row.title, "海");
    assert_eq!(row.cue_start_sec, Some(30.));
    let value = metadata_match::read(&db, "local:cue", 2).unwrap();
    assert_eq!(value["custom"]["retain"], true);
    assert_eq!(value["lyrics"], "embedded");
    assert_eq!(value["lyricsSource"], "embedded");
    assert_eq!(value["genre"], "Jazz");
    metadata_match::clear(&db, "local:cue", 2, &cancel).unwrap();
    let reopened = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    let value = metadata_match::read(&reopened, "local:cue", 3).unwrap();
    assert!(value["metadataMatch"].is_null());
    assert_eq!(value["artist"], "Artist");
    assert_eq!(value["album"], "Album");
    assert_eq!(value["coverSource"], "https://example.org/cover.jpg");
}

#[test]
fn stale_cancelled_identity_payload_and_failed_extension_write_leave_track_unchanged() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db);
    let cancel = AtomicBool::new(false);
    assert!(
        metadata_match::apply(
            &db,
            "local:cue",
            1,
            &json!({"id":"remote:1","artist":"Wrong"}),
            &cancel
        )
        .is_err()
    );
    cancel.store(true, Ordering::Release);
    assert!(
        metadata_match::apply(&db, "local:cue", 1, &json!({"artist":"Wrong"}), &cancel).is_err()
    );
    cancel.store(false, Ordering::Release);
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_metadata BEFORE UPDATE ON track_ext BEGIN SELECT RAISE(ABORT,'extension failure');END")?;Ok(())}).unwrap();
    assert!(
        metadata_match::apply(
            &db,
            "local:cue",
            1,
            &json!({"artist":"Wrong","metadataMatch":{}}),
            &cancel
        )
        .is_err()
    );
    assert_eq!(
        library::get_track_by_id(&db, "local:cue")
            .unwrap()
            .unwrap()
            .version,
        1
    );
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_metadata")?;
        Ok(())
    })
    .unwrap();
    library::patch_track(
        &db,
        "local:cue",
        &TrackPatch {
            title: Some("Edited".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        metadata_match::apply(&db, "local:cue", 1, &json!({"artist":"Wrong"}), &cancel).is_err()
    );
    let value = metadata_match::read(&db, "local:cue", 2).unwrap();
    assert_eq!(value["title"], "Edited");
    assert_eq!(value["artist"], "Unknown");
    assert_eq!(value["custom"]["retain"], true);
}
