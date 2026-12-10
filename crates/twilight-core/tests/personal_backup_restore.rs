use serde_json::json;
use twilight_core::{
    personal_backup::{self as b, Options, Service, Startup},
    twilight_db::{self, TwilightDb},
};
#[test]
fn confirmation_only_stages_reopen_publishes_audio_sources_and_disjoint_domains() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = TwilightDb::open(root.join("db.sqlite")).unwrap();
    let svc = Service::new(root, db.clone());
    let src = root.join("incoming.json");
    let v = json!({"format":"twilight-personal-data","version":1,"createdAt":"2026-01-01T00:00:00Z","data":{"radio":{"schemaVersion":1,"stations":[{"id":"radio-1","name":"Test","streamUrl":"https://example.invalid/radio","allowInsecureHttp":false,"createdAt":"2024-01-01T00:00:00Z","updatedAt":"2024-02-01T00:00:00Z"}]},"bookmarks":{"schemaVersion":1,"longTrackResumeSeconds":600,"bookmarks":[{"id":"point","trackKey":"track-1","trackId":"song","positionSeconds":12.5,"label":"Part II","kind":"manual","createdAt":"2024-01-01T00:00:00Z","updatedAt":"2024-02-01T00:00:00Z"}]}}});
    std::fs::write(&src, v.to_string()).unwrap();
    let p = svc.select(&src).unwrap();
    svc.cancel();
    assert!(svc.stage(&p.id, &p.options).is_err());
    assert!(!root.join("radio-stations.json").exists());
    let p = svc.select(&src).unwrap();
    svc.stage(&p.id, &p.options).unwrap();
    assert!(!root.join("radio-stations.json").exists());
    drop(svc);
    drop(db);
    let db = TwilightDb::open(root.join("db.sqlite")).unwrap();
    assert_eq!(b::apply_on_startup(root, &db).unwrap(), Startup::Restored);
    assert_eq!(b::apply_on_startup(root, &db).unwrap(), Startup::NoRequest);
    let stored = b::read_json(&root.join("radio-stations.json"), b::LIMIT).unwrap();
    assert_eq!(
        stored["data"]["stations"][0]["url"],
        "https://example.invalid/radio"
    );
    let svc = Service::new(root, db.clone());
    let dest = root.join("export.json");
    svc.export(&dest, &["bookmarks".into(), "radio".into()])
        .unwrap();
    let doc = b::read_json(&dest, b::LIMIT).unwrap();
    assert_eq!(doc["data"]["bookmarks"], v["data"]["bookmarks"]);
    assert_eq!(
        doc["data"]["radio"]["stations"][0]["streamUrl"],
        "https://example.invalid/radio"
    );
    assert_eq!(doc["version"], 2);
}
#[test]
fn v2_repreview_and_stale_restart_never_replace_local_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = TwilightDb::open(root.join("db.sqlite")).unwrap();
    let svc = Service::new(root, db.clone());
    let file = root.join("import.json");
    let v: serde_json::Value = serde_json::from_str(include_str!(
        "../../twilight-db/tests/fixtures/personal/electron-v2.json"
    ))
    .unwrap();
    std::fs::write(&file, v.to_string()).unwrap();
    let p = svc.select(&file).unwrap();
    let o = Options {
        conflict: "use-backup".into(),
        ..p.options.clone()
    };
    assert!(svc.stage(&p.id, &o).is_err());
    let p = svc.repreview(&p.id, o).unwrap();
    twilight_db::music_tags::create_tag_local(&db, "edited while dialog open", None).unwrap();
    assert!(svc.stage(&p.id, &p.options).is_err());
    assert!(!svc.staged());
    let p = svc.repreview(&p.id, p.options.clone()).unwrap();
    svc.stage(&p.id, &p.options).unwrap();
    twilight_db::music_tags::create_tag_local(&db, "newer", None).unwrap();
    assert_eq!(b::apply_on_startup(root, &db).unwrap(), Startup::Review);
    assert!(svc.review_available());
    assert!(
        twilight_db::library::get_track_by_id(&db, "fixture-song")
            .unwrap()
            .is_none()
    );
    let r = svc.select_review().unwrap();
    svc.stage(&r.id, &r.options).unwrap();
    assert_eq!(b::apply_on_startup(root, &db).unwrap(), Startup::Restored);
    assert!(
        twilight_db::library::get_track_by_id(&db, "fixture-song")
            .unwrap()
            .is_some()
    );
}

