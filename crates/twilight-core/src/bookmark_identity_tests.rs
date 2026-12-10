use super::*;
#[test]
fn original_ts_keys_match_real_bookmark_rows() {
    let cases: Vec<Value> = serde_json::from_str(
        include_str!("../../../scripts/fixtures/gpui-bookmark-identity-cases.json")
            .trim_start_matches('\u{feff}'),
    )
    .unwrap();
    let golden: Value = serde_json::from_str(include_str!(
        "../../../scripts/fixtures/gpui-bookmark-identity-certified.json"
    ))
    .unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let service = BookmarksService::new(db.clone());
    let mut mismatches = Vec::new();
    let mut readback = Vec::new();
    for (i, t) in cases.into_iter().enumerate() {
        let label = t["case"].as_str().unwrap();
        let entry = QueueEntryView {
            entry_id: format!("occ-{i}"),
            position: i,
            original_position: i,
            track_id: t["id"].as_str().unwrap().into(),
            track: None,
            snapshot_json: Some(t.to_string()),
        };
        service
            .add_bookmark(
                &entry,
                10. + i as f64,
                3600.,
                false,
                Some(label),
                BookmarkKind::Manual,
                500 + i as i64,
            )
            .unwrap();
        let actual: String = db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT track_id FROM bookmarks WHERE title=?1",
                    [label],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        let expect = &golden["keys"][i]["key"];
        readback.push(serde_json::json!({"case":label,"gpui":actual,"electron":expect}));
        if expect != &actual {
            mismatches.push(label.to_string())
        }
    }
    if let Some(path) = std::env::var_os("TWILIGHT_GPUI_BOOKMARK_KEY_RECEIPT") {
        std::fs::write(path, serde_json::to_vec_pretty(&readback).unwrap()).unwrap();
    }
    if let Some(path) = std::env::var_os("TWILIGHT_GPUI_BOOKMARK_EXPORT_RECEIPT") {
        std::fs::write(path, serde_json::to_vec_pretty(&backup(&db)).unwrap()).unwrap();
    }
    assert!(mismatches.is_empty(), "identity differs: {mismatches:?}");
}

