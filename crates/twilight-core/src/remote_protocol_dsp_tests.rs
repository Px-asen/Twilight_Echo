use super::*;
use std::io::Write;

#[cfg(feature = "visual-tests")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_native_dsp_scene_creation_and_apply_use_default_worker_stacks() {
    let (_dir, rt) = super::super::tests::fixture();
    let app = rt.app.clone();
    tokio::task::spawn_blocking(move || {
        app.update_settings(|s| {
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
            s.smtc_enabled = false;
            s.software_volume = 0.;
            s.audio_processing.direct_mode = false;
        })
        .unwrap();
        app.attach_native_engine(std::sync::Arc::new(tae::Engine::new().unwrap()))
            .unwrap();
        app.playback()
            .apply_output_config(tae::OutputConfig {
                output: tae::OutputBackend::from_wire("bridge-pcm"),
                device_id: "48000/2".into(),
                ..Default::default()
            })
            .unwrap();
    })
    .await
    .unwrap();
    let mut client = crate::remote_acceptance::Client::connect(&rt)
        .await
        .unwrap();
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await
        .unwrap();
    client.command("zones.dsp.library.edit", json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"createScene","name":"TLS native room"}})).await.unwrap();
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await
        .unwrap();
    let scene = page["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "TLS native room")
        .unwrap()["id"]
        .clone();
    let upload = client
        .upload(
            "zones.dsp",
            Some("local"),
            Some("correctionProfile"),
            "tls.apo",
            b"Preamp: -4 dB\nFilter: ON PK Fc 1000 Hz Gain 2 dB Q 1\n",
        )
        .await
        .unwrap();
    let asset = client
        .command(
            "zones.dsp.upload.commit",
            json!({"zoneId":"local","uploadId":upload,"revision":page["revision"]}),
        )
        .await
        .unwrap();
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await
        .unwrap();
    client.command("zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"bindCorrection","sceneId":scene,"assetId":asset["id"]}})).await.unwrap();
    let page = client
        .query("zones.dsp.library", json!({"zoneId":"local"}))
        .await
        .unwrap();
    client.command("zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"applyScene","sceneId":scene,"confirmDsdPcmFallback":false}})).await.unwrap();
    let state = client.query("audio.dsp", json!({})).await.unwrap();
    assert_eq!(state["activeSceneId"], scene);
    assert_eq!(state["processing"]["eqPreamp"], -4.);
    let rack = rt
        .app
        .playback()
        .native()
        .unwrap()
        .dsp
        .confirmed_rack()
        .unwrap()
        .0;
    assert_eq!(rack.scene_id.as_deref(), scene.as_str());
    assert_eq!(rack.processing.eq_preamp, -4.);
    rt.shutdown_async().await.unwrap();
}

async fn call(rt: &TwilightRuntime, owner: &str, name: &str, payload: Value) -> Value {
    let epoch = rt.remote_rpc.lock().epoch.clone();
    rt.handle_remote_protocol(
        super::super::tests::request(
            &epoch,
            if QUERIES.contains(&name) {
                "query"
            } else {
                "command"
            },
            name,
            payload,
            &uuid::Uuid::new_v4().to_string(),
        ),
        Some(owner),
        true,
    )
    .await
}
async fn ok(rt: &TwilightRuntime, name: &str, payload: Value) -> Value {
    let r = call(rt, "phone", name, payload).await;
    assert_eq!(r["ok"], true, "{r}");
    if QUERIES.contains(&name) {
        r["value"].clone()
    } else {
        r["value"]["result"].clone()
    }
}
async fn view(rt: &TwilightRuntime, zone: &str) -> Value {
    ok(rt, "zones.dsp.library", json!({"zoneId":zone})).await
}
async fn upload(rt: &TwilightRuntime, zone: &str, kind: &str, file: &str, bytes: &[u8]) -> Value {
    let r = ok(
        rt,
        "zones.dsp.upload.begin",
        json!({"zoneId":zone,"kind":kind,"fileName":file,"byteSize":bytes.len()}),
    )
    .await;
    let id = r["uploadId"].clone();
    let wrong = call(
        rt,
        "other",
        "zones.dsp.upload.chunk",
        json!({"zoneId":zone,"uploadId":id,"offset":0,"data":STANDARD.encode(bytes)}),
    )
    .await;
    assert_eq!(wrong["error"]["code"], "NOT_FOUND");
    ok(
        rt,
        "zones.dsp.upload.chunk",
        json!({"zoneId":zone,"uploadId":id,"offset":0,"data":STANDARD.encode(bytes)}),
    )
    .await;
    id
}
#[tokio::test]
async fn real_zone_assets_scenes_profile_round_trip_and_revisions() {
    let (_dir, rt) = super::super::tests::fixture();
    let zone = rt.create_zone("Other room", None).await.unwrap().zone_id;
    let first = view(&rt, "local").await;
    let id = upload(
        &rt,
        "local",
        "correctionProfile",
        "room.apo",
        b"Preamp: -4 dB\nFilter: ON PK Fc 1000 Hz Gain 2 dB Q 1\n",
    )
    .await;
    let asset = ok(
        &rt,
        "zones.dsp.upload.commit",
        json!({"zoneId":"local","uploadId":id,"revision":first["revision"]}),
    )
    .await;
    assert!(
        asset["id"]
            .as_str()
            .unwrap()
            .starts_with("correctionProfile:")
    );
    assert_eq!(
        asset["id"]
            .as_str()
            .unwrap()
            .split(':')
            .nth(1)
            .unwrap()
            .len(),
        64
    );
    assert!(asset.get("path").is_none());
    assert_eq!(view(&rt, &zone).await["assets"]["total"], 0);
    let stale=call(&rt,"phone","zones.dsp.library.edit",json!({"zoneId":"local","revision":first["revision"],"edit":{"kind":"createScene","name":"Stale"}})).await;
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let library = view(&rt, "local").await;
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","revision":library["revision"],"edit":{"kind":"createScene","name":"Room"}})).await;
    let library = view(&rt, "local").await;
    let scene = library["scenes"][0]["id"].clone();
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","revision":library["revision"],"edit":{"kind":"bindCorrection","sceneId":scene,"assetId":asset["id"]}})).await;
    let library = view(&rt, "local").await;
    assert_eq!(library["scenes"][0]["nodes"][0]["assetId"], asset["id"]);
    let blocked=call(&rt,"phone","zones.dsp.library.edit",json!({"zoneId":"local","revision":library["revision"],"edit":{"kind":"removeAsset","id":asset["id"]}})).await;
    assert_eq!(blocked["ok"], false);
    let export = ok(
        &rt,
        "zones.dsp.profile.export",
        json!({"zoneId":"local","revision":library["revision"],"name":"Room"}),
    )
    .await;
    let wrong = call(
        &rt,
        "other",
        "zones.dsp.profile.chunk",
        json!({"zoneId":"local","downloadId":export["downloadId"],"offset":0}),
    )
    .await;
    assert_eq!(wrong["error"]["code"], "NOT_FOUND");
    let chunk = ok(
        &rt,
        "zones.dsp.profile.chunk",
        json!({"zoneId":"local","downloadId":export["downloadId"],"offset":0}),
    )
    .await;
    let bytes = STANDARD.decode(chunk["data"].as_str().unwrap()).unwrap();
    assert_eq!(bytes.len() as u64, export["byteSize"].as_u64().unwrap());
    let imported = upload(&rt, &zone, "profile", "room.tedsp", &bytes).await;
    let z = view(&rt, &zone).await;
    let preview = ok(
        &rt,
        "zones.dsp.profile.preview",
        json!({"zoneId":zone,"revision":z["revision"],"uploadId":imported}),
    )
    .await;
    assert_eq!(preview["issues"], json!([]));
    assert_eq!(preview["assetCount"], 1);
    assert_eq!(view(&rt, &zone).await["assets"]["total"], 0);
    let imported_result=ok(&rt,"zones.dsp.profile.import",json!({"zoneId":zone,"revision":z["revision"],"uploadId":imported,"previewId":preview["previewId"]})).await;
    assert_eq!(imported_result["sceneIds"].as_array().unwrap().len(), 1);
    let z = view(&rt, &zone).await;
    assert_eq!(z["assets"]["total"], 1);
    assert_eq!(z["scenes"].as_array().unwrap().len(), 1);
    let native = rt.zone_dsp_snapshot(&zone).unwrap();
    assert!(!native.scenes[0].is_enabled());
    assert!(native.active_scene_id.is_none());
    assert_ne!(native.scenes[0].id, scene.as_str().unwrap());
    let ids = assets(&rt, &zone).unwrap();
    assert_eq!(
        native.scenes[0].graph.nodes[0].params["correctionAssetId"],
        ids[0].id
    );
    ok(
        &rt,
        "zones.dsp.profile.release",
        json!({"zoneId":"local","downloadId":export["downloadId"]}),
    )
    .await;
    assert_eq!(
        call(
            &rt,
            "phone",
            "zones.dsp.profile.chunk",
            json!({"zoneId":"local","downloadId":export["downloadId"],"offset":0})
        )
        .await["error"]["code"],
        "NOT_FOUND"
    );
    rt.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn failed_profile_save_rolls_back_new_assets_and_preserves_the_existing_rack() {
    let (_dir, rt) = super::super::tests::fixture();
    rt.app.update_settings(|s| s.watch_library = false).unwrap();
    let source = rt
        .create_zone("Profile source", None)
        .await
        .unwrap()
        .zone_id;
    let page = view(&rt, &source).await;
    let upload_id = upload(
        &rt,
        &source,
        "correctionProfile",
        "new.apo",
        b"Preamp: -3 dB\nFilter: ON PK Fc 1200 Hz Gain 1 dB Q 1\n",
    )
    .await;
    let asset = ok(
        &rt,
        "zones.dsp.upload.commit",
        json!({"zoneId":source,"revision":page["revision"],"uploadId":upload_id}),
    )
    .await;
    let page = view(&rt, &source).await;
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":source,"revision":page["revision"],"edit":{"kind":"createScene","name":"Profile"}})).await;
    let page = view(&rt, &source).await;
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":source,"revision":page["revision"],"edit":{"kind":"bindCorrection","sceneId":page["scenes"][0]["id"],"assetId":asset["id"]}})).await;
    let page = view(&rt, &source).await;
    let export = ok(
        &rt,
        "zones.dsp.profile.export",
        json!({"zoneId":source,"revision":page["revision"],"name":"Profile"}),
    )
    .await;
    let chunk = ok(
        &rt,
        "zones.dsp.profile.chunk",
        json!({"zoneId":source,"downloadId":export["downloadId"],"offset":0}),
    )
    .await;
    let uploaded = upload(
        &rt,
        "local",
        "profile",
        "profile.tedsp",
        &STANDARD.decode(chunk["data"].as_str().unwrap()).unwrap(),
    )
    .await;
    let before = rt.zone_dsp_snapshot("local").unwrap();
    let page = view(&rt, "local").await;
    let preview = ok(
        &rt,
        "zones.dsp.profile.preview",
        json!({"zoneId":"local","revision":page["revision"],"uploadId":uploaded}),
    )
    .await;
    assert_eq!(preview["issues"], json!([]));
    assert_eq!(preview["assetCount"], 1);
    let settings = rt.app.paths().settings_path.clone();
    let backup = settings.with_extension("test-backup");
    std::fs::rename(&settings, &backup).unwrap();
    std::fs::create_dir(&settings).unwrap();
    let failed=call(&rt,"phone","zones.dsp.profile.import",json!({"zoneId":"local","revision":page["revision"],"uploadId":uploaded,"previewId":preview["previewId"]})).await;
    std::fs::remove_dir(&settings).unwrap();
    std::fs::rename(&backup, &settings).unwrap();
    assert_eq!(failed["ok"], false);
    assert_eq!(rt.zone_dsp_snapshot("local").unwrap(), before);
    assert!(rt.app.playback().dsp_assets_list().is_empty());
    assert_eq!(assets(&rt, &source).unwrap().len(), 1);
    rt.shutdown_async().await.unwrap();
}
#[tokio::test]
async fn rejected_profile_cannot_import_external_host_paths() {
    let (_dir, rt) = super::super::tests::fixture();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file(
        "manifest.json",
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
    )
    .unwrap();
    write!(zip,"{}",json!({"kind":"twilight-echo-dsp-profile","schemaVersion":1,"profile":{"schemaVersion":1,"id":"bad","name":"Bad","createdAt":"0","updatedAt":"0","scenes":[{"id":"x","name":"X","graph":{"version":1,"enabled":true,"nodes":[{"id":"ir","type":"convolver","params":{"impulseResponsePath":"C:/private.wav"}}]}}],"assetIds":[]},"assets":[]})).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let upload = upload(&rt, "local", "profile", "bad.tedsp", &bytes).await;
    let v = view(&rt, "local").await;
    let r = call(
        &rt,
        "phone",
        "zones.dsp.profile.preview",
        json!({"zoneId":"local","revision":v["revision"],"uploadId":upload}),
    )
    .await;
    assert_eq!(r["error"]["code"], "INVALID_REQUEST");
    assert!(rt.app.playback().dsp_assets_list().is_empty());
    rt.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn native_scene_acknowledgement_and_failed_save_restore_the_prior_rack() {
    let dir = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(tae::Engine::new().unwrap());
    engine
        .set_output_backend(&tae::OutputBackend::from_wire("bridge-pcm"))
        .unwrap();
    let mut config = crate::TwilightRuntimeConfig::isolated(dir.path(), Some(engine));
    config.auto_activate_bundled_providers = false;
    config.bundled_plugins_dir = Some(dir.path().join("empty"));
    let rt = TwilightRuntime::new(config).unwrap();
    let page = view(&rt, "local").await;
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"createScene","name":"Native room"}})).await;
    let page = view(&rt, "local").await;
    let scene = page["scenes"][0]["id"].clone();
    let id = upload(
        &rt,
        "local",
        "correctionProfile",
        "native.apo",
        b"Preamp: -7 dB\nFilter: ON PK Fc 800 Hz Gain 3 dB Q 1.2\n",
    )
    .await;
    let asset = ok(
        &rt,
        "zones.dsp.upload.commit",
        json!({"zoneId":"local","uploadId":id,"revision":page["revision"]}),
    )
    .await;
    let page = view(&rt, "local").await;
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"bindCorrection","sceneId":scene,"assetId":asset["id"]}})).await;
    let page = view(&rt, "local").await;
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"applyScene","sceneId":scene,"confirmDsdPcmFallback":false}})).await;
    let native = rt.app.playback().native().unwrap();
    let before = native.dsp.confirmed_rack().unwrap().0;
    assert_eq!(before.scene_id.as_deref(), scene.as_str());
    assert_eq!(before.processing.eq_preamp, -7.);
    assert!(before.processing.eq_enabled);
    assert_eq!(before.processing.eq_bands.len(), 1);
    let public = ok(&rt, "audio.dsp", json!({})).await;
    assert_eq!(public["processing"]["eqPreamp"], -7.);
    assert!(public["processing"].get("convolverIrPath").is_none());
    let invalid=call(&rt,"phone","audio.dsp.edit",json!({"revision":public["revision"],"edit":{"kind":"processing","settings":{"convolverIrPath":"C:/private.wav"}}})).await;
    assert_eq!(invalid["error"]["code"], "INVALID_REQUEST");
    ok(&rt,"audio.dsp.edit",json!({"revision":public["revision"],"edit":{"kind":"processing","settings":{"eqPreamp":-6.}}})).await;
    let status = ok(&rt, "audio.dsp.status", json!({})).await;
    assert_eq!(status["activeSceneId"], scene);
    assert!(status.get("applyError").is_none());
    let before = native.dsp.confirmed_rack().unwrap().0;
    assert_eq!(before.processing.eq_preamp, -6.);
    let page = view(&rt, "local").await;
    let settings = rt.app.paths().settings_path.clone();
    let backup = settings.with_extension("test-backup");
    std::fs::rename(&settings, &backup).unwrap();
    std::fs::create_dir(&settings).unwrap();
    let failed=call(&rt,"phone","zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"createScene","name":"Must roll back"}})).await;
    std::fs::remove_dir(&settings).unwrap();
    std::fs::rename(&backup, &settings).unwrap();
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(native.dsp.confirmed_rack().unwrap().0, before);
    assert_eq!(rt.app.settings().snapshot().dsp_scenes.len(), 1);
    rt.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn vst3_parameter_values_and_nested_state_assets_survive_profile_export() {
    let dir = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(tae::Engine::new().unwrap());
    engine
        .set_output_backend(&tae::OutputBackend::from_wire("bridge-pcm"))
        .unwrap();
    let mut config = crate::TwilightRuntimeConfig::isolated(dir.path(), Some(engine));
    config.auto_activate_bundled_providers = false;
    config.bundled_plugins_dir = Some(dir.path().join("empty"));
    let rt = TwilightRuntime::new(config).unwrap();
    let module = dir.path().join("fixture.vst3");
    std::fs::write(&module, b"catalog test only").unwrap();
    let entry:tae::Vst3PluginEntry=serde_json::from_value(json!({"classId":"FixtureClass","name":"Fixture","modulePath":module,"sha256":"a".repeat(64),"parameters":[{"id":1,"title":"Steps","shortTitle":"Steps","units":"","defaultNormalizedValue":0.5,"stepCount":4,"flags":1},{"id":2,"title":"Read only","shortTitle":"RO","units":"","defaultNormalizedValue":0.2,"stepCount":0,"flags":2}]})).unwrap();
    let catalog = json!(catalog_id(&entry));
    let mut duplicate = entry.clone();
    duplicate.module_path = dir.path().join("other-version.vst3");
    duplicate.name = "Different module".into();
    duplicate.parameters[0].step_count = 10;
    rt.app
        .playback()
        .native()
        .unwrap()
        .vst3
        .register_entry(duplicate);
    rt.app
        .playback()
        .native()
        .unwrap()
        .vst3
        .register_entry(entry);
    let page = view(&rt, "local").await;
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"createScene","name":"Preset"}})).await;
    let page = view(&rt, "local").await;
    let scene = page["scenes"][0]["id"].clone();
    let state_upload = upload(
        &rt,
        "local",
        "vst3State",
        "saved.vststate",
        b"saved parameter state",
    )
    .await;
    let asset = ok(
        &rt,
        "zones.dsp.upload.commit",
        json!({"zoneId":"local","revision":page["revision"],"uploadId":state_upload}),
    )
    .await;
    let page = view(&rt, "local").await;
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"addVst3","sceneId":scene,"catalogId":catalog,"stateAssetId":asset["id"]}})).await;
    let page = view(&rt, "local").await;
    let node = page["scenes"][0]["nodes"][0]["id"].clone();
    assert_eq!(page["scenes"][0]["nodes"][0]["catalogId"], catalog);
    let params = ok(
        &rt,
        "zones.dsp.parameters",
        json!({"zoneId":"local","revision":page["revision"],"sceneId":scene,"nodeId":node}),
    )
    .await;
    assert_eq!(params["items"][0]["value"], Value::Null);
    assert_eq!(params["items"][0]["overridden"], false);
    let rejected=call(&rt,"phone","zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"parameter","sceneId":scene,"nodeId":node,"parameterId":2,"value":0.7}})).await;
    assert_eq!(rejected["error"]["code"], "INVALID_REQUEST");
    ok(&rt,"zones.dsp.library.edit",json!({"zoneId":"local","revision":page["revision"],"edit":{"kind":"parameter","sceneId":scene,"nodeId":node,"parameterId":1,"value":0.6}})).await;
    let page = view(&rt, "local").await;
    let params = ok(
        &rt,
        "zones.dsp.parameters",
        json!({"zoneId":"local","revision":page["revision"],"sceneId":scene,"nodeId":node}),
    )
    .await;
    assert_eq!(params["items"][0]["value"], 0.5);
    let export = ok(
        &rt,
        "zones.dsp.profile.export",
        json!({"zoneId":"local","revision":page["revision"],"name":"Preset"}),
    )
    .await;
    let chunk = ok(
        &rt,
        "zones.dsp.profile.chunk",
        json!({"zoneId":"local","downloadId":export["downloadId"],"offset":0}),
    )
    .await;
    let bytes = STANDARD.decode(chunk["data"].as_str().unwrap()).unwrap();
    let uploaded = upload(&rt, "local", "profile", "preset.tedsp", &bytes).await;
    let preview = ok(
        &rt,
        "zones.dsp.profile.preview",
        json!({"zoneId":"local","revision":page["revision"],"uploadId":uploaded}),
    )
    .await;
    assert_eq!(preview["assetCount"], 1);
    assert_eq!(preview["issues"], json!([]));
    ok(&rt,"zones.dsp.profile.import",json!({"zoneId":"local","revision":page["revision"],"uploadId":uploaded,"previewId":preview["previewId"]})).await;
    let saved = rt.app.settings().snapshot();
    let n = &saved.dsp_scenes[1].graph.nodes[0];
    assert_eq!(n.params["parameters"]["1"], 0.5);
    let assets = rt.app.playback().dsp_assets_list();
    assert_eq!(n.extra["vst3"]["stateAssetId"], assets[0].id);
    assert_eq!(n.params["vst3StatePath"], json!(assets[0].path));
    rt.shutdown_async().await.unwrap();
}
