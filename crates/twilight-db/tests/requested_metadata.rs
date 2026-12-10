use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    metadata_work::{Command as C, execute},
};
fn library() -> TwilightDb {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_library(&db);
    db
}
fn seed_library(db: &TwilightDb) {
    db.write(|c|{c.execute_batch(r#"INSERT INTO catalog_entities VALUES('r','recording','Song','Artist','source'),('a','release','Album','Artist','source');
 INSERT INTO catalog_sources VALUES('s','["local","C:/Music/Song.wav"]','local','track','r','a','album','{"title":"Song","artist":"Artist","album":"Album","source":"local","duration":40,"identityTags":{"version":1,"scope":"audio_file","musicbrainz":{"artistIds":[],"albumArtistIds":[],"recordingId":"a223958d-5c56-4b2c-a30a-87e357bc121b"}}}','indexed');
 INSERT INTO catalog_memberships VALUES('local','s');"#)?;Ok(())}).unwrap();
}
fn call(db: &TwilightDb, c: C, v: Value) -> Value {
    execute(db, c, v).unwrap()
}
fn enqueue(db: &TwilightDb, b: &str, now: i64) -> Value {
    call(db,C::EnqueueIdentify,json!([{"entityId":"r","batchId":b,"providers":[{"id":"musicbrainz","matcherVersion":"v1"}]},now]))[0].clone()
}
#[test]
fn recover_generations_share_demands_and_never_publish_a_stale_result() {
    let db = library();
    let first = enqueue(&db, "b1", 100);
    let one = call(&db, C::Claim, json!([100]));
    assert_eq!(one["job"]["state"], "running");
    let second = enqueue(&db, "b2", 101);
    assert_eq!(first["id"], second["id"]);
    assert_eq!(first["generation"], second["generation"]);
    call(&db, C::Recover, json!([102]));
    let two = call(&db, C::Claim, json!([102]));
    assert_eq!(two["job"]["generation"], 2);
    assert_eq!(
        call(
            &db,
            C::Finish,
            json!([one,{"state":"blocked","reason":"metadata_disabled"},103])
        ),
        false
    );
    assert_eq!(
        call(
            &db,
            C::Finish,
            json!([two,{"state":"blocked","reason":"metadata_disabled"},103])
        ),
        true
    );
    let j = enqueue(&db, "b3", 104);
    assert_eq!(j["generation"], 3);
    let work = call(&db, C::Claim, json!([104]));
    db.write(|c| {
        c.execute(
            "UPDATE catalog_sources SET payload=json_set(payload,'$.title','Changed')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        call(
            &db,
            C::Finish,
            json!([work,{"state":"identified","proposals":[],"reasons":[],"incomplete":false},105])
        ),
        false
    );
    let jobs = call(&db, C::Jobs, json!([{"entityId":"r","limit":16}]));
    assert_eq!(jobs["items"][0]["state"], "cancelled");
    assert_eq!(jobs["items"][0]["reason"], "input_changed");
}
#[test]
fn verified_typed_id_publishes_atomically_via_the_original_evidence_rules() {
    let db = library();
    enqueue(&db, "manual", 101);
    let work = call(&db, C::Claim, json!([101]));
    let reference = json!({"provider":"musicbrainz","kind":"recording","idType":"mbid","value":"a223958d-5c56-4b2c-a30a-87e357bc121b"});
    let proof = json!({"method":"typed_id","reference":reference,"sourceIds":["s"]});
    let p = json!({"provider":"musicbrainz","name":"Song","summary":"","matcherVersion":"v1","references":[reference],"evidence":{"origin":"explicit_id","matches":["typed_mbid"],"missing":[],"conflicts":[],"provenance":"fixture","verification":proof,"incomplete":false}});
    let res = json!({"state":"identified","proposals":[p],"reasons":[],"incomplete":false});
    db.write(|c|{c.execute_batch("CREATE TRIGGER fail_receipt BEFORE INSERT ON metadata_identity_history BEGIN SELECT RAISE(ABORT,'receipt error');END;")?;Ok(())}).unwrap();
    assert!(execute(&db, C::Finish, json!([work, res, 102])).is_err());
    db.write(|c| {
        c.execute_batch("DROP TRIGGER fail_receipt")?;
        let n: i64 = c.query_row(
            "SELECT count(*) FROM metadata_identity_candidates",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(n, 0);
        Ok(())
    })
    .unwrap();
    assert_eq!(call(&db, C::Finish, json!([work, res, 103])), true);
    let detail = call(&db, C::Identity, json!(["r"]));
    assert_eq!(detail["link"]["state"], "confirmed");
    assert_eq!(detail["link"]["confirmation"]["mode"], "automatic");
}

#[test]
fn private_work_does_not_claim_or_recover_automatic_only_jobs() {
    let db = library();
    let auto = enqueue(&db, "auto:fixture", 100);
    db.write(|c|{c.execute("UPDATE metadata_identification_schedule SET demand_id='auto:fixture' WHERE entity_id='r'",[])?;Ok(())}).unwrap();
    assert!(!twilight_db::metadata_work::pending(&db).unwrap());
    assert_eq!(call(&db, C::Claim, json!([101])), Value::Null);
    assert_eq!(call(&db, C::Due, json!([])), Value::Null);
    db.write(|c|{c.execute("UPDATE metadata_jobs SET state='running',payload=json_set(payload,'$.state','running') WHERE id=?",[auto["id"].as_str().unwrap()])?;Ok(())}).unwrap();
    call(&db, C::Recover, json!([102]));
    let job = call(&db, C::Jobs, json!([{"jobId":auto["id"]}]))["items"][0].clone();
    assert_eq!(job["state"], "running");
    assert_eq!(job["generation"], auto["generation"]);
}

#[test]
fn archive_reads_the_last_commit_without_waiting_for_a_library_writer() {
    use std::{sync::mpsc, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(dir.path().join("music.sqlite")).unwrap();
    seed_library(&db);
    let job = enqueue(&db, "album", 100);
    let read_archive =
        |db: &TwilightDb| execute(db, C::Archive, json!([{"filter":"all"}])).unwrap();
    let initial = read_archive(&db);
    assert_eq!(initial["total"], 1);
    let result = std::thread::scope(|scope| {
        let (held, ready) = mpsc::channel();
        let (release, go) = mpsc::channel();
        let (out, result) = mpsc::channel();
        let id = job["id"].as_str().unwrap();
        let writer = &db;
        scope.spawn(move || writer.write(move |tx| {
            tx.execute("UPDATE metadata_jobs SET state='cancelled',payload=json_set(payload,'$.state','cancelled') WHERE id=?",[id])?;
            held.send(()).unwrap();
            go.recv().unwrap();
            Ok(())
        }).unwrap());
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let reader = &db;
        scope.spawn(move || {let _ = out.send(read_archive(reader));});
        let visible = result.recv_timeout(Duration::from_secs(3));
        release.send(()).unwrap();
        visible
    }).expect("archive read was queued behind an uncommitted write");
    assert_eq!(result, initial);
    assert_eq!(read_archive(&db)["items"][0]["state"], "cancelled");
}

#[test]
fn a_late_result_follows_current_consumers_when_a_platform_import_is_staged() {
    let db = library();
    twilight_db::library::upsert_tracks(
        &db,
        &[twilight_db::library::TrackInput {
            id: "track".into(),
            source: "local".into(),
            title: "Song".into(),
            file_path: "C:/Music/Song.wav".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let cfg = json!({"enabled":true,"newImports":true,"history":false,"providers":[{"id":"musicbrainz","matcherVersion":"v1","kinds":["recording"]}]});
    call(&db, C::Schedule, json!([cfg, 100]));
    let auto: String = db
        .read(|c| {
            Ok(c.query_row(
                "SELECT demand_id FROM metadata_identification_schedule WHERE entity_id='r'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let manual = enqueue(&db, "manual", 101);
    let work = call(&db, C::LibraryClaim, json!([101]));
    assert_eq!(work["job"]["id"], manual["id"]);
    assert!(work["automatic"].is_null());
    db.write(|c| {
        c.execute("INSERT INTO catalog_imports VALUES('pending',1,0)", [])?;
        Ok(())
    })
    .unwrap();
    call(
        &db,
        C::Cancel,
        json!([manual["id"], "manual", 102, manual["generation"]]),
    );
    let empty = json!({"state":"identified","proposals":[],"reasons":[],"incomplete":false});
    assert_eq!(
        call(&db, C::LibraryFinish, json!([work, empty, 103, cfg])),
        false
    );
    let j = &call(&db, C::Jobs, json!([{"jobId":manual["id"]}]))["items"][0];
    assert_eq!(j["state"], "queued");
    assert_eq!(j["attempts"], 0);
    assert_eq!(call(&db, C::LibraryClaim, json!([204])), Value::Null);
    db.write(|c| {
        c.execute("DELETE FROM catalog_imports", [])?;
        Ok(())
    })
    .unwrap();
    let automatic = call(&db, C::LibraryClaim, json!([204]));
    assert_eq!(automatic["automatic"]["origin"], "new");
    enqueue(&db, "second-manual", 205);
    db.write(|c| {
        c.execute("INSERT INTO catalog_imports VALUES('pending',1,0)", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        call(&db, C::LibraryFinish, json!([automatic, empty, 206, cfg])),
        true
    );
    let d = call(
        &db,
        C::Archive,
        json!([{"filter":"all","demands":manual["id"]}]),
    );
    assert!(
        d["demands"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["batchId"] == auto)
    );
}

fn backlog_fixture(recordings: i64) -> (TwilightDb, Value) {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(move |c| {
        c.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<?1)
            INSERT INTO catalog_entities SELECT 'r'||i,'recording','Song '||i,'Group','source' FROM n", [recordings])?;
        c.execute_batch(r#"
            INSERT INTO tracks(id,logical_track_key,recording_key,sort_title_blob,sort_artist_blob,sort_album_blob)
              SELECT id,id,id,x'',x'',x'' FROM catalog_entities;
            INSERT INTO catalog_sources
              SELECT 's'||id,json_array('local',id),'local',id,id,NULL,'',
                json_object('source','local','title',title,'artist',artist,'duration',201),'indexed'
              FROM catalog_entities;
            INSERT INTO catalog_memberships SELECT 'local',id FROM catalog_sources;
        "#)?;
        Ok(())
    }).unwrap();
    let providers: Vec<_> = (0..16).map(|i| json!({
        "id":format!("test.s{i}"), "matcherVersion":"v1", "kinds":["recording"]
    })).collect();
    let cfg = json!({"enabled":true,"newImports":true,"history":false,"providers":providers});
    (db, cfg)
}

#[test]
fn automatic_pages_wait_for_claim_capacity_and_resume_without_losing_work() {
    let (db, cfg) = backlog_fixture(36);
    let schedule = || call(&db, C::Schedule, json!([cfg, 1000, true]));
    let queued = || db.read(|c| Ok(c.query_row(
        "SELECT count(*) FROM metadata_jobs WHERE state='queued'", [], |r| r.get::<_, i64>(0),
    )?)).unwrap();
    let empty = json!({"state":"identified","proposals":[],"reasons":[],"incomplete":false});
    assert_eq!(schedule()["processed"], 32);
    assert_eq!(queued(), 512);
    let pause = schedule();
    assert_eq!(pause["processed"], 0);
    assert_eq!(pause["more"], false, "the worker should claim, not spin the producer");
    assert_eq!(pause["afterClaim"], true);
    assert_eq!(pause["pending"], 4);

    // Recover an interrupted lease against the same durable receipt before draining.
    let first = call(&db, C::LibraryClaim, json!([1000, true]));
    call(&db, C::LibraryRecover, json!([1001]));
    assert_eq!(call(&db, C::LibraryFinish, json!([first, empty, 1001, cfg, true])), false);
    for _ in 0..16 {
        let work = call(&db, C::LibraryClaim, json!([1001, true]));
        assert_eq!(work["automatic"]["origin"], "new");
        assert_eq!(call(&db, C::LibraryFinish, json!([work, empty, 1001, cfg, true])), true);
    }
    assert_eq!(queued(), 496);
    assert_eq!(schedule()["processed"], 1);
    assert_eq!(queued(), 512, "a configuration sweep must not regenerate the whole queue");
    let mut with_history = cfg;
    with_history["history"] = json!(true);
    let paused = call(&db, C::Schedule, json!([with_history, 1001, true]));
    assert_eq!(paused["processed"], 0);
    assert_eq!(paused["history"]["horizon"], 36, "freeze the opt-in horizon even while backpressured");
}

#[test]
#[ignore = "10,000-job offline native-worker acceptance"]
fn a_preexisting_ten_thousand_job_backlog_drains_without_resetting_the_library() {
    let (db, cfg) = backlog_fixture(625);
    let batches = db.read(|c| {
        Ok(c.prepare("SELECT entity_id,demand_id FROM metadata_identification_schedule ORDER BY id")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }).unwrap();
    for (entity, demand) in batches {
        call(&db, C::EnqueueIdentify, json!([{
            "entityId":entity, "batchId":demand, "providers":cfg["providers"]
        }, 1000]));
    }
    let count = |state: &'static str| db.read(move |c| Ok(c.query_row(
        "SELECT count(*) FROM metadata_jobs WHERE state=?", [state], |r| r.get::<_, i64>(0),
    )?)).unwrap();
    assert_eq!(count("queued"), 10_000);
    let start = std::time::Instant::now();
    let deferred = call(&db, C::Schedule, json!([cfg, 1000, true]));
    assert_eq!(deferred["processed"], 0);
    let empty = json!({"state":"identified","proposals":[],"reasons":[],"incomplete":false});
    for i in 1..=10_000 {
        let work = call(&db, C::LibraryClaim, json!([1000, true]));
        assert_eq!(work["automatic"]["origin"], "new");
        assert_eq!(call(&db, C::LibraryFinish, json!([work, empty, 1000, cfg, true])), true);
        if i % 2500 == 0 {
            assert_eq!(count("completed"), i);
            assert_eq!(count("queued"), 10_000 - i);
            eprintln!("{i}/10000 completed in {:?}", start.elapsed());
        }
    }
    assert_eq!(call(&db, C::LibraryClaim, json!([1000, true])), Value::Null);
}
