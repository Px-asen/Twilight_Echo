//! Offline end-to-end exercise: real provider VM -> original matcher -> SQLite -> manual
//! identity confirmation -> authorised provider text. Never uses a developer account.
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command, sync::Arc, time::Duration};
use twilight_core::{
    LanguagePreference, TwilightRuntime, TwilightRuntimeConfig,
    twilight_db::{
        self,
        music_identity::{self, review},
    },
};
fn offline_test(name: &str, test: impl Future<Output = ()>) {
    if std::env::var_os("TWILIGHT_METADATA_INTEGRATION_CHILD").is_none() {
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--nocapture"])
                .env("TWILIGHT_METADATA_INTEGRATION_CHILD", "1")
                .env("TWILIGHT_METADATA_ENABLED", "1")
                .env("TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED", "0")
                .env("TWILIGHT_METADATA_DISCOGS", "0")
                .env(
                    "TWILIGHT_METADATA_PLATFORM_USAGE",
                    r#"{"fixture":{"display":true,"cache":true,"crossSource":true,"export":false}}"#
                )
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(3)
        .build()
        .unwrap()
        .block_on(test)
}

#[test]
fn provider_identification_and_metadata_update() {
    offline_test("provider_identification_and_metadata_update", exercise())
}

#[test]
fn archive_retry_uses_current_sources() {
    offline_test("archive_retry_uses_current_sources", async {
        let tmp = tempfile::tempdir().unwrap();
        let (rt, _, entity) = fixture(tmp.path()).await;
        let retry = || rt.change_metadata_task("retry", json!({"entityId":entity}));
        let retry_sources = || {
            rt.app()
                .db()
                .read(|db| {
                    let mut query = db.prepare(
                        "SELECT json_extract(j.payload, '$.provider') FROM metadata_demands d
                         JOIN metadata_jobs j ON j.id=d.job_id
                         WHERE j.entity_id=? AND d.batch_id LIKE 'retry:%' ORDER BY 1",
                    )?;
                    Ok(query
                        .query_map([&entity], |row| row.get::<_, String>(0))?
                        .collect::<Result<Vec<_>, _>>()?)
                })
                .unwrap()
        };
        let select = |ids: &[&str]| {
            rt.app()
                .update_settings(|s| {
                    s.language = LanguagePreference::ZhCn;
                    let prefs = &mut s.music_identification;
                    prefs.set_scope(false, false);
                    prefs.set_scope(true, false);
                    prefs.sources = ids.iter().map(|id| id.to_string()).collect();
                })
                .unwrap();
        };

        // A blocked public source and a songs-only provider cannot identify this album.
        select(&["musicbrainz", "platform.songsonly"]);
        let notice = retry().await.unwrap();
        assert!(retry_sources().is_empty());
        assert!(notice.contains("可用"), "{notice}");
        select(&[]);
        let notice = retry().await.unwrap();
        assert!(notice.contains("选择资料源"), "{notice}");
        assert!(retry_sources().is_empty());

        // Both platforms are registered. Only the checked one may join each batch,
        // even with both automatic scheduling scopes off.
        select(&[
            "platform.fixture",
            "musicbrainz",
            "discogs",
            "platform.songsonly",
        ]);
        retry().await.unwrap();
        assert_eq!(retry_sources(), ["platform.fixture"]);
        select(&["platform.alternate"]);
        retry().await.unwrap();
        assert_eq!(retry_sources(), ["platform.alternate", "platform.fixture"]);
        select(&[]);
        retry().await.unwrap();
        assert_eq!(retry_sources(), ["platform.alternate", "platform.fixture"]);
        rt.shutdown_async().await.unwrap();
    })
}
async fn settled(rt: &TwilightRuntime, entity: &str, kind: &str) -> Value {
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let v = rt.requested_metadata_view(entity, "en").await.unwrap();
        assert_eq!(v["error"], "", "{v}");
        let j = v["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["provider"] == "platform.fixture" && v["type"] == kind);
        if let Some(j) = j
            && !matches!(j["state"].as_str(), Some("queued" | "running"))
        {
            return j.clone();
        }
        assert!(
            tokio::time::Instant::now() < until,
            "worker did not settle: {v}"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}
async fn fixture(root: &Path) -> (Arc<TwilightRuntime>, TwilightRuntimeConfig, String) {
    let plugin = root.join("plugins/fixture");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("plugin.json"),json!({"id":"com.example.metadatafixture","name":"Metadata fixture","version":"1.0.0","description":"Test","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string()).unwrap();
    fs::write(plugin.join("index.js"),r#"let reads=0,aborted=0;module.exports={async activate(ctx){
        await ctx.twilight.mediaProviders.register({id:'alternate',name:'Alternate',capabilities:['search'],async searchAlbums(){return {items:[],total:0}}});
        await ctx.twilight.mediaProviders.register({id:'songsonly',name:'Songs only',capabilities:['search'],async searchSongs(){return {items:[],total:0}}});
        await ctx.twilight.mediaProviders.register({id:'fixture',name:'Fixture',capabilities:['search'],async searchAlbums(){return {items:[{id:'edition',name:'Album',artist:'Artist'}],total:1}},async searchSongs(){return {reads,aborted}},async fetchAlbumMetadata(id,context){reads++;if(reads===3)await new Promise(resolve=>context.signal.addEventListener('abort',()=>{aborted++;resolve()},{once:true}));return {status:'ok',metadata:{schemaVersion:1,provider:'fixture',kind:'release',id,name:'Album',texts:[{field:'introduction',value:'Archive notes from fixture',language:'en',url:'https://example.org/edition',revision:'3',attribution:'Publisher',license:'local',licenseUrl:''}]}}}});}}"#).unwrap();
    let mut config = TwilightRuntimeConfig::isolated(root.join("profile"), None);
    config.plugins_dir = Some(root.join("plugins"));
    config.bundled_plugins_dir = Some(root.join("absent"));
    config.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(config.clone()).await.unwrap();
    rt.set_plugin_enabled("com.example.metadatafixture", true)
        .await
        .unwrap();
    let policy = rt.requested_metadata_policy().await.unwrap();
    let options = policy["options"].as_array().unwrap();
    assert!(
        options
            .iter()
            .any(|p| p["provider"] == "platform.fixture" && p["available"] == true)
    );
    assert!(options.iter().any(|p| p["provider"] == "musicbrainz"
        && p["descriptions"].as_array().unwrap().iter().any(|s| {
            s.as_str()
                .is_some_and(|s| s.contains("尚未批准使用公共资料服务"))
        })));
    let db = rt.app().db();
    twilight_db::library::upsert_tracks(
        db,
        &[twilight_db::library::TrackInput {
            id: "track".into(),
            source: "local".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            file_path: "C:/Music/Song.wav".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    // This fixture inserts records directly rather than running a scanner transaction.
    // Materialize their catalog identities just as the import/backfill worker does.
    while !twilight_db::local_catalog::backfill_batch(db, 200)
        .unwrap()
        .complete
    {}
    let entity:String=db.read(|c|Ok(c.query_row("SELECT release_id FROM catalog_sources WHERE track_id='track' AND availability='indexed'",[],|r|r.get(0))?)).unwrap();
    (rt, config, entity)
}
async fn exercise() {
    let tmp = tempfile::tempdir().unwrap();
    let (rt, config, entity) = fixture(tmp.path()).await;
    let db = rt.app().db();
    let first = rt.identify_requested_entity(&entity).await.unwrap();
    // Explicit identity searches are independent of the archive's retry policy.
    assert!(
        first["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|job| job["provider"] == "platform.alternate")
    );
    assert!(
        first["jobs"].as_array().is_some_and(|j| j.len() >= 3),
        "{first}"
    );
    let job = settled(&rt, &entity, "identify").await;
    assert_eq!(job["state"], "needs_review", "{job}");
    let c = &music_identity::candidates(db, &entity, Some("candidate"), 0, 6)
        .unwrap()
        .items[0];
    let req = review::Request {
        entity: entity.clone(),
        link_revision: music_identity::detail(db, &entity)
            .unwrap()
            .link
            .map_or(0, |l| l.revision),
        origin: review::Origin::Candidate {
            id: c["id"].as_str().unwrap().to_owned(),
            revision: c["revision"].as_i64().unwrap(),
        },
    };
    let p = review::preview(db, &req).unwrap();
    assert!(p.can_confirm(), "{p:?}");
    review::decide(
        db,
        &p,
        review::Decision::Confirm,
        &Default::default(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64,
    )
    .unwrap();
    let v = rt.update_requested_metadata(&entity, "en").await.unwrap();
    assert!(v["notice"].as_str().unwrap().contains("1 项"), "{v}");
    let enriched = settled(&rt, &entity, "enrich").await;
    assert_eq!(enriched["outcome"], "matched", "{enriched}");
    let facts=db.read(|c|Ok(c.query_row("SELECT count(*) FROM metadata_facts WHERE payload LIKE '%Archive notes from fixture%'",[],|r|r.get::<_,i64>(0))?)).unwrap();
    assert_eq!(facts, 1);
    let next = rt.update_requested_metadata(&entity, "en").await.unwrap();
    assert_eq!(next["error"], "", "{next}");
    let repeated = settled(&rt, &entity, "enrich").await;
    assert_eq!(repeated["id"], enriched["id"]);
    assert!(repeated["generation"].as_u64() > enriched["generation"].as_u64());
    // The task panel issues a fresh demand against the chosen live source, not a
    // fabricated entity derived from the archive target. One consumer can leave without
    // stopping another; cancelling the last valid demand reaches the provider's signal.
    use twilight_db::metadata_work::{Command as C, execute};
    let archive = || {
        execute(
            db,
            C::Archive,
            json!([{"filter":"all","sources":enriched["id"],"demands":enriched["id"]}]),
        )
        .unwrap()
    };
    let before = archive();
    let source = &before["sources"]["items"][0];
    let job = before["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == enriched["id"])
        .unwrap();
    let req = json!({"items":[{"jobId":job["id"],"entityId":entity,"linkRevision":source["linkRevision"],"inputVersion":source["inputVersion"],"generation":job["generation"]}]});
    assert!(
        rt.change_metadata_task("requery", req.clone())
            .await
            .unwrap()
            .contains("1 项")
    );
    let inspect = || {
        rt.plugin_manager().invoke_provider(
            "com.example.metadatafixture",
            "fixture",
            "searchSongs",
            &[],
            None,
        )
    };
    tokio::time::timeout(Duration::from_secs(3), async {
        while inspect().await.unwrap()["reads"] != 3 {
            tokio::time::sleep(Duration::from_millis(15)).await
        }
    })
    .await
    .unwrap();
    let view = archive();
    let demands = view["demands"]["items"].as_array().unwrap();
    assert!(demands.len() >= 3);
    let generation = view["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == job["id"])
        .unwrap()["generation"]
        .clone();
    assert!(rt.change_metadata_task("requery", req).await.is_err());
    let mut batches = demands
        .iter()
        .map(|d| d["batchId"].as_str().unwrap())
        .collect::<Vec<_>>();
    batches.sort_by_key(|b| b.starts_with("requery:"));
    let last = batches.len() - 1;
    for (idx, batch) in batches.iter().enumerate() {
        rt.change_metadata_task(
            "cancel",
            json!({"jobId":job["id"],"generation":generation,"batchId":batch}),
        )
        .await
        .unwrap();
        if idx < last {
            assert_eq!(inspect().await.unwrap()["aborted"], 0);
            assert_eq!(
                execute(db, C::Jobs, json!([{"jobId":job["id"]}])).unwrap()["items"][0]["state"],
                "running"
            );
        }
    }
    tokio::time::timeout(Duration::from_secs(3), async {
        while inspect().await.unwrap()["aborted"] != 1 {
            tokio::time::sleep(Duration::from_millis(20)).await
        }
    })
    .await
    .unwrap();
    assert_eq!(
        execute(db, C::Jobs, json!([{"jobId":job["id"]}])).unwrap()["items"][0]["state"],
        "cancelled"
    );
    assert_eq!(archive()["demands"]["total"], 0);
    // A second process cannot claim a live worker lease. Once this runtime stops, simulate
    // a lost in-flight claim and verify startup recovers it with no window/view attached.
    let lease = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(config.paths.data_dir.join("metadata-worker.lock"))
        .unwrap();
    assert!(lease.try_lock().is_err());
    rt.shutdown_async().await.unwrap();
    lease.try_lock().unwrap();
    drop(lease);
    let mb = first["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["provider"] == "musicbrainz")
        .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let seed=execute(db,C::EnqueueIdentify,json!([{"entityId":entity,"batchId":"interrupted","providers":[{"id":"musicbrainz","matcherVersion":mb["identification"]["matcherVersion"]}]},now])).unwrap()[0].clone();
    let active = execute(db, C::Claim, json!([now])).unwrap();
    assert_eq!(active["job"]["id"], seed["id"]);
    let old = execute(db, C::Jobs, json!([{"jobId":enriched["id"]}])).unwrap()["items"][0].clone();
    let receipt = archive()["sources"]["items"][0].clone();
    let restored=execute(db,C::Requery,json!([{"items":[{"jobId":old["id"],"generation":old["generation"],"entityId":entity,"linkRevision":receipt["linkRevision"],"inputVersion":receipt["inputVersion"]}],"demandId":"restart:fixture"},{"platform.fixture":old["providerContext"]},now])).unwrap();
    drop(rt);
    let resumed = TwilightRuntime::bootstrap(config).await.unwrap();
    assert!(
        resumed
            .list_providers()
            .await
            .iter()
            .any(|p| p.id == "fixture")
    );
    let current = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let v = execute(resumed.app().db(), C::Jobs, json!([{"jobId":seed["id"]}]))
                    .unwrap()["items"][0]
                    .clone();
            if v["state"] == "blocked" {
                break v;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        current["generation"].as_i64(),
        Some(seed["generation"].as_i64().unwrap() + 1)
    );
    let recovered = settled(&resumed, &entity, "enrich").await;
    assert_eq!(recovered["generation"], restored["jobs"][0]["generation"]);
    assert_eq!(recovered["outcome"], "matched");
    resumed
        .set_plugin_enabled("com.example.metadatafixture", false)
        .await
        .unwrap();
    assert!(
        !resumed
            .list_providers()
            .await
            .iter()
            .any(|p| p.id == "fixture")
    );
    resumed.shutdown_async().await.unwrap();
}
