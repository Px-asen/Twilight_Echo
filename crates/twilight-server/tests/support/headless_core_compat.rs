//! One live Core owner behind both historical Admin RPC and original-client TLS RPC.
use super::*;
use std::net::{Ipv4Addr, SocketAddr};
use twilight_bridge::remote::tls_json_call;

async fn legacy(rt: &ServerRuntime, name: &str, payload: Value) -> Value {
    rt.handle_rpc(&CoreRequestEnvelope { kind: "command".into(), name: name.into(), payload,
        epoch: rt.epoch().into(), request_id: format!("old-{name}") }).await.unwrap()
}

struct Original { addr: SocketAddr, fp: String, token: String, epoch: String, target: String, sequence: u64 }
impl Original {
    async fn pair(rt: &ServerRuntime) -> Self {
        let status = legacy(rt, "remote.status", json!({})).await;
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, rt.remote_port().unwrap()));
        let fp = status["tlsFingerprint"].as_str().unwrap().to_owned();
        let nonce = twilight_bridge::random_base64url(32).unwrap();
        let digest = hex::decode(twilight_plugins::hex_sha256(nonce.as_bytes())).unwrap();
        let commitment = b64_encode(&digest).trim_end_matches('=').replace('+', "-").replace('/', "_");
        let (status, ticket) = tls_json_call(addr, &fp, "POST", "/api/pair/requests", None,
            Some(&json!({"deviceName":"Headless compatibility", "commitment":commitment}))).await.unwrap();
        assert_eq!(status, 202);
        let (status, _) = tls_json_call(addr, &fp, "POST", "/api/pair/reveal", None,
            Some(&json!({"requestId":ticket["requestId"],"claimSecret":ticket["claimSecret"],"nonce":nonce}))).await.unwrap();
        assert_eq!(status, 200);
        legacy(rt, "remote.decidePairing", json!({"requestId":ticket["requestId"],"allow":true})).await;
        let (status, claim) = tls_json_call(addr, &fp, "POST", "/api/pair/claim", None,
            Some(&json!({"requestId":ticket["requestId"],"claimSecret":ticket["claimSecret"]}))).await.unwrap();
        assert_eq!(status, 200);
        let mut client = Self { addr, fp, token:claim["token"].as_str().unwrap().into(),
            epoch:"bootstrap".into(), target:rt.core().remote_listener_snapshot().await.unwrap().server_id, sequence:0 };
        let boot = client.call("query", "state.snapshot", json!({})).await;
        assert_eq!(boot["kind"], "response"); assert_eq!(boot["ok"], true, "{boot}");
        client.epoch = boot["epoch"].as_str().unwrap().into();
        assert_ne!(client.epoch, rt.epoch());
        client
    }
    fn envelope(&mut self, kind: &str, name: &str, payload: Value) -> Value {
        self.sequence += 1;
        json!({"protocolVersion":1,"kind":kind,"name":name,"payload":payload,"epoch":self.epoch,
            "targetId":self.target,"zoneId":"local","requestId":format!("new-{}",self.sequence)})
    }
    async fn send(&self, envelope: &Value) -> Value {
        let (status, value) = tls_json_call(self.addr,&self.fp,"POST","/api/core/rpc",Some(&self.token),Some(envelope)).await.unwrap();
        assert_eq!(status, 200, "{value}"); value
    }
    async fn call(&mut self, kind: &str, name: &str, payload: Value) -> Value {
        let envelope = self.envelope(kind,name,payload); self.send(&envelope).await
    }
    async fn value(&mut self, kind: &str, name: &str, payload: Value) -> Value {
        let reply = self.call(kind,name,payload).await;
        assert_eq!(reply["ok"],true,"{name}: {reply}"); reply["value"].clone()
    }
}

