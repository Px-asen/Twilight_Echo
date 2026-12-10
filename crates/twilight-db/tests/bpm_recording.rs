use serde_json::{Value, json};
use twilight_db::{
    TwilightDb, bpm,
    library::{PhysicalFileInput, TrackInput, commit_scanned_library, get_track_by_id},
    music_search::track_data,
};
fn scan(db: &TwilightDb, path: &str, size: i64) {
    let file = PhysicalFileInput {
        file_key: "file-a".into(),
        abs_path: path.into(),
        size,
        mtime_ms: 12000,
        ..Default::default()
    };
    let track = TrackInput {
        id: "recording-a".into(),
        source: "local".into(),
        file_key: "file-a".into(),
        file_path: path.into(),
        title: "A".into(),
        album: "A".into(),
        ..Default::default()
    };
    commit_scanned_library(db, &[file], &[], &[track]).unwrap()
}
fn data(db: &TwilightDb) -> Value {
    let t = get_track_by_id(db, "recording-a").unwrap().unwrap();
    db.read(|c| track_data(c, &t)).unwrap()
}
#[test]
fn identity_merge_and_clear_only_the_derived_analysis() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("music.sqlite");
    let path = "D:/Library/A.wav";
    let db = TwilightDb::open(&file).unwrap();
    scan(&db, path, 128);
    db.write(|tx|{tx.execute("INSERT INTO track_ext(track_id,source_payload_json) VALUES('recording-a',?1) ON CONFLICT(track_id) DO UPDATE SET source_payload_json=excluded.source_payload_json",[json!({"bpm":114,"unrelated":"keep"}).to_string()])?;Ok(())}).unwrap();
    let alias = bpm::source(&db, "transient-queue-id", path)
        .unwrap()
        .unwrap();
    assert_eq!(alias.tag, Some(114.));
    assert_eq!(alias.recording.id, "recording-a");
    assert!(
        bpm::source(&db, "recording-a", "D:/Library/Other.wav")
            .unwrap()
            .is_none()
    );
    let payload = json!({"bpm":117.5,"confidence":0.002,"source":"analyzed","analyzedAt":"2026-11-21T14:00:00Z","algorithmVersion":1,"variableTempo":false,"tempoMap":[{"startMs":0,"endMs":15000,"bpm":117.5,"confidence":0.002}]});
    assert!(bpm::save(&db, &alias.recording, &payload).unwrap());
    let version = get_track_by_id(&db, "recording-a")
        .unwrap()
        .unwrap()
        .version;
    assert!(bpm::save(&db, &alias.recording, &payload).unwrap());
    assert_eq!(
        version,
        get_track_by_id(&db, "recording-a")
            .unwrap()
            .unwrap()
            .version
    );
    let mut competing = payload.clone();
    competing["bpm"] = json!(175.);
    assert!(!bpm::save(&db, &alias.recording, &competing).unwrap());
    drop(db);
    let db = TwilightDb::open(&file).unwrap();
    assert_eq!(data(&db)["bpmAnalysis"], payload);
    assert_eq!(bpm::clear(&db).unwrap(), 1);
    let d = data(&db);
    assert!(d.get("bpmAnalysis").is_none());
    assert_eq!(d["bpm"], 114);
    assert_eq!(d["unrelated"], "keep");
    assert_eq!(bpm::clear(&db).unwrap(), 0);
    scan(&db, path, 512);
    assert!(
        !bpm::save(&db, &alias.recording, &payload).unwrap(),
        "bytes changed after decode began"
    );
}
