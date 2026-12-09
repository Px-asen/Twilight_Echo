use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    library::{TrackInput, upsert_tracks},
    local_catalog,
    metadata_work::{self, Command},
    music_ratings::RecordingSelection,
};
#[test]
fn recording_credits_use_confirmed_identity_and_fenced_pages() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "a1".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            file_path: "C:/Music/song.flac".into(),
            source: "local".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    local_catalog::backfill_batch(&db, 200).unwrap();
    let id = RecordingSelection::read(&db, "local", "a1", 0, None)
        .unwrap()
        .detail
        .unwrap()
        .entity_id;
    let read = |offset: usize, revision: Value| {
        metadata_work::execute(
            &db,
            Command::TrackMetadataRead,
            json!([id, "zh-Hans", "local", offset, revision]),
        )
    };
    let initial = read(0, Value::Null).unwrap();
    assert!(initial["credits"].is_null());
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../scripts/fixtures/track-info-data.json"
    ))
    .unwrap();
    db.write(|tx|{
        let r=&fixture["reference"];let target=fixture["target"].as_str().unwrap();
        tx.execute("INSERT INTO identity_targets VALUES(?1,'musicbrainz','recording',?2,'Song')",(target,r["value"].as_str()))?;
        tx.execute("INSERT INTO metadata_identity_refs VALUES('musicbrainz','recording','mbid',?1,?2)",(r["value"].as_str(),target))?;
        tx.execute("INSERT INTO metadata_identity_links VALUES('test-link',?1,'recording',1,?2,'confirmed') ON CONFLICT(entity_id,kind) DO UPDATE SET target_id=excluded.target_id,state='confirmed',revision=1",(&id,target))?;
        tx.execute("INSERT INTO metadata_credit_sets VALUES(?1,'musicbrainz',1,1)",[target])?;
        for i in 0..21{let c=&fixture["credits"][i%2];tx.execute("INSERT INTO metadata_credits VALUES(?1,'musicbrainz',?2,?3)",(target,i as i64,c.to_string()))?;}Ok(())
    }).unwrap();
    let first = read(0, Value::Null).unwrap();
    assert_eq!(first["detail"]["link"]["state"], "confirmed");
    assert_eq!(first["credits"]["total"], 21);
    assert_eq!(first["credits"]["items"].as_array().unwrap().len(), 20);
    assert_eq!(first["credits"]["truncated"], true);
    assert_eq!(first["credits"]["items"][0], fixture["credits"][0]);
    let revision = first["credits"]["revision"].clone();
    let second = read(20, revision.clone()).unwrap();
    assert_eq!(second["credits"]["items"].as_array().unwrap().len(), 1);
    db.write(|tx| {
        tx.execute("UPDATE metadata_credit_sets SET revision=2", [])?;
        Ok(())
    })
    .unwrap();
    assert!(read(20, revision).is_err());
    db.write(|tx|{tx.execute("UPDATE metadata_identity_links SET state='unresolved',target_id=NULL,revision=2 WHERE entity_id=?",[&id])?;Ok(())}).unwrap();
    assert!(read(0, Value::Null).unwrap()["credits"].is_null());
    let exact = metadata_work::execute(
        &db,
        Command::ExplorationDetailRead,
        json!(["lookup",{"reference":fixture["credits"][0]["personRef"]},{}]),
    )
    .unwrap();
    assert!(
        exact["entity"].is_null(),
        "an uncached exact person reference must not resolve by display name"
    );
    assert!(exact["token"].is_object());
}
