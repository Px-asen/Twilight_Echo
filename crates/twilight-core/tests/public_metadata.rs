//! Frozen HTTP responses exercise the same service, HTTP streaming/clone, credits
//! and graph commits as the desktop without accessing third-party servers.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use twilight_db::{
    TwilightDb,
    metadata_work::{Command as C, execute},
};
use twilight_plugins::{
    ProxyAwareHttpClient,
    metadata_realm::{MetadataPort, MetadataRealm},
};
const ID: &str = "a223958d-5c56-4b2c-a30a-87e357bc121b";
const ARTIST: &str = "2ac239e7-9124-47b4-9c30-0a1e924c226f";
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn typed_recording_facts_graph_retry_and_revocation() {
    let db = TwilightDb::open_in_memory().unwrap();
    twilight_db::library::upsert_tracks(
        &db,
        &[twilight_db::library::TrackInput {
            id: "track".into(),
            source: "local".into(),
            title: "我的快乐时代".into(),
            artist: "陈奕迅".into(),
            album: "Album".into(),
            file_path: "C:/Music/Song.wav".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    db.write(|c|{c.execute_batch(r#"INSERT INTO catalog_entities VALUES('r','recording','我的快乐时代','陈奕迅','source'),('a','release','Album','陈奕迅','source');
 INSERT INTO catalog_sources VALUES('s','["local","C:/Music/Song.wav"]','local','track','r','a','album','{"title":"我的快乐时代","artist":"陈奕迅","album":"Album","source":"local","duration":40,"identityTags":{"version":1,"scope":"audio_file","musicbrainz":{"artistIds":[],"albumArtistIds":[],"recordingId":"a223958d-5c56-4b2c-a30a-87e357bc121b"}}}','indexed');
 INSERT INTO catalog_memberships VALUES('local','s');DELETE FROM catalog_pending WHERE track_id='track';"#)?;Ok(())}).unwrap();
    let received = Arc::new(AtomicUsize::new(0));
    let mode = Arc::new(AtomicUsize::new(0));
    let approved = Arc::new(AtomicBool::new(true));
    let port: MetadataPort = {
        let db = db.clone();
        let n = received.clone();
        let mode = mode.clone();
        let approved = approved.clone();
        Arc::new(move |op, q| {
            let db = db.clone();
            let n = n.clone();
            let mode = mode.clone();
            let approved = approved.clone();
            Box::pin(async move {
                match op.as_str() {
                    "config" => Ok(
                        json!({"inventory":[],"localFallback":false,"language":"en","preferences":{"newImports":false,"history":false,"sources":[],"setup":"declined"},"env":{"TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED":if approved.load(Ordering::SeqCst){"1"}else{"0"},"TWILIGHT_METADATA_DISCOGS":"0","TWILIGHT_METADATA_VOCADB":"0","TWILIGHT_METADATA_THEAUDIODB":"0"}}),
                    ),
                    "http" => {
                        assert!(
                            q["url"].as_str().unwrap().starts_with(&format!(
                                "https://musicbrainz.org/ws/2/recording/{ID}?"
                            ))
                        );
                        assert_eq!(q["method"], "GET");
                        n.fetch_add(1, Ordering::SeqCst);
                        if mode.load(Ordering::SeqCst) == 1 {
                            return Ok(
                                json!({"status":429,"headers":[["Retry-After","17"]],"body":""}),
                            );
                        }
                        if mode.load(Ordering::SeqCst) == 2 {
                            approved.store(false, Ordering::SeqCst);
                        }
                        let data = json!({"id":ID,"title":"我的快樂時代","length":40000,"artist-credit":[{"name":"陳奕迅","artist":{"name":"陳奕迅","id":ARTIST}}],"disambiguation":if mode.load(Ordering::SeqCst)==2{"revoked text"}else{"Published fixture"}});
                        Ok(
                            json!({"status":200,"headers":[["content-type","application/json"]],"body":STANDARD.encode(data.to_string())}),
                        )
                    }
                    "db" => {
                        let cmd = C::from_port(q[0].as_str().unwrap()).unwrap();
                        twilight_db::metadata_work::execute_for_library(
                            &db,
                            cmd,
                            q[1].clone(),
                            true,
                        )
                        .map_err(|e| e.to_string())
                    }
                    _ => Err(format!("unexpected port: {op}")),
                }
            })
        })
    };
    let realm = MetadataRealm::start(
        ProxyAwareHttpClient::new(Default::default()).unwrap(),
        port.clone(),
    )
    .await
    .unwrap();
    let req = json!({"entityId":"r","language":"en"});
    let identify = json!({"entityId":"r","batchId":"online"});
    realm.act("identify", identify.clone()).await.unwrap();
    let j = wait(&db, "identify").await;
    assert_eq!(j["state"], "completed", "{j}");
    assert_eq!(
        execute(&db, C::Identity, json!(["r"])).unwrap()["link"]["confirmation"]["mode"],
        "automatic"
    );
    let page = twilight_db::music_identity::candidates(&db, "r", Some("confirmed"), 0, 10).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0]["name"], "我的快乐时代");
    let evidence = &page.items[0]["evidence"];
    assert_eq!(evidence["nameComparison"]["originalName"], "我的快樂時代");
    assert_eq!(evidence["nameComparison"]["originalCredit"], "陳奕迅");
    assert_eq!(evidence["conflicts"], json!([]));
    let update = realm.act("update", req.clone()).await.unwrap();
    assert_eq!(update["error"], "", "{update}");
    let j = wait(&db, "enrich").await;
    assert_eq!(j["state"], "completed", "{j}");
    assert_eq!(j["outcome"], "partial");
    let observed=db.read(|c|Ok(c.query_row("SELECT (SELECT count(*) FROM metadata_facts WHERE field='description' AND payload LIKE '%Published fixture%'),(SELECT count(*) FROM music_exploration_refs),(SELECT count(*) FROM music_exploration_relations)",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?)))?)).unwrap();
    assert!(
        observed.0 == 1 && observed.1 >= 2 && observed.2 > 0,
        "{observed:?}"
    );
    // Change approval after the bytes have arrived. Nothing from this response may be published.
    mode.store(2, Ordering::SeqCst);
    let batch = realm.act("update", req).await.unwrap();
    assert_eq!(batch["error"], "", "{batch}");
    let job = wait(&db, "enrich").await;
    assert_eq!(job["state"], "blocked", "{job}");
    assert!(
        !db.read(|c| Ok(c.query_row(
            "SELECT EXISTS(SELECT 1 FROM metadata_facts WHERE payload LIKE '%revoked text%')",
            [],
            |r| r.get::<_, bool>(0)
        )?))
        .unwrap()
    );
    realm.shutdown().await;
    drop(realm);
    // Restart with a fresh response cache; the rate-limited request persists the real Retry-After.
    approved.store(true, Ordering::SeqCst);
    mode.store(1, Ordering::SeqCst);
    let realm = MetadataRealm::start(ProxyAwareHttpClient::new(Default::default()).unwrap(), port)
        .await
        .unwrap();
    realm
        .act("identify", json!({"entityId":"r","batchId":"retry"}))
        .await
        .unwrap();
    let j = wait(&db, "identify").await;
    assert_eq!(j["state"], "retry_wait", "{j}");
    assert!(j["nextAttemptAt"].as_i64().unwrap() - j["updatedAt"].as_i64().unwrap() >= 16000);
    assert!(received.load(Ordering::SeqCst) >= 4);
    realm.shutdown().await;
}
async fn wait(db: &TwilightDb, kind: &str) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let items = execute(db, C::Jobs, json!([{"entityId":"r","limit":16}])).unwrap();
        let job = items["items"].as_array().unwrap().iter().find(|j| {
            j["type"] == kind
                && matches!(
                    j["provider"].as_str(),
                    Some("musicbrainz" | "musicbrainz-details")
                )
        });
        if let Some(j) = job
            && !matches!(j["state"].as_str(), Some("queued" | "running"))
        {
            return j.clone();
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "worker stalled: {items}"
        );
        tokio::time::sleep(Duration::from_millis(35)).await;
    }
}
