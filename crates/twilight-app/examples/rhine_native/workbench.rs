use super::*;
use serde_json::{Value, json};

async fn reach(h: WindowHandle<RhineView>, id: &str, cx: &mut AsyncApp) -> Result<()> {
    reveal(h, id, cx).await?;
    click(h, cx, id)
}
async fn reveal(h: WindowHandle<RhineView>, id: &str, cx: &mut AsyncApp) -> Result<()> {
    for _ in 0..45 {
        frame(h, cx).await?;
        let hit = cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let rect = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|r| r.first())
                .copied()
                .with_context(|| format!("missing control {id}"))?;
            let middle = rect[1] + rect[3] * 0.5;
            if middle > 250. && middle < 890. {
                return Ok(true);
            }
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(1040.), px(600.)),
                    delta: ScrollDelta::Pixels(point(
                        px(0.),
                        px(if middle < 250. { 250. } else { -250. }),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(false)
        })??;
        if hit {
            return Ok(());
        }
    }
    anyhow::bail!("control out of scroll range {id}")
}
async fn input(h: WindowHandle<RhineView>, id: &str, value: &str, cx: &mut AsyncApp) -> Result<()> {
    reach(h, id, cx).await?;
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("ctrl-a").unwrap(), cx);
        w.dispatch_keystroke(
            Keystroke {
                key: "text".into(),
                key_char: Some(value.into()),
                modifiers: Default::default(),
            },
            cx,
        );
    })?;
    frame(h, cx).await
}
async fn open(h: WindowHandle<RhineView>, page: WorkspacePage, cx: &mut AsyncApp) -> Result<()> {
    h.update(cx, |v, _, cx| v.show_workspace(page, cx))?;
    frame(h, cx).await
}