#[tokio::test(flavor="multi_thread", worker_threads=2)]
async fn headless_core_assets_tls_envelope_and_restart_share_one_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("profile");
    initialize_server_profile(&root,&[]).unwrap();
    let assets = root.join("dsp-assets"); fs::create_dir_all(&assets).unwrap();
    let old_path = assets.join("existing-room.wav"); write_silent_wav(&old_path,0.02);
    let old_archive = assets.join("saved-archive.tedsp"); fs::write(&old_archive,b"legacy stored archive").unwrap();
    let old_catalog = json!({"revision":7,"vst3Enabled":true,"assets":[
        {"id":"old-ir-id","kind":"impulseResponse","name":"Existing room","fileName":"room.wav","path":old_path,"byteSize":fs::metadata(&old_path).unwrap().len(),"sha256":"old-ir-sha"},
        {"id":"old-profile-id","kind":"profile","name":"Existing archive","fileName":"saved.tedsp","path":old_archive,"byteSize":21,"sha256":"old-profile-sha"}]});
    fs::write(assets.join("catalog.json"),serde_json::to_vec_pretty(&old_catalog).unwrap()).unwrap();
    let settings = twilight_core::SettingsStore::load_or_default(root.join("settings.json"),root.join("music-cache")).unwrap();
    settings.update(|s| { s.audio_output = tae::OutputBackend::Wasapi; s.audio_device="saved-desktop-device".into();
        s.software_volume=0.35;s.watch_library=false;s.music_identification.setup=Some("declined".into()); }).unwrap();
    drop(settings);
    let mut opts=ServerRuntimeOptions::for_profile(root.clone(),false);opts.initial_pin=Some("654321".into());
    let rt=ServerRuntime::start(opts.clone()).await.unwrap();
    assert_eq!(rt.core().app().settings().snapshot().audio_device,"saved-desktop-device");
    let native=rt.core().app().playback().native().unwrap();
    assert_eq!(native.engine.playback_info().unwrap().output_info.actual_backend,"bridge-pcm");
    let canonical=rt.core().app().playback().dsp_assets_list();
    assert_eq!(canonical.len(),2);assert_eq!(canonical[0].id,"old-ir-id");assert_eq!(canonical[0].path,old_path);
    assert!(canonical.iter().any(|a|a.kind==tae::DspAssetKind::Profile));
    let old=legacy(&rt,"zones.dsp.library",json!({"zoneId":"local"})).await;
    assert_eq!(old["assets"][0]["id"],"old-ir-id");
    let mut client=Original::pair(&rt).await;
    let library=client.value("query","zones.dsp.library",json!({"zoneId":"local"})).await;
    assert_eq!(library["assets"]["items"].as_array().unwrap().len(),2);
    let mut minimal=client.envelope("query","zones.dsp.library",json!({"zoneId":"local"}));
    for key in ["protocolVersion","targetId","zoneId"] { minimal.as_object_mut().unwrap().remove(key); }
    assert_eq!(client.send(&minimal).await["kind"],"response");
    let request=client.envelope("command","zones.dsp.library.edit",json!({"zoneId":"local","revision":library["revision"],"edit":{"kind":"createScene","name":"Shared room"}}));
    assert_eq!(client.send(&request).await["ok"],true);
    assert_eq!(client.send(&request).await["error"]["code"],"OUTCOME_UNKNOWN");
    let old=legacy(&rt,"zones.dsp.library",json!({"zoneId":"local"})).await;
    let scene=old["scenes"].as_array().unwrap().iter().find(|s|s["name"]=="Shared room").unwrap()["id"].clone();
    legacy(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","edit":{"kind":"applyScene","sceneId":scene}})).await;
    legacy(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","edit":{"kind":"edit","eqEnabled":true,"crossfeedEnabled":true,"preampDb":-3.5}})).await;
    let rack=rt.core().app().playback().native().unwrap().dsp.confirmed_rack().unwrap().0;
    assert_eq!(rack.scene_id.as_deref(),scene.as_str());assert_eq!(rack.processing.eq_preamp,-3.5);
    let state=client.value("query","audio.dsp",json!({})).await;
    assert_eq!(state["processing"]["eqPreamp"],-3.5);assert_eq!(state["activeSceneId"],scene);
    let session=client.value("query","providers.session",json!({"providerId":"ncm"})).await;
    assert_eq!(session,json!({"providerId":"ncm","loggedIn":false}));
    let mut wrong=client.envelope("query","state.snapshot",json!({}));wrong["targetId"]=json!("other-server");
    assert_eq!(client.send(&wrong).await["error"]["code"],"WRONG_TARGET");
    let mut stale=client.envelope("query","audio.dsp",json!({}));stale["epoch"]=json!("previous-boot");
    assert_eq!(client.send(&stale).await["error"]["code"],"STALE_EPOCH");
    let denied=client.call("command","plugins.management.upload.begin",json!({"fileName":"disabled.tep","byteSize":20})).await;
    assert_eq!(denied["error"]["code"],"FORBIDDEN");
    // PIN browser sessions retain old HTTP RPC and receive Core SSE, but cannot export sessions.
    let (status,pair)=http_req(rt.remote_port().unwrap(),"POST","/api/pair",None,Some(&json!({"pin":"654321"}))).await;
    assert_eq!(status,200);let pair:Value=serde_json::from_slice(&pair).unwrap();let pin=pair["token"].as_str().unwrap();
    let session_request=client.envelope("query","providers.session",json!({"providerId":"ncm"}));
    let (_,reply)=http_req(rt.remote_port().unwrap(),"POST","/api/core/rpc",Some(pin),Some(&session_request)).await;
    let reply:Value=serde_json::from_slice(&reply).unwrap();assert_eq!(reply["error"]["code"],"FORBIDDEN");
    let (status,reply)=http_req(rt.remote_port().unwrap(),"POST","/api/core/rpc",Some(pin),Some(&json!({"kind":"query","name":"zones.dsp.library","payload":{"zoneId":"local"},"epoch":rt.epoch(),"requestId":"old-http"}))).await;
    assert_eq!(status,200);let reply:Value=serde_json::from_slice(&reply).unwrap();assert_eq!(reply["result"]["totalAssets"],2);assert!(reply.get("value").is_none());
    let (status,_)=http_req(rt.remote_port().unwrap(),"POST","/api/core/rpc",Some(pin),Some(&json!({"kind":"query","name":"zones.dsp.library","payload":{},"epoch":"00000000-0000-4000-8000-000000000001","requestId":"stale-legacy"}))).await;
    assert_eq!(status,400);
    let mut stream=TcpStream::connect(client.addr).await.unwrap();
    stream.write_all(format!("GET /api/core/events?token={pin} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
    let events=tokio::time::timeout(Duration::from_secs(5),async {
        let mut data=String::new();let mut chunk=[0;16384];
        while !data.contains("event: core_state") || !data.contains(&client.epoch) {
            let n=stream.read(&mut chunk).await.unwrap();assert!(n>0);data.push_str(&String::from_utf8_lossy(&chunk[..n]));
        } data
    }).await.unwrap();
    assert!(!events.contains("cookie"));assert!(events.contains("sequence"));drop(stream);
    let library=client.value("query","zones.dsp.library",json!({"zoneId":"local"})).await;
    client.value("command","zones.dsp.library.edit",json!({"zoneId":"local","revision":library["revision"],"edit":{"kind":"removeAsset","id":"old-ir-id"}})).await;
    assert_eq!(legacy(&rt,"zones.dsp.library",json!({"zoneId":"local"})).await["totalAssets"],1);
    assert!(!old_path.exists());
    let plugin=tmp.path().join("restart-tool");fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("plugin.json"),serde_json::to_vec(&json!({"id":"headless-restart-tool","name":"Restart fixture","version":"1.0.0","author":"Tests","license":"MIT","description":"Offline startup fixture","type":["tool"],"main":"index.js","engines":{"twilightEcho":"*"},"apiVersion":4,"permissions":["settings"]})).unwrap()).unwrap();
    fs::write(plugin.join("index.js"),b"module.exports={async activate(ctx){await ctx.settings.set('starts',(await ctx.settings.get('starts')||0)+1)}}").unwrap();
    rt.core().plugin_manager().install_dev_directory(&plugin,true).await.unwrap();
    rt.core().plugin_manager().ensure_plugin_active("headless-restart-tool").await.unwrap();
    let starts=rt.core().plugin_manager().settings_repository().get("headless-restart-tool","starts").unwrap().unwrap().as_u64().unwrap();
    rt.stop(false).await.unwrap();drop(rt);
    // The stale legacy catalog still names the removed IR. Canonical ownership prevents resurrection.
    fs::write(assets.join("catalog.json"),serde_json::to_vec(&old_catalog).unwrap()).unwrap();
    let rt=ServerRuntime::start(opts).await.unwrap();
    assert_eq!(rt.core().app().playback().dsp_assets_list().len(),1);
    assert_eq!(rt.core().app().settings().snapshot().audio_device,"saved-desktop-device");
    assert_eq!(rt.core().app().playback().native().unwrap().dsp.rack_state().processing.eq_preamp,-3.5);
    assert_eq!(rt.core().app().settings().snapshot().dsp_pinned_scene_id.as_deref(),scene.as_str());
    let restarted=rt.core().plugin_manager().settings_repository().get("headless-restart-tool","starts").unwrap().unwrap().as_u64().unwrap();
    assert!(restarted>starts,"enabled headless plugin did not resume");
    let next=Original::pair(&rt).await;assert_ne!(next.epoch,client.epoch);
    rt.stop(false).await.unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn headless_native_pcm_advances_and_naturally_changes_queue_without_speakers() {
    let tmp=tempfile::tempdir().unwrap();let root=tmp.path().join("profile");
    initialize_server_profile(&root,&[]).unwrap();
    let one=tmp.path().join("one.wav");let two=tmp.path().join("two.wav");
    write_silent_wav(&one,0.4);write_silent_wav(&two,4.0);
    let mut opts=ServerRuntimeOptions::for_profile(root,false);opts.enable_remote=false;
    let rt=ServerRuntime::start(opts).await.unwrap();
    let items=vec![
        twilight_db::queue::QueueInsertItem {track_id:"first".into(),snapshot_json:Some(json!({"source":one,"duration":0.4}).to_string())},
        twilight_db::queue::QueueInsertItem {track_id:"second".into(),snapshot_json:Some(json!({"source":two,"duration":4.0}).to_string())}];
    rt.core().app().playback().load_tracks(&items,0,twilight_core::PlaybackOrderMode::Sequential,"test",true).unwrap();
    let advanced=tokio::time::timeout(Duration::from_secs(5),async {
        loop {
            let snapshot=rt.core().app().playback().snapshot();
            let info=rt.core().app().playback().native().unwrap().engine.playback_info().unwrap();
            if snapshot.window.as_ref().and_then(|w|w.current.as_ref()).is_some_and(|t|t.track_id=="second") && info.position>0.1 {break info;}
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await;
    let diagnostic=rt.core().app().playback().native().unwrap().engine.playback_info().unwrap();
    rt.stop(false).await.unwrap();
    let info=advanced.unwrap_or_else(|error|panic!("native playback stalled: {error}; {diagnostic:?}"));
    assert_eq!(info.output_info.actual_backend,"bridge-pcm");assert!(info.position>0.1);
}

#[test]
fn headless_core_manifest_backup_export_migration_and_upgrade_keep_owned_paths() {
    let tmp=tempfile::tempdir().unwrap();let source=tmp.path().join("source");
    initialize_server_profile(&source,&[]).unwrap();
    let mut assets=tae::DspAssetLibrary::load(source.join("dsp-assets")).unwrap();
    let original=assets.import_bytes(tae::DspAssetKind::CorrectionProfile,"room.apo","Room",b"Preamp: -2 dB\nFilter: ON PK Fc 1000 Hz Gain 2 dB Q 1\n").unwrap();
    let settings=twilight_core::SettingsStore::load_or_default(source.join("settings.json"),source.join("music-cache")).unwrap();
    settings.update(|s| {s.dsp_rack_graph=Some(serde_json::from_value(json!({"version":1,"enabled":true,"nodes":[{"id":"eq","type":"equalizer","params":{"correctionAssetId":original.id,"vst3StatePath":original.path}}]})).unwrap());}).unwrap();
    drop(settings);
    let snapshot=tmp.path().join("backup");backup_server_profile(&source,&snapshot,"0.1.0").unwrap();
    let restored=tmp.path().join("restored");restore_server_profile(&snapshot,&restored,"0.1.0").unwrap();
    let restored_assets=tae::DspAssetLibrary::load(restored.join("dsp-assets")).unwrap();
    let item=&restored_assets.list()[0];assert_eq!(item.id,original.id);
    assert_eq!(fs::canonicalize(&item.path).unwrap(),fs::canonicalize(restored.join("dsp-assets/correctionProfile").join(original.path.file_name().unwrap())).unwrap());
    let backup_settings:Value=serde_json::from_slice(&fs::read(restored.join("settings.json")).unwrap()).unwrap();
    assert_eq!(PathBuf::from(backup_settings["dspRackGraph"]["nodes"][0]["params"]["vst3StatePath"].as_str().unwrap()),item.path);
    let bundle=tmp.path().join("bundle");export_desktop_migration(&source,&bundle,true,&[]).unwrap();
    let archive=fs::read(bundle.join("local/profile.tedsp")).unwrap();
    let parsed=parse_tedsp_archive_bytes(&archive);assert!(parsed.issues.is_empty(),"{:?}",parsed.issues);
    assert_eq!(parsed.manifest.unwrap().assets[0].asset.id,original.id);
    let destination=tmp.path().join("migrated");
    run_migrate(&MigrateOptions {from:bundle,destination:destination.clone(),library_roots:vec![],settings_file:None,dsp_profile:None,impulse_file:None,restore_options:None,asset_roots:vec![],apply:true}).unwrap();
    let migrated=tae::DspAssetLibrary::load(destination.join("dsp-assets")).unwrap();
    assert!(migrated.list().iter().any(|a|a.id==original.id && a.path.is_file() && a.path.starts_with(&destination)));
    let external=tmp.path().join("external.vstpreset");fs::write(&external,b"external").unwrap();
    let copied=tmp.path().join("upgraded");fs::create_dir_all(copied.join("dsp-assets")).unwrap();
    fs::write(copied.join("dsp-assets/assets.json"),serde_json::to_vec(&json!({"version":1,"assets":[
        {"id":"owned","kind":"vst3State","fileName":"state.bin","path":source.join("dsp-assets/state.bin"),"byteSize":1},
        {"id":"external","kind":"vst3Preset","fileName":"external.vstpreset","path":external,"byteSize":8}]})).unwrap()).unwrap();
    twilight_server::rebase_upgraded_settings(&source,&copied).unwrap();
    let rebased=tae::DspAssetLibrary::load(copied.join("dsp-assets")).unwrap();
    assert_eq!(rebased.list()[0].path,copied.join("dsp-assets/state.bin"));assert_eq!(rebased.list()[1].path,external);
}

#[test]
fn canonical_asset_failures_preserve_owner_and_managed_files() {
    let tmp=tempfile::tempdir().unwrap();let root=tmp.path().join("assets");
    let mut assets=tae::DspAssetLibrary::load(&root).unwrap();
    let record=assets.import_bytes(tae::DspAssetKind::Vst3State,"state.bin","State",b"test-state").unwrap();
    fs::create_dir(root.join("assets.json.tmp")).unwrap();
    let mut changed=record.clone();changed.name="Rejected".into();
    assert!(assets.adopt(vec![changed]).is_err());assert_eq!(assets.list(),&[record.clone()]);
    assert!(assets.remove(&record.id,&[],None).is_err());assert_eq!(assets.list(),&[record.clone()]);
    assert!(record.path.is_file());
    assert_eq!(tae::DspAssetLibrary::load(root).unwrap().list(),&[record]);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn headless_restores_a_pinned_legacy_ir_scene_before_playback() {
    let tmp=tempfile::tempdir().unwrap();let root=tmp.path().join("profile");
    initialize_server_profile(&root,&[]).unwrap();fs::create_dir(root.join("dsp-assets")).unwrap();
    let ir=root.join("dsp-assets/existing.wav");write_silent_wav(&ir,0.02);
    let mut bytes=fs::read(&ir).unwrap();bytes[44..48].copy_from_slice(&[255,127,255,127]);fs::write(&ir,&bytes).unwrap();
    fs::write(root.join("dsp-assets/catalog.json"),serde_json::to_vec(&json!({"revision":3,"vst3Enabled":true,"assets":[
        {"id":"preserved-ir","kind":"impulseResponse","name":"Room","fileName":"existing.wav","path":ir,"byteSize":bytes.len()}]})).unwrap()).unwrap();
    let store=twilight_core::SettingsStore::load_or_default(root.join("settings.json"),root.join("music-cache")).unwrap();
    store.update(|s| {
        let scene:tae::DspScene=serde_json::from_value(json!({"id":"saved-room","name":"Saved room","enabled":true,
            "graph":{"version":1,"enabled":true,"nodes":[{"id":"ir","type":"convolver","enabled":true,"params":{"impulseResponseAssetId":"preserved-ir","wet":1.0}}]}})).unwrap();
        s.dsp_scenes=vec![scene.clone()];s.dsp_pinned_scene_id=Some(scene.id);s.dsp_rack_graph=Some(scene.graph);
        s.audio_processing.dsp_enabled=true;s.audio_processing.direct_mode=false;s.audio_processing.convolver_enabled=true;
        s.software_volume=0.;s.watch_library=false;s.music_identification.setup=Some("declined".into());
    }).unwrap();drop(store);
    let mut opts=ServerRuntimeOptions::for_profile(root,false);opts.enable_remote=false;
    let rt=ServerRuntime::start(opts).await.unwrap();
    let native=rt.core().app().playback().native().unwrap();
    assert_eq!(native.dsp.rack_state().scene_id.as_deref(),Some("saved-room"));
    assert_eq!(native.dsp.rack_state().graph.nodes[0].params["impulseResponseAssetId"],"preserved-ir");
    assert_eq!(rt.core().app().playback().dsp_assets_list()[0].path,ir);
    let (confirmed,status)=native.dsp.confirmed_rack().unwrap();
    assert_eq!(confirmed.scene_id.as_deref(),Some("saved-room"));assert!(status.revision>0);
    assert_eq!(PathBuf::from(confirmed.graph.nodes[0].params["impulseResponsePath"].as_str().unwrap()),ir);
    rt.stop(false).await.unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn failed_admin_stop_keeps_control_channel_and_can_be_retried() {
    let tmp=tempfile::tempdir().unwrap();let root=tmp.path().join("profile");
    initialize_server_profile(&root,&[]).unwrap();
    let mut opts=ServerRuntimeOptions::for_profile(root.clone(),false);opts.enable_remote=false;
    let rt=ServerRuntime::start(opts).await.unwrap();
    let signal=Arc::new(Notify::new());let mut admin=ServerAdminHandle::start(rt.clone(),&root,signal.clone()).await.unwrap();
    let settings=root.join("settings.json");let saved=fs::read(&settings).unwrap();
    fs::remove_file(&settings).unwrap();fs::create_dir(&settings).unwrap();
    let result=request_server_admin(&root,AdminRequest::Stop{force:false}).await;
    assert!(result.is_err());assert!(root.join(SERVER_RUN_FILE).is_file());assert!(root.join(SERVER_LOCK_FILE).is_file());
    assert!(tokio::time::timeout(Duration::from_millis(50),signal.notified()).await.is_err());
    fs::remove_dir(&settings).unwrap();fs::write(&settings,saved).unwrap();
    let stopped=request_server_admin(&root,AdminRequest::Stop{force:false}).await.unwrap();assert_eq!(stopped["phase"],"stopped");
    admin.close().await;assert!(!root.join(SERVER_RUN_FILE).exists());assert!(!root.join(SERVER_LOCK_FILE).exists());
}
