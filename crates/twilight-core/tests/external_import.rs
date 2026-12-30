use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    external_import::ExternalImports,
    twilight_db::library::{TrackInput, upsert_tracks},
};
fn wav() -> Vec<u8> {
    let n = 48_000u32;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(48000u32.to_le_bytes());
    b.extend(96000u32.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    b.resize(44 + n as usize * 2, 0);
    b
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn picked_file_to_staged_matching_sql_and_replay() -> Result<(), String> {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("海.wav");
    std::fs::write(&path, wav()).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("profile"), None);
    cfg.bundled_plugins_dir = Some(tmp.path().join("absent"));
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "record-7".into(),
            file_key: "file-7".into(),
            title: "潮".into(),
            artist: "海".into(),
            album: "夜".into(),
            source: "local".into(),
            duration: 1.,
            file_path: path.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    let owner = ExternalImports::new(&rt);
    let file = tmp.path().join("海岸.m3u8");
    std::fs::write(
        &file,
        "#EXTM3U\n#EXTINF:1,海 - 潮\n海.wav\n海.wav\n#EXTINF:1,失物 - 远岸\nnot-in-library.wav",
    )
    .unwrap();
    let stage = owner.selected_file(file).await?;
    let id = stage["preview"]["id"].as_str().unwrap().to_string();
    assert_eq!(stage["preview"]["count"], 3);
    assert!(
        twilight_core::twilight_db::personal::list_playlists(rt.app().db())
            .unwrap()
            .iter()
            .all(|p| p.id != id)
    );
    let stage = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let v = owner.act("status", json!({"id":id})).await?;
            if v["rows"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["state"] != "pending")
            {
                return Ok::<Value, String>(v);
            }
            tokio::time::sleep(Duration::from_millis(30)).await
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    assert_eq!(stage["rows"][0]["state"], "local");
    assert_eq!(stage["rows"][1]["state"], "local");
    assert_eq!(stage["rows"][2]["state"], "missing");
    assert_ne!(stage["rows"][0]["id"], stage["rows"][1]["id"]);
    assert!(
        !stage.to_string().contains("not-in-library.wav"),
        "private unresolved path in preview"
    );
    assert!(
        owner
            .act("save", json!({"id":id,"revision":-1}))
            .await
            .is_err()
    );
    let saved = owner
        .act(
            "save",
            json!({"id":id,"revision":stage["preview"]["revision"]}),
        )
        .await?;
    assert_eq!(saved["id"], id);
    let detail = owner.act("detail", json!({"id":id})).await?;
    assert_eq!(detail["total"], 3);
    assert_eq!(detail["counts"]["local"], 2);
    let selected = detail["rows"][1]["entryId"].as_str().unwrap().to_owned();
    let (view, i) =
        twilight_core::twilight_db::external_import::playable(rt.app().db(), &id, Some(&selected))
            .unwrap();
    assert_eq!(view.entry_ids.len(), 2);
    assert_eq!(i, 1);
    owner
        .play(id.clone(), Some(selected), Arc::default())
        .await?;
    let q = rt.app().playback().snapshot().window.unwrap();
    assert_eq!(q.queue.total, 2);
    assert_eq!(q.current.unwrap().track_id, "record-7");
    let next = owner.act("enter", json!({"target":id})).await?;
    assert_eq!(next["target"]["source"]["kind"], "file");
    let choices = owner.candidates("潮", Arc::default()).await?;
    let matched = choices
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["title"] == "潮")
        .expect("real library search candidate");
    assert!(!matched.to_string().contains("filePath"));
    let e = &detail["rows"][2];
    let mut bind = json!({"id":id,"generation":detail["data"]["generation"],"entryId":e["entryId"],"entryRevision":e["revision"],"choice":"expired"});
    assert!(owner.act("bind", bind.clone()).await.is_err());
    bind["choice"] = matched["choice"].clone();
    owner.act("bind", bind).await?;
    let bound = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let d = owner.act("rows", json!({"id":id})).await.unwrap();
            if d["counts"]["local"] == 3 {
                break d;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    assert_eq!(bound["rows"][2]["manual"], true);
    drop(owner);
    // A closed desktop can leave pending members in SQLite. Start the new service with
    // the application, not by opening the import modal or the saved detail.
    let db = rt.app().db();
    let mut stored = twilight_core::twilight_db::external_import::document(db, &id).unwrap();
    stored["imported"]["entries"][2]["resolution"] = json!({"state":"pending"});
    let rev = twilight_core::twilight_db::library::get_browse_revision(db, "playlists").unwrap();
    twilight_core::twilight_db::external_import::commit(
        db,
        &json!({"doc":stored,"target":id,"expected":rev}),
    )
    .unwrap();
    let resumed = ExternalImports::new(&rt);
    let follow = tokio::spawn(ExternalImports::follow(Arc::downgrade(&resumed)));
    tokio::time::timeout(Duration::from_secs(5),async{loop{
        if twilight_core::twilight_db::external_import::detail(db,&json!({"id":id})).unwrap()["counts"]["local"]==3{break;}
        tokio::time::sleep(Duration::from_millis(20)).await;
    }}).await.map_err(|e|e.to_string())?;
    drop(resumed);
    follow.await.unwrap();
    rt.shutdown_async().await.unwrap();
    Ok(())
}

async fn await_state(
    owner: &ExternalImports,
    id: &str,
    until: impl Fn(&Value) -> bool,
) -> Result<Value, String> {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let value = owner.act("status", json!({"id":id})).await?;
            if until(&value) {
                return Ok(value);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bounded_provider_pages_cancel_stale_mapping_and_refresh_copy() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path().join("plugins");
    let dir = root.join("com.example.playlist-fixture");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("plugin.json"),json!({"id":"com.example.playlist-fixture","version":"1.0.0","name":"Import QA","description":"offline","author":"QA","license":"MIT","type":["provider"],"main":"index.mjs","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network","library:read"]}).to_string()).unwrap();
    std::fs::write(
        dir.join("index.mjs"),
        include_str!("fixtures/playlist-import.mjs"),
    )
    .unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(profile.path().join("profile"), None);
    cfg.plugins_dir = Some(root);
    cfg.bundled_plugins_dir = Some(profile.path().join("absent"));
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    rt.set_plugin_enabled("com.example.playlist-fixture", true)
        .await
        .unwrap();
    let s = ExternalImports::new(&rt);
    let start = |id: u32| {
        s.act("link",json!({"link":format!("https://y.qq.com/n/ryqq/playlist/{id}"),"credentials":{"accessToken":"demo-not-for-plugin"}}))
    };
    let a = start(779).await?;
    let key = a["preview"]["id"].as_str().unwrap();
    let reading = await_state(&s, key, |v| v["preview"]["count"] == 100).await?;
    assert_eq!(reading["preview"]["page"], 2);
    assert!(start(779).await.is_err(), "duplicate reader must not start");
    let canceled = s.act("cancel", json!({"id":key})).await?;
    assert_eq!(canceled["preview"]["complete"], false);
    assert_eq!(canceled["preview"]["count"], 100);
    assert!(
        s.act(
            "save",
            json!({"id":key,"revision":canceled["preview"]["revision"]})
        )
        .await
        .is_err()
    );
    s.act(
        "discard",
        json!({"id":key,"revision":canceled["preview"]["revision"]}),
    )
    .await?;
    let b = start(780).await?;
    let bad = await_state(&s, b["preview"]["id"].as_str().unwrap(), |v| {
        v["preview"]["reading"] == false
    })
    .await?;
    assert_eq!(bad["preview"]["complete"], false);
    assert!(bad["preview"]["error"].is_string());
    let interrupted = start(782).await?;
    let resume_id = interrupted["preview"]["id"].as_str().unwrap();
    let partial = await_state(&s, resume_id, |v| v["preview"]["reading"] == false).await?;
    assert_eq!(partial["preview"]["count"], 100);
    assert!(partial["preview"]["firstError"].as_str().unwrap().contains("timeout"));
    let resumed = start(782).await?;
    assert_eq!(resumed["preview"]["id"], resume_id);
    let complete = await_state(&s, resume_id, |v| v["preview"]["reading"] == false).await?;
    assert_eq!(complete["preview"]["complete"], true, "{complete}");
    assert_eq!(complete["preview"]["count"], 205);
    let good = start(781).await?;
    let id = good["preview"]["id"].as_str().unwrap();
    let final_doc = await_state(&s, id, |v| {
        v["preview"]["complete"] == true && v["rows"][0]["state"] == "streaming"
    })
    .await?;
    assert_eq!(final_doc["preview"]["count"], 205);
    assert_eq!(final_doc["rows"].as_array().unwrap().len(), 8);
    // Let the matching batches settle, as the real modal does when it polls its staged revision.
    let mut stage = final_doc;
    let saved = loop {
        match s
            .act(
                "save",
                json!({"id":id,"revision":stage["preview"]["revision"]}),
            )
            .await
        {
            Ok(v) => break v,
            Err(e) if e.contains("暂存歌单已更新") => {
                stage = s.act("status", json!({"id":id})).await?
            }
            Err(e) => return Err(e),
        }
    };
    assert_eq!(saved["id"], id);
    let last = s.act("detail", json!({"id":id,"offset":200})).await?;
    assert_eq!(last["rows"].as_array().unwrap().len(), 5);
    let doc = twilight_core::twilight_db::external_import::document(rt.app().db(), id).unwrap();
    assert!(!doc.to_string().contains("demo-not-for-plugin"));
    let first = s.act("rows", json!({"id":id,"offset":0})).await?;
    let e = &first["rows"][0];
    let before_generation = &first["data"]["generation"];
    s.act("remove",json!({"id":id,"entryId":e["entryId"],"entryRevision":e["revision"],"generation":before_generation})).await?;
    assert!(s.act("remove",json!({"id":id,"entryId":e["entryId"],"entryRevision":e["revision"],"generation":before_generation})).await.is_err());
    let target = s.act("enter", json!({"target":id})).await?;
    assert_eq!(target["target"]["locallyEdited"], true);
    let csv = profile.path().join("更新.csv");
    std::fs::write(&csv, "A,B,C\n潮,海,90\n雨,港,121").unwrap();
    let draft = s.selected_file(csv.clone()).await?;
    let cid = draft["preview"]["id"].as_str().unwrap();
    let mapped=s.act("configure",json!({"id":cid,"revision":draft["preview"]["revision"],"columns":{"title":0,"artist":1,"duration":2}})).await?;
    assert_eq!(mapped["rows"][1]["original"]["title"], "雨");
    let draft = await_state(&s, cid, |v| v["rows"][1]["state"] != "pending").await?;
    let target_gen = target["target"]["generation"].clone();
    assert!(s.act("save",json!({"id":cid,"revision":draft["preview"]["revision"],"target":{"id":id,"generation":before_generation,"overwrite":true}})).await.is_err());
    let draft = s.act("status", json!({"id":cid})).await?;
    let copy=s.act("save",json!({"id":cid,"revision":draft["preview"]["revision"],"target":{"id":id,"generation":target_gen,"overwrite":false}})).await?;
    assert_ne!(&copy["id"], id);
    let restored = s.selected_file(csv).await?;
    let rid = restored["preview"]["id"].as_str().unwrap();
    s.act("configure",json!({"id":rid,"revision":restored["preview"]["revision"],"columns":{"title":0,"artist":1,"duration":2}})).await?;
    let stage = await_state(&s, rid, |v| {
        v["rows"].as_array().is_some_and(|r| r.len() == 2) && v["rows"][1]["state"] != "pending"
    })
    .await?;
    assert_eq!(s.act("save",json!({"id":rid,"revision":stage["preview"]["revision"],"target":{"id":id,"generation":target_gen,"overwrite":true}})).await?["id"],id);
    let latest = s.act("detail", json!({"id":id})).await?;
    assert_eq!(latest["total"], 2);
    assert_ne!(latest["data"]["locallyEdited"], true);
    let apple = profile.path().join("资料库.xml");
    std::fs::write(&apple,r#"<?xml version="1.0"?><plist><dict><key>Tracks</key><dict>
        <key>3</key><dict><key>Name</key><string>第一曲</string></dict>
        <key>4</key><dict><key>Name</key><string>返场</string></dict></dict>
        <key>Playlists</key><array><dict><key>Name</key><string>A 面</string><key>Playlist Items</key><array><dict><key>Track ID</key><integer>3</integer></dict></array></dict>
        <dict><key>Name</key><string>B 面</string><key>Playlist Items</key><array><dict><key>Track ID</key><integer>4</integer></dict><dict><key>Track ID</key><integer>4</integer></dict></array></dict></array></dict></plist>"#).unwrap();
    let a = s.selected_file(apple).await?;
    assert_eq!(a["lists"][1]["name"], "B 面");
    let aid = a["preview"]["id"].as_str().unwrap();
    let a = await_state(&s, aid, |v| v["rows"][0]["state"] != "pending").await?;
    let switched = s
        .act(
            "configure",
            json!({"id":aid,"revision":a["preview"]["revision"],"playlistIndex":1}),
        )
        .await?;
    assert_eq!(switched["preview"]["name"], "B 面");
    assert_eq!(switched["preview"]["count"], 2);
    assert_eq!(switched["rows"][0]["original"]["title"], "返场");
    assert_ne!(switched["rows"][0]["id"], switched["rows"][1]["id"]);
    assert!(
        s.act(
            "link",
            json!({"link":"https://demo:secret@y.qq.com/n/ryqq/playlist/779"})
        )
        .await
        .is_err()
    );
    drop(s);
    rt.shutdown_async().await.unwrap();
    Ok(())
}
