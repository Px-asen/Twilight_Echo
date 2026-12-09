//! Frozen HTTP port exercises the original vendor matcher and durable native worker.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;
use twilight_db::{
    TwilightDb,
    library::{TrackInput, upsert_tracks},
    metadata_work::{Command as C, execute_for_library},
    rhine_library::Reader,
    rhine_metadata as docs,
};
use twilight_plugins::{
    ProxyAwareHttpClient,
    metadata_realm::{MetadataPort, MetadataRealm},
};
const PLUGIN: &str = "com.twilightecho.experience.rhine-lab";
const RELEASE: &str = "a223958d-5c56-4b2c-a30a-87e357bc121b";

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn original_lookup_commits_credits_and_keeps_retry_after_and_revocation() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "song".into(),
            title: "Song".into(),
            album: "Album".into(),
            artist: "Artist".into(),
            source: "local".into(),
            file_path: "D:/Fixture/song.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    while !twilight_db::local_catalog::backfill_batch(&db, 200)
        .unwrap()
        .complete
    {}
    docs::open(&db,PLUGIN,json!({"revision":0,"value":{"albums":{},"config":{"musicBrainzContact":"https://example.org/fixture","onlineEnabled":true}}})).unwrap();
    let id = Reader::new(db.clone()).page(0, 100, None).unwrap().albums[0]
        .id
        .clone();
    let received = Arc::new(AtomicUsize::new(0));
    let mode = Arc::new(AtomicUsize::new(0));
    let enabled = Arc::new(AtomicBool::new(true));
    let port: MetadataPort = {
        let db = db.clone();
        let n = received.clone();
        let mode = mode.clone();
        let enabled = enabled.clone();
        Arc::new(move |op, q| {
            let db = db.clone();
            let n = n.clone();
            let mode = mode.clone();
            let enabled = enabled.clone();
            Box::pin(async move {
                match op.as_str() {
                    "config" => Ok(
                        json!({"inventory":[],"localFallback":false,"language":"en","preferences":{"newImports":false,"history":false,"sources":[],"setup":"declined"},"env":{"TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED":"0"}}),
                    ),
                    "rhine.plugins" => Ok(
                        json!([{"id":PLUGIN,"enabled":enabled.load(Ordering::SeqCst),"permissions":["library:write","network"],"paths":{"dataDir":"D:/unused-fixture"}}]),
                    ),
                    "rhine.document" => {
                        if let Some(update) = q.get("update").filter(|v| !v.is_null()) {
                            docs::edit(&db, PLUGIN, update.clone(), q["automatic"] == true)
                                .map_err(|e| e.to_string())
                        } else {
                            docs::read(&db, PLUGIN)
                                .map_err(|e| e.to_string())
                                .map(Option::unwrap)
                        }
                    }
                    "rhine.albums" => {
                        let page = Reader::new(db.clone())
                            .page(0, 100, None)
                            .map_err(|e| e.to_string())?;
                        Ok(Value::Array(
                            page.albums
                                .into_iter()
                                .map(|a| {
                                    let mut v = serde_json::to_value(&a).unwrap();
                                    v["collectionId"] = a.collection_id.into();
                                    v["contentRevision"] = page.revision.into();
                                    v
                                })
                                .collect(),
                        ))
                    }
                    "rhine.inspect" => docs::inspect(
                        &db,
                        PLUGIN,
                        if q["operation"] == "migrationStatus" {
                            "status"
                        } else {
                            q["operation"].as_str().unwrap()
                        },
                        q["args"].clone(),
                    )
                    .map_err(|e| e.to_string()),
                    "db" => execute_for_library(
                        &db,
                        C::from_port(q[0].as_str().unwrap()).unwrap(),
                        q[1].clone(),
                        true,
                    )
                    .map_err(|e| e.to_string()),
                    "http" => {
                        let url = q["url"].as_str().unwrap();
                        assert!(
                            url.starts_with("https://musicbrainz.org/ws/2/release"),
                            "{url}"
                        );
                        assert_eq!(q["method"], "GET");
                        n.fetch_add(1, Ordering::SeqCst);
                        if mode.load(Ordering::SeqCst) == 1 {
                            return Ok(
                                json!({"status":429,"headers":[["Retry-After","17"]],"body":""}),
                            );
                        }
                        if mode.load(Ordering::SeqCst) == 2 {
                            enabled.store(false, Ordering::SeqCst);
                        }
                        let data = if url.contains("query=") {
                            json!({"releases":[{"id":RELEASE,"title":"Album","artist-credit":[{"name":"Artist"}],"track-count":1,"score":100}]})
                        } else {
                            json!({"id":RELEASE,"title":"Album","genres":[{"name":"Fixture Jazz","count":8}],"relations":[{"type":"producer","artist":{"id":"2ac239e7-9124-47b4-9c30-0a1e924c226f","name":if mode.load(Ordering::SeqCst)==2{"Revoked credit"}else{"Fixture producer"}}}],"media":[]})
                        };
                        Ok(
                            json!({"status":200,"headers":[["content-type","application/json"]],"body":STANDARD.encode(data.to_string())}),
                        )
                    }
                    _ => Err(format!("Unexpected port {op}")),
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
    realm
        .act("rhine", json!({"operation":"enrich","args":{"force":true}}))
        .await
        .unwrap();
    let job = settled(&db).await;
    assert_eq!(job["state"], "completed", "{job}");
    let published = docs::read(&db, PLUGIN).unwrap().unwrap();
    assert_eq!(
        published["value"]["albums"][&id]["online"]["releaseId"],
        RELEASE
    );
    assert_eq!(
        published["value"]["albums"][&id]["producers"][0]["name"],
        "Fixture producer"
    );
    assert!(
        published["value"]["albums"][&id]["rawGenres"]
            .as_array()
            .unwrap()
            .contains(&json!("Fixture Jazz"))
    );
    realm.shutdown().await;
    drop(realm);
    mode.store(1, Ordering::SeqCst);
    let realm = MetadataRealm::start(
        ProxyAwareHttpClient::new(Default::default()).unwrap(),
        port.clone(),
    )
    .await
    .unwrap();
    realm
        .act("rhine", json!({"operation":"enrich","args":{"force":true}}))
        .await
        .unwrap();
    let job = settled(&db).await;
    assert_eq!(job["state"], "retry_wait", "{job}");
    assert!(job["nextAttemptAt"].as_i64().unwrap() - job["updatedAt"].as_i64().unwrap() >= 16_000);
    assert_eq!(
        docs::read(&db, PLUGIN).unwrap().unwrap()["value"]["albums"][&id]["producers"],
        published["value"]["albums"][&id]["producers"]
    );
    realm
        .act(
            "rhine",
            json!({"operation":"cancel","args":{"operation":"enrich"}}),
        )
        .await
        .unwrap();
    realm.shutdown().await;
    drop(realm);
    mode.store(2, Ordering::SeqCst);
    let realm = MetadataRealm::start(ProxyAwareHttpClient::new(Default::default()).unwrap(), port)
        .await
        .unwrap();
    realm
        .act("rhine", json!({"operation":"enrich","args":{"force":true}}))
        .await
        .unwrap();
    let job = settled(&db).await;
    assert_eq!(job["state"], "blocked", "{job}");
    assert!(
        !docs::read(&db, PLUGIN)
            .unwrap()
            .unwrap()
            .to_string()
            .contains("Revoked credit")
    );
    assert!(received.load(Ordering::SeqCst) >= 4);
    realm.shutdown().await;
}
async fn settled(db: &TwilightDb) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let jobs = execute_for_library(db, C::Jobs, json!([{"limit":50}]), true).unwrap();
        if let Some(job) = jobs["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["type"] == "legacy")
            && !matches!(job["state"].as_str(), Some("queued" | "running"))
        {
            return job.clone();
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "worker stalled: {jobs}"
        );
        tokio::time::sleep(Duration::from_millis(35)).await;
    }
}