#[test]
fn all_domains_and_durable_file_redo_keep_private_settings_and_restore_exact_queue_occurrences() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ds = TwilightDb::open(root.join("library.sqlite")).unwrap();
    let svc = Service::new(root, ds.clone());
    let mut v: serde_json::Value = serde_json::from_str(include_str!(
        "../../twilight-db/tests/fixtures/personal/electron-v2.json"
    ))
    .unwrap();
    let date = "2026-11-25T10:30:00Z";
    let mut t = v["data"]["library"]["tracks"][0].clone();
    t["queueEntryId"] = "e1".into();
    let mut t2 = t.clone();
    t2["queueEntryId"] = "e2".into();
    let data = &mut v["data"];
    data["library"]["tracks"][0]["playCount"] = 11.into();
    data["library"]["tracks"][0]["replayGain"] = json!({"gainDb":-2.3});
    data["playlists"] =
        json!([{"id":"study","name":"Study","trackIds":["fixture-song","fixture-song"]}]);
    data["queue"] = json!({"version":1,"sessions":[{"id":"q","name":"Night","createdAt":date,"updatedAt":date,"playMode":"sequential","entries":[t,t2],"originalEntryIds":["e2","e1"],"currentEntryId":"e2","position":8.25}],"history":[]});
    data["playback"] = json!({"version":1,"mode":"trackAndPosition","savedAt":date,"queue":[t,t2],"queueIndex":1,"playMode":"repeat","track":t2,"position":8.25});
    data["lyrics"] = json!({"schemaVersion":1,"globalOffsetMs":60,"showOriginal":true,"showTranslation":true,"showRomanization":false,"tracks":{}});
    data["bookmarks"] = json!({"schemaVersion":1,"longTrackResumeSeconds":600,"bookmarks":[{"id":"b","trackKey":"fixture-song","positionSeconds":8.25,"label":"Rain","kind":"manual","createdAt":date,"updatedAt":date}]});
    data["radio"] = json!({"schemaVersion":1,"stations":[{"id":"r","name":"Radio","allowInsecureHttp":false,"streamUrl":"https://example.invalid/r","createdAt":date,"updatedAt":date}]});
    data["podcasts"] = json!({"schemaVersion":1,"subscriptions":[{"id":"p","title":"Podcast","feedUrl":"https://example.invalid/feed","createdAt":date,"updatedAt":date,"episodes":[{"guid":"g","title":"First","mediaUrl":"https://example.invalid/first","durationSeconds":120.5,"progressSeconds":12.25}]}]});
    data["statistics"] = json!({"days":{"2026-11-25":88},"tracks":{"s":{"title":"Rain","artist":"Echo","seconds":88,"plays":1}}});
    data["versions"] = json!({"version":1,"tracks":{"versions":[],"families":[]},"albums":{"versions":[],"families":[]}});
    let fixture = root.join("all.json");
    std::fs::write(&fixture, v.to_string()).unwrap();
    let options = svc.select(&fixture).unwrap();
    let path = root.join("authorized");
    std::fs::create_dir(&path).unwrap();
    let to = svc.permit_folder(&options.id, &path).unwrap();
    let o = Options {
        mappings: vec![b::Mapping {
            from: "D:/Fixture".into(),
            to: to.clone(),
        }],
        ..options.options
    };
    let review = svc.repreview(&options.id, o).unwrap();
    svc.stage(&review.id, &review.options).unwrap();
    std::fs::write(
        root.join("settings.json"),
        json!({"libraryFolders":[],"secretKey":"only-in-local-settings"}).to_string(),
    )
    .unwrap();
    let block = root.join("radio-stations.json.tmp");
    std::fs::create_dir(&block).unwrap();
    assert!(b::apply_on_startup(root, &ds).is_err());
    let snap = root.join("personal-recovery").join(&review.id);
    assert!(snap.join("manifest.json").is_file());
    let old = TwilightDb::open(snap.join("library.sqlite")).unwrap();
    assert!(
        twilight_db::library::get_track_by_id(&old, "fixture-song")
            .unwrap()
            .is_none()
    );
    let redo = twilight_db::personal_backup::prepared(&ds, &review.id)
        .unwrap()
        .expect("SQLite and validated pending files committed together");
    assert!(
        !serde_json::to_string(&redo)
            .unwrap()
            .contains("only-in-local-settings")
    );
    std::fs::write(
        root.join("settings.json"),
        json!({"libraryFolders":[],"secretKey":"latest"}).to_string(),
    )
    .unwrap();
    std::fs::remove_dir(&block).unwrap();
    drop(svc);
    drop(ds);
    let ds = TwilightDb::open(root.join("library.sqlite")).unwrap();
    assert_eq!(b::apply_on_startup(root, &ds).unwrap(), Startup::Restored);
    let settings = b::read_json(&root.join("settings.json"), 8192).unwrap();
    assert_eq!(settings["secretKey"], "latest");
    assert_eq!(settings["libraryFolders"][0], to);
    // An ordinary native read/save (e.g. progress edit) must not drop precision or source timestamps.
    let podcast = root.join("podcast-subscriptions.json");
    let mut stored = b::read_json(&podcast, b::LIMIT).unwrap();
    let owner: twilight_network::podcasts::PodcastSubscriptionsDocument =
        serde_json::from_value(stored["data"].clone()).unwrap();
    assert_eq!(owner.subscriptions[0].episodes[0].id, "podcast:p:g");
    stored["data"] = serde_json::to_value(owner).unwrap();
    std::fs::write(podcast, stored.to_string()).unwrap();
    let svc = Service::new(root, ds.clone());
    let dest = root.join("all-out.json");
    svc.export(&dest, &b::DOMAINS.map(str::to_string)).unwrap();
    let out = b::read_json(&dest, b::LIMIT).unwrap();
    let d = &out["data"];
    assert_eq!(d.as_object().unwrap().len(), 11);
    assert_eq!(d["library"]["tracks"][0]["playCount"], 11);
    assert_eq!(
        d["playlists"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "study")
            .unwrap()["trackIds"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        d["queue"]["sessions"][0]["originalEntryIds"],
        json!(["e2", "e1"])
    );
    assert_eq!(d["playback"]["queueIndex"], 1);
    assert_eq!(d["playback"]["position"], 8.25);
    assert_eq!(d["playback"]["track"]["queueEntryId"], "e2");
    assert_eq!(d["playback"]["queue"].as_array().unwrap().len(), 2);
    assert_eq!(
        d["podcasts"]["subscriptions"][0]["episodes"][0]["progressSeconds"],
        12.25
    );
    assert_eq!(
        d["podcasts"]["subscriptions"][0]["episodes"][0]["durationSeconds"],
        120.5
    );
    assert_eq!(d["lyrics"]["globalOffsetMs"], 60);
    assert_eq!(d["statistics"]["days"]["2026-11-25"], 88.);
    assert_eq!(d["bookmarks"], v["data"]["bookmarks"]);
    assert_eq!(d["radio"]["stations"][0]["name"], "Radio");
    assert_eq!(d["versions"]["version"], 1);
}
#[test]
fn oversized_or_wrong_profile_owner_paths_never_overwrite_or_stage() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = TwilightDb::open(root.join("db.sqlite")).unwrap();
    let svc = Service::new(root, db);
    let bad = root.join("oversize.json");
    std::fs::File::create(&bad)
        .unwrap()
        .set_len(b::LIMIT as u64 + 1)
        .unwrap();
    assert!(svc.select(&bad).is_err());
    assert!(!svc.staged());
    std::fs::write(root.join("settings.json"), "{}").unwrap();
    assert!(
        svc.export(&root.join("settings.json"), &["queue".into()])
            .is_err()
    );
    assert_eq!(
        std::fs::read_to_string(root.join("settings.json")).unwrap(),
        "{}"
    );
}
