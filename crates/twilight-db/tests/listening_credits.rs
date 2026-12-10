use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    personal::{record_listening_event, update_listening_track_metadata},
};

#[test]
fn later_plays_keep_same_recording_credits_but_never_mix_sources_or_editions() {
    let db = TwilightDb::open_in_memory().unwrap();
    record_listening_event(
        &db,
        "shared-stat",
        "Song",
        "Artist",
        "2026-12-10",
        10.,
        1,
        0,
        0,
        10,
        None,
        None,
    )
    .unwrap();
    let persist = |track: &Value| {
        update_listening_track_metadata(
            &db,
            "shared-stat",
            track["source"].as_str().unwrap(),
            track["id"].as_str().unwrap(),
            Some(&track.to_string()),
            1,
            11,
        )
        .unwrap();
        let raw:String = db.read(|c| Ok(c.query_row("SELECT track_snapshot_json FROM listening_track_stats WHERE stat_key='shared-stat'",[],|r|r.get(0))?)).unwrap();
        serde_json::from_str::<Value>(&raw).unwrap()
    };
    let complete = json!({"id":"one","source":"fixture","title":"Song","album":"Record","albumId":37,"artist":"Artist","artists":[{"id":"guest","name":"Artist"}]});
    persist(&complete);
    let thin = json!({"id":"one","source":"fixture","title":"Remastered","album":"Record","artist":"Artist","artists":[{"name":"Artist"}]});
    let stored = persist(&thin);
    assert_eq!(stored["title"], "Remastered");
    assert_eq!(stored["albumId"], 37);
    assert_eq!(stored["artists"][0]["id"], "guest");
    let mut explicit = thin.clone();
    explicit["artists"][0]["id"] = json!("other");
    explicit["albumId"] = json!("different");
    assert_eq!(persist(&explicit), explicit);
    let mut corrected = thin.clone();
    corrected["artistId"] = json!("updated-solo");
    corrected["albumId"] = json!(37);
    assert_eq!(persist(&corrected), corrected);
    for (k, v) in [("source", "another"), ("id", "two")] {
        persist(&complete);
        let mut unrelated = thin.clone();
        unrelated[k] = json!(v);
        assert_eq!(persist(&unrelated), unrelated);
    }
    persist(&complete);
    let mut ambiguous = thin.clone();
    ambiguous["album"] = json!("Another edition");
    ambiguous["artists"] = json!([{"name":"Artist"},{"name":"Artist"}]);
    assert_eq!(persist(&ambiguous), ambiguous);
}
