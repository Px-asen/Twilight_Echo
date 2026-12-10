//! No browser, account or public service: the production worker dispatches to
//! a registered sandbox plugin and responds to live settings while the UI is closed.
use serde_json::json;
use std::{fs, process::Command, time::Duration};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    twilight_db::{
        self, TwilightDb,
        music_identity::{self, review},
    },
};
#[test]
fn first_import_settings_drive_automatic_identification_and_enrichment() {
    if std::env::var_os("TWILIGHT_AUTO_METADATA_CHILD").is_none() {
        let done = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "first_import_settings_drive_automatic_identification_and_enrichment",
                "--nocapture",
            ])
            .env("TWILIGHT_AUTO_METADATA_CHILD", "1")
            .env("TWILIGHT_METADATA_ENABLED", "1")
            .env("TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED", "0")
            .env("TWILIGHT_METADATA_DISCOGS", "0")
            .env(
                "TWILIGHT_METADATA_PLATFORM_USAGE",
                r#"{"fixture":{"display":true,"cache":true,"crossSource":true,"export":false}}"#,
            )
            .status()
            .unwrap();
        assert!(done.success());
        return;
    }
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()
        .unwrap()
        .block_on(run())
}
async fn until<T>(label: &str, mut check: impl FnMut() -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Some(v) = check() {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(50)).await
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out: {label}"))
}
fn album(db: &TwilightDb, id: &str, title: &str) -> String {
    twilight_db::library::upsert_tracks(
        db,
        &[twilight_db::library::TrackInput {
            id: id.into(),
            source: "local".into(),
            title: id.into(),
            artist: "Artist".into(),
            album: title.into(),
            file_path: format!("C:/isolated/{id}.wav"),
            ..Default::default()
        }],
    )
    .unwrap();
    while !twilight_db::local_catalog::backfill_batch(db, 200)
        .unwrap()
        .complete
    {}
    db.read(|c| {
        Ok(c.query_row(
            "SELECT release_id FROM catalog_sources WHERE track_id=?",
            [id],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}
fn count(db: &TwilightDb, sql: &str) -> i64 {
    db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}
async fn run() {
    let tmp = tempfile::tempdir().unwrap();
    let plug = tmp.path().join("plugins/provider");
    fs::create_dir_all(&plug).unwrap();
    let owner = "com.test.automatic";
    fs::write(plug.join("plugin.json"),json!({"id":owner,"name":"Offline fixture","version":"1.0.0","description":"test","author":"test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string()).unwrap();
    fs::write(plug.join("index.js"),r#"let held=0,aborted=0;
    module.exports={async activate(ctx){await ctx.twilight.mediaProviders.register({
       id:'fixture',name:'Fixture',capabilities:['search'],
       async searchAlbums(q,...args){if (String(q).includes('Slow')) {
          held++;const signal=args[args.length-1].signal;await new Promise(r=>signal.addEventListener('abort',()=>{aborted++;r()},{once:true}));
       }return {items:[{id:'edition',name:'Album',artist:'Artist'}],total:1}},
       async searchSongs(){return {held,aborted}},
       async fetchAlbumMetadata(id){return {status:'ok',metadata:{schemaVersion:1,provider:'fixture',kind:'release',id,name:'Album',texts:[{field:'introduction',value:'Automatic album notes',language:'en',url:'https://example.org/title',revision:'1',attribution:'Fixture publisher',license:'local',licenseUrl:''}]}}}
    })}}"#).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("profile"), None);
    cfg.plugins_dir = Some(tmp.path().join("plugins"));
    cfg.bundled_plugins_dir = Some(tmp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg.clone()).await.unwrap();
    rt.set_plugin_enabled(owner, true).await.unwrap();
    let db = rt.app().db();
    let id = album(db, "song", "Album");
    assert_eq!(count(db, "SELECT count(*) FROM metadata_jobs"), 0);
    rt.choose_metadata_setup(false).await.unwrap();
    assert_eq!(
        rt.app()
            .settings()
            .snapshot()
            .music_identification
            .setup
            .as_deref(),
        Some("declined")
    );
    rt.app()
        .update_settings(|s| {
            let p = &mut s.music_identification;
            p.set_scope(false, true);
            p.language = Some("en".into());
            p.sources = vec!["platform.fixture".into()];
        })
        .unwrap();
    let candidate = until("automatic candidate", || {
        music_identity::candidates(db, &id, Some("candidate"), 0, 6)
            .unwrap()
            .items
            .first()
            .cloned()
    })
    .await;
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM metadata_jobs WHERE json_extract(payload,'$.provider')<>'platform.fixture'"
        ),
        0
    );
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM metadata_demands d WHERE NOT EXISTS(SELECT 1 FROM metadata_identification_schedule s WHERE s.demand_id=d.batch_id)"
        ),
        0
    );
    let detail = music_identity::detail(db, &id).unwrap();
    let preview = review::preview(
        db,
        &review::Request {
            entity: id.clone(),
            link_revision: detail.link.map_or(0, |l| l.revision),
            origin: review::Origin::Candidate {
                id: candidate["id"].as_str().unwrap().into(),
                revision: candidate["revision"].as_i64().unwrap(),
            },
        },
    )
    .unwrap();
    assert!(preview.can_confirm());
    review::decide(
        db,
        &preview,
        review::Decision::Confirm,
        &Default::default(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64,
    )
    .unwrap();
    until("automatic detail follow-up", || {
        (count(
            db,
            "SELECT count(*) FROM metadata_facts WHERE payload LIKE '%Automatic album notes%'",
        ) > 0)
            .then_some(())
    })
    .await;
    album(db, "second", "Slow");
    let stats = || {
        rt.plugin_manager()
            .invoke_provider(owner, "fixture", "searchSongs", &[], None)
    };
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if stats().await.unwrap()["held"] == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await
        }
    })
    .await
    .expect("second import did not reach plugin");
    rt.app()
        .update_settings(|s| s.music_identification.set_scope(false, false))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if stats().await.unwrap()["aborted"] == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await
        }
    })
    .await
    .expect("opt-out did not interrupt provider");
    until("only automatic consumers withdrawn", || {
        (count(db, "SELECT count(*) FROM metadata_demands") == 0).then_some(())
    })
    .await;
    assert!(
        count(
            db,
            "SELECT count(*) FROM metadata_facts WHERE payload LIKE '%Automatic album notes%'"
        ) > 0
    );
    assert_eq!(
        music_identity::detail(db, &id).unwrap().link.unwrap().state,
        "confirmed"
    );
    // Leave an actual automatic-only provider RPC in flight at shutdown. A cold
    // runtime must resume that same receipt without opening a page or asking for
    // metadata policy as an incidental wake-up.
    rt.app()
        .update_settings(|s| s.music_identification.set_scope(false, true))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(12), async {
        while stats().await.unwrap()["held"] != 2 {
            tokio::time::sleep(Duration::from_millis(50)).await
        }
    })
    .await
    .expect("automatic retry did not start");
    let (job,generation):(String,i64)=db.read(|c|Ok(c.query_row(
        "SELECT id,json_extract(payload,'$.generation') FROM metadata_jobs WHERE state='running'",[],|r|Ok((r.get(0)?,r.get(1)?)))?)).unwrap();
    rt.shutdown_async().await.unwrap();
    drop(rt);
    let restarted = TwilightRuntime::bootstrap(cfg).await.unwrap();
    until("automatic-only job recovered at startup",||{
        restarted.app().db().read(|c|Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM metadata_jobs WHERE id=?1 AND state='running' AND json_extract(payload,'$.generation')>?2)",rusqlite::params![job,generation],|r|r.get::<_,bool>(0))?)).unwrap().then_some(())
    }).await;
    restarted
        .app()
        .update_settings(|s| s.music_identification.set_scope(false, false))
        .unwrap();
    until("recovered automatic RPC released", || {
        (count(
            restarted.app().db(),
            "SELECT count(*) FROM metadata_demands",
        ) == 0)
            .then_some(())
    })
    .await;
    restarted.shutdown_async().await.unwrap();
}