pub(super) async fn run(h: WindowHandle<RhineView>, cx: &mut AsyncApp, out: &Path) -> Result<()> {
    let state = Arc::new(Mutex::new(json!({
        "settings":serde_json::to_value(twilight_core::AppSettings::default())?,
        "audio":{"output":"wasapi","device":"fixture","outputs":[{"id":"wasapi","label":"WASAPI"}],"devices":[{"id":"fixture","label":"受控静音设备"}],"processing":{"dspEnabled":true,"directMode":false,"clipGuard":true,"gapless":true,"crossfeedEnabled":false,"eqEnabled":false,"crossfadeSeconds":2.0,"eqPreamp":0.0,"volumeNormalization":"off","eqMode":"graphic","eqBands":[{"frequency":1000.0,"gain":0.0,"q":1.0,"filterType":"peak"}]}},
        "playlists":[{"id":"playlist-a","name":"受控歌单","isDefault":false,"tracks":[{"id":"fixture-a","title":"受控曲目","artist":"Fixture","duration":120.0}]}],
        "dsp":{"state":{"pinnedSceneId":null,"activeSceneId":"scene-a","scenes":[{"id":"scene-a","name":"透明处理","graph":{"nodes":[{"id":"gain-a","type":"gain","enabled":true,"params":{"preampDb":0.0}},{"id":"gain-b","type":"gain","enabled":true,"params":{"preampDb":1.0}}]}}]},"status":{"totalLatencyFrames":0},"catalog":[{"type":"gain","label":"增益"}],"templates":[{"id":"transparent","name":"透明"}]},
        "metadata":{"revision":4,"value":{"albums":{},"config":{"musicBrainzContact":"fixture@example.invalid"}}},
        "metadataJob":{"running":false,"completed":0,"total":1,"updated":0,"failed":0,"notFound":0},
        "writes":[]
    })));
    let delayed = Arc::new(Mutex::new(Vec::<(String, u64, Value)>::new()));
    let shared = state.clone();
    let late = delayed.clone();
    let entity = h.update(cx, |_, _, cx| cx.entity())?;
    let subscription=cx.update(|cx|cx.subscribe(&entity,move|view,event:&RhineAction,cx|{
        let RhineAction::Host{method,params,request}=event else{return};
        let mut s=shared.lock().unwrap();
        let mut value=match method.as_str(){
            "settings.read"=>json!({"settings":s["settings"],"appVersion":"controlled-fixture"}),
            "audio.read"=>s["audio"].clone(),"dsp.read"=>s["dsp"].clone(),"library.playlists"=>s["playlists"].clone(),
            "player.queue"=>json!([{"id":"fixture-a","queueEntryId":"entry-a","title":"受控曲目","artist":"Fixture","duration":120.0}]),
            "online.providers"=>json!([{"id":"fixture-a","name":"源 A","methods":["checkLogin","getQrLogin","searchSongs"],"qrStatusCodes":{"success":803}},{"id":"fixture-b","name":"源 B","methods":["checkLogin","searchSongs"]}]),
            "online.login"=>json!({"loggedIn":false}),"online.search"=>json!({"items":[{"id":"result-b","title":"B 正确结果","artist":"Source B","duration":90.0}],"total":1}),
            "stats.read"=>json!({"days":{(chrono::Local::now().format("%Y-%m-%d").to_string()):3600.0},"top":[{"title":"受控曲目","artist":"Fixture","plays":3,"seconds":1800.}],"recent":[{"title":"受控曲目","artist":"Fixture","plays":3,"seconds":1800.}]}),
            "music.metadata.read"=>s["metadata"].clone(),
            "music.metadata.operate"=>match params["operation"].as_str().unwrap_or(""){
                "status"=>json!({"introductions":s["metadataJob"]}),
                "introductions"=>{s["metadataJob"]["running"]=json!(true);s["metadataJob"].clone()},
                "cancel"=>{s["metadataJob"]["running"]=json!(false);s["metadataJob"]["cancelled"]=json!(true);s["metadataJob"].clone()},
                "task"=>json!({"scope":params["body"]["scope"],"albums":[{"id":"album-0000","title":"受控专辑"}]}),
                "reconcile"=>json!({"result":{"albums":[{"id":"album-0000","description":"核对后的介绍"}]},"rebound":1,"unresolved":[]}),
                "preview"=>json!({"entries":[{"id":"album-0000","title":"受控专辑","action":"add","reason":"新增介绍"}],"counts":{"add":1,"replace":0},"canApply":true}),
                "import"=>{s["metadata"]["revision"]=json!(5);json!({"imported":1,"backup":"music-metadata.backup-4.json"})},
                "history"=>json!({"total":1,"revisions":[2]}),
                "history.read"=>json!({"revision":2,"value":{"albums":{"album-0000":{"description":"受控历史介绍"}}}}),
                "restore"=>{assert_eq!(params["body"]["expectedRevision"],s["metadata"]["revision"],"stale restore revision");s["metadata"]["revision"]=json!(6);s["metadata"].clone()},
                "inventory"=>json!({"total":1,"items":[{"id":"album-0000","disposition":"bound","bindings":[{"entityId":"track-a","collectionId":"collection-a","trackIds":["track-a"]}],"value":{"description":"受控原始介绍"}}]}),
                "provenance.list"=>json!({"revision":6,"total":1,"offset":0,"items":[{"albumId":"album-0000","snapshotRevision":-1,"title":"受控专辑","description":"历史来源待确认","truncated":true,"sourceName":"历史记录","disposition":"pending"}]}),
                "provenance.read"=>json!({"revision":6,"item":{"albumId":"album-0000","snapshotRevision":-1,"title":"受控专辑","description":"历史来源待确认的完整介绍","truncated":false,"sourceName":"历史记录","disposition":"pending"}}),
                "provenance.review"=>{assert_eq!(params["body"]["description"],"历史来源待确认的完整介绍");assert_eq!(params["body"]["expectedRevision"],6);s["metadata"]["revision"]=json!(7);json!({"revision":7,"total":0,"offset":0,"items":[]})},
                _=>Value::Null,
            },
            "settings.update"=>{for(k,v)in params["patch"].as_object().unwrap(){s["settings"][k]=v.clone();}Value::Null},
            "audio.processing"=>{for(k,v)in params["patch"].as_object().unwrap(){s["audio"]["processing"][k]=v.clone();}Value::Null},
            "dsp.node"=>{if params["action"]=="update"{for(k,v)in params["params"].as_object().into_iter().flatten(){s["dsp"]["state"]["scenes"][0]["graph"]["nodes"][0]["params"][k]=v.clone();}}else if params["action"]=="move"{s["dsp"]["state"]["scenes"][0]["graph"]["nodes"].as_array_mut().unwrap().swap(0,1);}Value::Null},
            "library.removeFromPlaylist"=>{s["playlists"][0]["tracks"]=json!([]);Value::Null},
            "library.createPlaylist"=>{s["playlists"].as_array_mut().unwrap().push(json!({"id":"queue-saved","name":params["name"],"tracks":[]}));json!("queue-saved")},
            "library.addToPlaylist"=>{s["playlists"].as_array_mut().unwrap().iter_mut().find(|p|p["id"]==params["playlistId"]).unwrap()["tracks"].as_array_mut().unwrap().push(json!({"id":params["id"]}));Value::Null},
            _=>Value::Null,
        };
        if method=="online.search"&&params["providerId"]=="fixture-a"{value=json!({"items":[{"id":"stale-a","title":"A 过期结果"}],"total":1});late.lock().unwrap().push((method.clone(),*request,value));return;}
        if !method.ends_with(".read")&&!method.ends_with(".list"){s["writes"].as_array_mut().unwrap().push(json!({"method":method,"params":params}));}
        drop(s);
        let method=method.clone();let request=*request;
        cx.defer(move|cx|view.update(cx,|v,cx|v.finish_host_request(&method,request,Ok(value),cx)));
    }));
    open(h, WorkspacePage::Settings, cx).await?;
    snap(h, cx, out, "workspace-settings")?;
    reach(h, "rhine-settings-autoCheckLogin", cx).await?;
    frame(h, cx).await?;
    let updated = state.lock().unwrap()["settings"]["autoCheckLogin"].clone();
    open(h, WorkspacePage::Stats, cx).await?;
    snap(h, cx, out, "workspace-stats")?;
    open(h, WorkspacePage::Settings, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| {
            v.host_results["settings.read"]["settings"]["autoCheckLogin"].clone()
        })? == updated,
        "settings return lost saved value"
    );
    open(h, WorkspacePage::Audio, cx).await?;
    input(h, "rhine-input-audio-eqPreamp", "-3.5", cx).await?;
    reach(h, "rhine-save-audio-eqPreamp", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["audio"]["processing"]["eqPreamp"] == json!(-3.5),
        "audio numeric write failed"
    );
    snap(h, cx, out, "workspace-audio")?;
    open(h, WorkspacePage::Dsp, cx).await?;
    input(h, "rhine-input-dsp-0-0-preampDb", "-2.25", cx).await?;
    reach(h, "rhine-save-dsp-0-0-preampDb", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["dsp"]["state"]["scenes"][0]["graph"]["nodes"][0]["params"]["preampDb"]
            == json!(-2.25),
        "dsp numeric write failed"
    );
    reach(h, "rhine-dsp-0-1-up", cx).await?;
    frame(h, cx).await?;
    snap(h, cx, out, "workspace-dsp")?;
    anyhow::ensure!(
        state.lock().unwrap()["dsp"]["state"]["scenes"][0]["graph"]["nodes"][0]["id"] == "gain-b",
        "dsp move failed"
    );
    open(h, WorkspacePage::Playlists, cx).await?;
    reach(h, "rhine-playlist-0-0-remove", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["playlists"][0]["tracks"]
            .as_array()
            .unwrap()
            .is_empty(),
        "playlist remove failed"
    );
    open(h, WorkspacePage::Queue, cx).await?;
    input(h, "rhine-input-queue-save-name", "保存的受控队列", cx).await?;
    reach(h, "rhine-queue-save", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["playlists"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "queue-saved" && p["tracks"][0]["id"] == "fixture-a"),
        "queue save failed"
    );
    snap(h, cx, out, "workspace-queue-saved")?;
    open(h, WorkspacePage::Online, cx).await?;
    input(h, "rhine-input-online-query", "test", cx).await?;
    reach(h, "rhine-online-search", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        !delayed.lock().unwrap().is_empty(),
        "missing controlled delayed request"
    );
    reach(h, "rhine-provider-fixture-b", cx).await?;
    frame(h, cx).await?;
    for (method, request, value) in delayed.lock().unwrap().drain(..) {
        h.update(cx, |v, _, cx| {
            v.finish_host_request(&method, request, Ok(value), cx)
        })?;
    }
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v.host_results.contains_key("online.search"))?,
        "stale provider reply appeared after source switch"
    );
    reach(h, "rhine-online-search", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(
            cx,
            |v, _, _| v.host_results["online.search"]["items"][0]["id"] == "result-b"
        )?,
        "new provider search unavailable"
    );
    snap(h, cx, out, "workspace-provider-race")?;
    open(h, WorkspacePage::Metadata, cx).await?;
    reach(h, "rhine-metadata-scope-selected", cx).await?;
    reach(h, "rhine-metadata-query-introductions", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["metadataJob"]["running"] == true,
        "metadata job did not start"
    );
    snap(h, cx, out, "workspace-metadata-running")?;
    reach(h, "rhine-metadata-task", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v
            .host_errors
            .get("music.metadata.operate")
            .is_some_and(|e| e.contains("正在进行")))?,
        "running metadata job did not block task export"
    );
    reach(h, "rhine-metadata-cancel-introductions", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["metadataJob"]["running"] == false,
        "metadata cancel failed"
    );
    reach(h, "rhine-metadata-scope-all", cx).await?;
    reach(h, "rhine-metadata-task", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.host_results["music.metadata.task"]["scope"]
            == "all")?,
        "metadata task scope not applied"
    );
    input(
        h,
        "rhine-input-metadata-json",
        r#"{"albums":[{"id":"old-id","description":"待核对的介绍"}]}"#,
        cx,
    )
    .await?;
    reach(h, "rhine-metadata-reconcile", cx).await?;
    frame(h, cx).await?;
    reach(h, "rhine-metadata-use-reconciled", cx).await?;
    reach(h, "rhine-metadata-preview", cx).await?;
    frame(h, cx).await?;
    reveal(h, "rhine-metadata-import", cx).await?;
    snap(h, cx, out, "workspace-metadata-preview")?;
    reach(h, "rhine-metadata-import", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["metadata"]["revision"] == 5,
        "metadata import failed"
    );
    reach(h, "rhine-metadata-history", cx).await?;
    frame(h, cx).await?;
    reach(h, "rhine-metadata-history-read-2", cx).await?;
    frame(h, cx).await?;
    reach(h, "rhine-metadata-restore-review", cx).await?;
    frame(h, cx).await?;
    snap(h, cx, out, "workspace-metadata-restore")?;
    reach(h, "rhine-metadata-restore", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["metadata"]["revision"] == 6,
        "metadata revision restore failed"
    );
    reach(h, "rhine-metadata-provenance.list", cx).await?;
    frame(h, cx).await?;
    reach(h, "rhine-metadata-provenance-read-0", cx).await?;
    frame(h, cx).await?;
    reveal(h, "rhine-metadata-review-manual", cx).await?;
    snap(h, cx, out, "workspace-metadata-provenance")?;
    reach(h, "rhine-metadata-review-manual", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state.lock().unwrap()["metadata"]["revision"] == 7,
        "metadata provenance review failed"
    );
    std::fs::write(
        out.join("workspace-receipt.json"),
        serde_json::to_vec_pretty(&*state.lock().unwrap())?,
    )?;
    drop(subscription);
    Ok(())
}