fn cases() -> Vec<Value> {
    serde_json::from_str(
        include_str!("../../../scripts/fixtures/gpui-bookmark-identity-cases.json")
            .trim_start_matches('\u{feff}'),
    )
    .unwrap()
}
fn golden() -> Value {
    serde_json::from_str(include_str!(
        "../../../scripts/fixtures/gpui-bookmark-identity-certified.json"
    ))
    .unwrap()
}
fn entry(v: &Value) -> QueueEntryView {
    QueueEntryView {
        entry_id: v["case"].as_str().unwrap().into(),
        position: 0,
        original_position: 0,
        track_id: v["id"].as_str().unwrap().to_owned(),
        track: None,
        snapshot_json: Some(v.to_string()),
    }
}
fn backup(db: &TwilightDb) -> Value {
    twilight_db::personal_backup::export(
        db,
        &["bookmarks".into()],
        &Default::default(),
        "2026-11-25T00:00:00.000Z",
    )
    .unwrap()
}
fn restore(db: &TwilightDb, doc: &Value) {
    use twilight_db::personal_backup as b;
    let backup = serde_json::json!({"format":"twilight-personal-data","version":2,"createdAt":"2026-11-25T00:00:00.000Z","data":{"bookmarks":doc}});
    let options = b::Options::initial(&backup);
    let preview = b::preview(db, &backup, &Default::default(), &options).unwrap();
    b::apply(
        db,
        &Uuid::new_v4().to_string(),
        &backup,
        &Default::default(),
        &options,
        preview.receipt.as_deref(),
        &[],
    )
    .unwrap();
}
#[test]
fn electron_backup_survives_restart_scoped_seek_rename_remove_and_export() {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("real.sqlite");
    {
        let db = TwilightDb::open(&path).unwrap();
        restore(&db, &golden()["document"]);
    }
    let db = TwilightDb::open(&path).unwrap();
    let svc = BookmarksService::new(db.clone());
    let cs = cases();
    let cases = cs.iter().map(entry).collect::<Vec<_>>();
    for (i, e) in cases.iter().enumerate() {
        let state = svc.list_for_entry(Some(e), 3600., false, 0.).unwrap();
        assert_eq!(state.items.len(), 1, "{}", cs[i]["case"]);
        let b = &state.items[0];
        assert_eq!(b.label, cs[i]["case"]);
        assert_eq!(b.position_seconds, 10. + i as f64);
        let other = &cases[(i + 1) % cases.len()];
        assert!(svc.bookmark_position(&b.id, other).is_err());
        assert!(
            svc.remove_bookmark(&b.id, Some(other), 3600., false, 0.)
                .is_err()
        );
        assert!(
            svc.rename_bookmark(&b.id, "wrong", Some(other), 3600., false, 0., 9)
                .is_err()
        );
    }
    let doc = backup(&db);
    let out = &doc["data"]["bookmarks"]["bookmarks"];
    for expected in golden()["document"]["bookmarks"].as_array().unwrap() {
        assert_eq!(
            out.as_array()
                .unwrap()
                .iter()
                .find(|v| v["id"] == expected["id"])
                .unwrap(),
            expected
        )
    }
}
#[test]
fn original_linked_windows_file_cue_and_disc_keys_match_saved_queue_snapshots() {
    use twilight_db::library::{TrackInput, get_track_by_id, upsert_tracks};
    let db = TwilightDb::open_in_memory().unwrap();
    for t in cases().iter().filter(|t| {
        t["case"].as_str().is_some_and(|n| {
            n == "whole"
                || n.starts_with("cue-")
                || n.starts_with("sacd-")
                || n.starts_with("provider-")
                || n.starts_with("saf-")
        })
    }) {
        let mut e = entry(t);
        let expect = identity::source_key(&e.track_id, t);
        let path = t["filePath"].as_str().unwrap();
        let raw = t["subTrack"]
            .as_str()
            .map(|v| serde_json::json!({"subTrack":v,"keep":true}).to_string());
        upsert_tracks(
            &db,
            &[TrackInput {
                id: e.track_id.clone(),
                source: t["source"].as_str().unwrap_or("local").to_owned(),
                file_path: path.into(),
                cue_start_sec: t["cueRange"]["startSeconds"].as_f64(),
                sacd_iso_track: t["subTrack"].as_str().map(|_| 2),
                source_payload_json: raw,
                ..Default::default()
            }],
        )
        .unwrap();
        e.track = get_track_by_id(&db, &e.track_id).unwrap();
        e.snapshot_json = None;
        assert_eq!(identity::resolve(&db, &e).unwrap(), expect, "{}", t["case"]);
        if let Some((other, _)) = cases()
            .iter()
            .enumerate()
            .find(|(_, v)| v["case"] == "provider-b")
            && t["case"] == "provider-a"
        {
            let collision = cases()[other].clone();
            e.snapshot_json = Some(collision.to_string());
            assert_eq!(identity::resolve(&db, &e).unwrap(), "ncm:42");
        }
    }
}
#[test]
fn retained_electron_document_recovers_old_bare_ids_once_without_resurrecting_deletes() {
    let db = TwilightDb::open_in_memory().unwrap();
    let doc = golden()["document"].clone();
    let item = doc["bookmarks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["label"] == "provider-a")
        .unwrap();
    let id = item["id"].as_str().unwrap();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO bookmarks VALUES(?1,'42',?2,0,'',1,1)",
            params![id, item["title"].as_str()],
        )?;
        Ok(())
    })
    .unwrap();
    twilight_db::personal::upsert_app_kv_domain(
        &db,
        "playback_bookmarks",
        1,
        &serde_json::json!({"version":1,"revision":7,"data":doc}).to_string(),
    )
    .unwrap();
    let e = entry(&cases()[6]);
    let other = entry(&cases()[7]);
    let svc = BookmarksService::new(db.clone());
    assert_eq!(
        svc.list_for_entry(Some(&e), 3600., false, 0.)
            .unwrap()
            .items[0]
            .label,
        "provider-a"
    );
    assert!(
        svc.remove_bookmark(id, Some(&other), 3600., false, 0.)
            .is_err()
    );
    svc.remove_bookmark(id, Some(&e), 3600., false, 0.).unwrap();
    // Retouching/re-exporting the same historical document may increase its KV
    // revision. Completed native deletions still win for previously seen UUIDs.
    twilight_db::personal::upsert_app_kv_domain(
        &db,
        "playback_bookmarks",
        2,
        &serde_json::json!({"version":1,"revision":8,"data":doc}).to_string(),
    )
    .unwrap();
    assert!(
        BookmarksService::new(db)
            .list_for_entry(Some(&e), 3600., false, 0.)
            .unwrap()
            .items
            .is_empty()
    );
}
#[test]
fn lossy_historical_url_and_cue_keys_never_attach_to_either_source_and_stay_exportable() {
    let db = TwilightDb::open_in_memory().unwrap();
    let svc = BookmarksService::new(db.clone());
    let cs = cases();
    let old = [
        (
            "lost-cue",
            format!("local:{}", cs[1]["filePath"].as_str().unwrap()),
        ),
        (
            "lost-url",
            format!("local:{}", cs[6]["filePath"].as_str().unwrap()),
        ),
    ];
    for (id, key) in &old {
        db.write(|tx|{tx.execute("INSERT INTO bookmarks(id,track_id,title,position_sec,note,created_at,updated_at) VALUES(?1,?2,'旧书签',99,'manual',1,1)",(id,key))?;Ok(())}).unwrap();
    }
    for i in [1, 2, 6, 7, 0] {
        let e = entry(&cs[i]);
        assert!(
            svc.list_for_entry(Some(&e), 3600., false, 0.)
                .unwrap()
                .items
                .is_empty()
        );
        assert!(
            svc.remove_bookmark(old[0].0, Some(&e), 3600., false, 0.)
                .is_err()
        );
    }
    let doc = backup(&db);
    if let Some(path) = std::env::var_os("TWILIGHT_GPUI_BOOKMARK_RECOVERY_RECEIPT") {
        std::fs::write(path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    }
    let archived = doc["data"]["bookmarks"]["bookmarks"].as_array().unwrap();
    assert_eq!(archived.len(), 2);
    for (id, key) in &old {
        let b = archived.iter().find(|b| b["id"] == *id).unwrap();
        assert!(
            b["trackKey"]
                .as_str()
                .unwrap()
                .starts_with("gpui-unresolved/")
                && !b["trackKey"].as_str().unwrap().contains(':')
        );
        assert_eq!(b["unresolvedSourceKey"], *key);
    }
    let restored = TwilightDb::open_in_memory().unwrap();
    restore(&restored, &doc["data"]["bookmarks"]);
    let svc = BookmarksService::new(restored.clone());
    assert!(
        svc.list_for_entry(Some(&entry(&cs[0])), 3600., false, 0.)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        backup(&restored)["data"]["bookmarks"],
        doc["data"]["bookmarks"]
    );
    let mut confirmed = doc["data"]["bookmarks"].clone();
    let item = confirmed["bookmarks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|b| b["id"] == "lost-cue")
        .unwrap();
    item["trackKey"] = identity::source_key(cs[1]["id"].as_str().unwrap(), &cs[1]).into();
    item["trackId"] = cs[1]["id"].clone();
    item.as_object_mut().unwrap().remove("unresolvedSourceKey");
    let open = TwilightDb::open_in_memory().unwrap();
    restore(&open, &confirmed);
    let repaired = BookmarksService::new(open);
    assert_eq!(
        repaired
            .list_for_entry(Some(&entry(&cs[1])), 3600., false, 0.)
            .unwrap()
            .items[0]
            .position_seconds,
        99.
    );
    assert!(
        repaired
            .list_for_entry(Some(&entry(&cs[2])), 3600., false, 0.)
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn old_id_only_row_is_recoverable_and_proven_local_id_alias_can_be_rekeyed() {
    use twilight_db::library::{TrackInput, get_track_by_id, upsert_tracks};
    let db = TwilightDb::open_in_memory().unwrap();
    twilight_db::personal::upsert_app_kv_domain(
        &db,
        "playback_bookmarks",
        1,
        &serde_json::json!([{"id":"unknown","trackId":"qq:42","title":"old","positionSec":23}])
            .to_string(),
    )
    .unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "pathless-local".into(),
            source: "local".into(),
            title: "Pathless".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    db.write(|tx|{tx.execute("INSERT INTO bookmarks VALUES('safe','local-id:pathless-local','retained',70,'manual',1,1)",[])?;Ok(())}).unwrap();
    let svc = BookmarksService::new(db.clone());
    let mut e = entry(&cases()[8]);
    e.track_id = "pathless-local".into();
    e.track = get_track_by_id(&db, &e.track_id).unwrap();
    e.snapshot_json = None;
    let page = svc.list_for_entry(Some(&e), 3600., false, 0.).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].track_key, "local:pathless-local");
    assert_eq!(page.items[0].id, "safe");
    let other = entry(&cases()[6]);
    assert!(
        svc.remove_bookmark("unknown", Some(&other), 3600., false, 0.)
            .is_err()
    );
    let backup = backup(&db);
    assert!(
        backup["data"]["bookmarks"]["bookmarks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["id"] == "unknown" && b["unresolvedSourceKey"] == "qq:42")
    );
}

#[test]
fn capacity_does_not_evict_held_history() {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{tx.execute_batch("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000) INSERT INTO bookmarks SELECT 'hold-'||i,'local:retired','kept',9,json_object('kind','manual','trackId','42','unresolvedSourceKey','local:retired'),1,1 FROM n")?;Ok(())}).unwrap();
    let service = BookmarksService::new(db.clone());
    assert!(
        service
            .add_bookmark(
                &entry(&cases()[6]),
                20.,
                3600.,
                false,
                None,
                BookmarkKind::Manual,
                9
            )
            .is_err()
    );
    assert_eq!(
        db.read(|c| Ok(c.query_row(
            "SELECT count(*) FROM bookmarks WHERE title='kept'",
            [],
            |r| r.get::<_, i64>(0)
        )?))
        .unwrap(),
        5000
    );
    // An original backup can carry a certified trackKey without optional trackId.
    db.write(|tx|{tx.execute("UPDATE bookmarks SET note=json_object('kind','manual','bookmarkKeyVersion',2),track_id='qq:1' WHERE id='hold-1'",[])?;Ok(())}).unwrap();
    service
        .add_bookmark(
            &entry(&cases()[6]),
            20.,
            3600.,
            false,
            None,
            BookmarkKind::Manual,
            9,
        )
        .unwrap();
    assert_eq!(
        db.read(|c| Ok(c.query_row(
            "SELECT count(*) FROM bookmarks WHERE id='hold-1'",
            [],
            |r| r.get::<_, i64>(0)
        )?))
        .unwrap(),
        0
    );
}

#[test]
fn typed_cue_snapshot_and_unknown_sacd_area_never_degrade_to_whole_file() {
    let db = TwilightDb::open_in_memory().unwrap();
    let svc = BookmarksService::new(db);
    let mut dto = entry(
        &serde_json::json!({"case":"typed","id":"p","source":"local","portablePath":"D:/Disc.iso","cueStartSec":12.25,"cueEndSec":90}),
    );
    let st = svc
        .add_bookmark(&dto, 8., 60., false, None, BookmarkKind::Manual, 1)
        .unwrap();
    assert_eq!(st.items[0].track_key, "local:D:/Disc.iso#cue:12.25");
    dto.snapshot_json=Some(serde_json::json!({"id":"p","source":"local","portablePath":"D:/Disc.iso","sacdIsoTrack":2}).to_string());
    let state = svc.list_for_entry(Some(&dto), 3600., false, 0.).unwrap();
    assert!(!state.available && state.items.is_empty());
    assert!(state.error.unwrap().contains("SACD"));
    assert!(
        svc.add_bookmark(&dto, 8., 60., false, None, BookmarkKind::Manual, 1)
            .is_err()
    );
    svc.save_resume_entry(&dto, 60., 3600., false, 1).unwrap();
}

#[test]
fn listening_key_is_frozen_before_same_id_disc_rescan() {
    use twilight_db::library::{TrackInput, get_track_by_id, upsert_tracks};
    let db = TwilightDb::open_in_memory().unwrap();
    let svc = BookmarksService::new(db.clone());
    let mut tr = TrackInput {
        id: "same".into(),
        source: "local".into(),
        file_path: "D:/disc.iso".into(),
        sacd_iso_track: Some(2),
        source_payload_json: Some(
            serde_json::json!({"subTrack":"disc?area=stereo&track=2"}).to_string(),
        ),
        ..Default::default()
    };
    upsert_tracks(&db, &[tr.clone()]).unwrap();
    let mut e = entry(&cases()[0]);
    e.track_id = tr.id.clone();
    e.track = get_track_by_id(&db, &tr.id).unwrap();
    e.snapshot_json = None;
    let outgoing = svc.listening_key(&e);
    tr.source_payload_json =
        Some(serde_json::json!({"subTrack":"disc?area=mch&track=2"}).to_string());
    upsert_tracks(&db, &[tr.clone()]).unwrap();
    svc.save_resume_key(&outgoing, &e.track_id, 80., 3600., false, 42)
        .unwrap();
    let raw: String = db
        .read(|c| Ok(c.query_row("SELECT track_id FROM bookmarks", [], |r| r.get(0))?))
        .unwrap();
    assert!(raw.ends_with("#disc?area=stereo&track=2"));
    e.track = get_track_by_id(&db, &tr.id).unwrap();
    assert!(
        svc.list_for_entry(Some(&e), 3600., false, 0.)
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn historical_whole_file_key_is_not_guessed_when_yesterdays_cue_is_gone() {
    let db = TwilightDb::open_in_memory().unwrap();
    let cs = cases();
    let whole = entry(&cs[0]);
    let confirmed = golden()["document"]["bookmarks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["label"] == "cue-next")
        .unwrap()
        .clone();
    let base = identity::source_key(&whole.track_id, &cs[0]);
    let id = confirmed["id"].as_str().unwrap();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO bookmarks VALUES(?1,?2,'my note',22,'manual',1,2)",
            (id, &base),
        )?;
        Ok(())
    })
    .unwrap();
    let svc = BookmarksService::new(db.clone());
    assert!(
        svc.list_for_entry(Some(&whole), 3600., false, 0.)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        backup(&db)["data"]["bookmarks"]["bookmarks"][0]["unresolvedSourceKey"],
        base
    );
    twilight_db::personal::upsert_app_kv_domain(
        &db,
        "playback_bookmarks",
        1,
        &serde_json::json!({"bookmarks":[confirmed]}).to_string(),
    )
    .unwrap();
    let recovered = BookmarksService::new(db)
        .list_for_entry(Some(&entry(&cs[2])), 3600., false, 0.)
        .unwrap()
        .items;
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].label, "my note");
    assert_eq!(recovered[0].position_seconds, 22.);
}
