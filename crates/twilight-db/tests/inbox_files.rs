use serde_json::json;
use twilight_db::{
    TwilightDb, inbox_files,
    inbox_store::{self, InboxKind, InboxStatus},
    library::{self, TrackInput, TrackPatch},
};

fn seed(db: &TwilightDb) {
    library::upsert_tracks(db,&[
        TrackInput{id:"a".into(),source:"local".into(),title:"Filename".into(),artist:"Artist".into(),album:"Album".into(),genre:String::new(),file_path:"C:/Music/Filename.wav".into(),source_payload_json:Some(json!({"id":"a","source":"local","title":"Filename","artist":"Artist","album":"Album","genre":"","filePath":"C:/Music/Filename.wav","fileName":"Filename.wav","size":5,"duration":0,"cover":null,"metadataMatch":{"providerId":"fixture","trackId":"remote-a","confidence":"medium","score":0.7}}).to_string()),..Default::default()},
        TrackInput{id:"b".into(),source:"local".into(),title:"Complete title".into(),artist:"Artist".into(),album:"Album".into(),genre:String::new(),file_path:"C:/Music/b.wav".into(),cover_source:Some("fixture:cover".into()),..Default::default()},
    ]).unwrap();
}

#[test]
fn files_use_original_issue_meaning_and_imported_decision_identity() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db);
    let view = inbox_files::read(&db, None).unwrap();
    assert_eq!(
        view.items.len(),
        3,
        "coverSource counts as a cover; genre is not a required file tag"
    );
    assert_eq!(
        view.counts(InboxStatus::Pending),
        inbox_files::Counts {
            cover: 1,
            tags: 1,
            enrichment: 1,
            duplicate: 0
        }
    );
    assert!(
        view.items
            .iter()
            .any(|i| i.reason == "标题可能来自文件名，请人工核对")
    );
    assert!(
        view.items
            .iter()
            .any(|i| i.reason == "已有 fixture 中等置信度补全，请核对标签和封面")
    );
    let item = &view.items[0];
    assert_eq!(
        item.key,
        json!([
            json!(["a", r"c:\music\filename.wav", null, null]).to_string(),
            "cover",
            ""
        ])
        .to_string()
    );
    assert!(!item.fingerprint.is_empty());
    let fingerprint: serde_json::Value = serde_json::from_str(&item.fingerprint).unwrap();
    assert_eq!(fingerprint[5], "");
    db.write(|tx|{tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES('core:inbox',1,?1,1)",[json!({(item.key.clone()):{"fingerprint":item.fingerprint,"status":"ignored","order":1}}).to_string()])?;Ok(())}).unwrap();
    let imported = inbox_files::read(&db, None).unwrap();
    assert_eq!(imported.items[0].status, InboxStatus::Ignored);
    let marked = inbox_files::mark(&db, &imported, &[1, 2], InboxStatus::Done).unwrap();
    assert_eq!(marked.counts(InboxStatus::Done).total(), 2);
    assert_eq!(
        library::get_browse_revision(&db, "library").unwrap(),
        view.library_revision
    );
    let reopened = inbox_files::mark(&db, &marked, &[0], InboxStatus::Pending).unwrap();
    assert_eq!(reopened.items[0].status, InboxStatus::Pending);
    library::patch_track(
        &db,
        "a",
        &TrackPatch {
            title: Some("Changed".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let before = inbox_store::load_decisions(&db).unwrap();
    assert!(inbox_files::mark(&db, &reopened, &[0], InboxStatus::Done).is_err());
    assert_eq!(inbox_store::load_decisions(&db).unwrap(), before);
    let fresh = inbox_files::read(&db, None).unwrap();
    assert!(
        fresh
            .items
            .iter()
            .filter(|i| i.track["id"] == "a")
            .all(|i| i.status == InboxStatus::Pending)
    );
}

#[test]
fn duplicates_are_explicit_per_member_and_fenced_to_library_revision() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db);
    let initial = inbox_files::read(&db, None).unwrap();
    assert_eq!(initial.counts(InboxStatus::Pending).duplicate, 0);
    let evidence = json!({"groups":[{"key":"same","kind":"contentHash","confidence":"exact","items":[{"id":"a","filePath":"C:/Music/Filename.wav","size":5,"duration":0,"title":"Filename","artist":"Artist","album":"Album"},{"id":"b","filePath":"C:/Music/b.wav","size":5,"duration":0,"title":"Complete title","artist":"Artist","album":"Album"}]}]});
    let reviewed = inbox_files::read(&db, Some((initial.library_revision, &evidence))).unwrap();
    assert_eq!(
        reviewed
            .filtered(Some(InboxKind::Duplicate), InboxStatus::Pending)
            .len(),
        2
    );
    assert!(
        reviewed
            .items
            .iter()
            .filter(|i| i.kind == InboxKind::Duplicate)
            .all(|i| i.reason.contains("仅供复核"))
    );
    assert!(inbox_files::read(&db, Some((initial.library_revision - 1, &evidence))).is_err());
}

#[test]
fn missing_optional_metadata_matches_original_imported_fingerprint() {
    let db = TwilightDb::open_in_memory().unwrap();
    library::upsert_tracks(&db,&[TrackInput{id:"plain".into(),source:"local".into(),title:"Title".into(),artist:"Artist".into(),album:"Album".into(),file_path:"C:/Music/plain.wav".into(),source_payload_json:Some(json!({"id":"plain","source":"local","title":"Title","artist":"Artist","album":"Album","filePath":"C:/Music/plain.wav","fileName":"plain.wav","duration":0,"size":0,"cover":null}).to_string()),..Default::default()}]).unwrap();
    let view = inbox_files::read(&db, None).unwrap();
    let identity = json!(["plain", r"c:\music\plain.wav", null, null]).to_string();
    assert_eq!(
        view.items[0].fingerprint,
        json!([
            identity, "Title", "Artist", "Album", null, null, null, null, 0, 0, null, false, null
        ])
        .to_string()
    );
}

#[test]
fn explicit_null_optional_tags_survive_projection() {
    let db = TwilightDb::open_in_memory().unwrap();
    library::upsert_tracks(
        &db,
        &[TrackInput {
            id: "nullable".into(),
            source: "local".into(),
            title: "Title".into(),
            file_path: "C:/Music/null.wav".into(),
            source_payload_json: Some(
                json!({"id":"nullable","source":"local","genre":null,"albumArtist":null})
                    .to_string(),
            ),
            ..Default::default()
        }],
    )
    .unwrap();
    let view = inbox_files::read(&db, None).unwrap();
    let track = &view.items.first().unwrap().track;
    assert_eq!(track.get("genre"), Some(&serde_json::Value::Null));
    assert_eq!(track.get("albumArtist"), Some(&serde_json::Value::Null));
}
