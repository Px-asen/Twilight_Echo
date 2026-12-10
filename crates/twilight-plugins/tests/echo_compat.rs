//! Exercise the installable GPUI Echo port in a real, isolated QuickJS worker.
//! No model endpoint, user profile or audio device is contacted.
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use twilight_plugins::{
    ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway},
    proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode},
    runtime::{
        host_api::async_trait_shim::{BoxFuture, HostServices},
        manager::{PluginIsolationMode, PluginManager, PluginManagerConfig},
    },
};
const ID: &str = "com.twilightecho.compat.echo";
#[derive(Default)]
struct Library {
    reads: AtomicUsize,
    writes: AtomicUsize,
}
impl HostServices for Library {
    fn app_settings_update(&self, patch: Value) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move { Ok(patch) })
    }
    fn library_get_tracks(
        &self,
        query: Option<Value>,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            let q = query.unwrap_or(Value::Null);
            let tracks = vec![
                json!({"id":"local:a","title":"June","artist":"Bay Trio","album":"Tides","genre":"Jazz","format":"FLAC","sampleRate":96000,"bitDepth":24,"bpm":112,"duration":178}),
                json!({"id":"local:b","title":"June","artist":"Bay Trio","album":"Tides","genre":"","format":"MP3","sampleRate":44100,"bpm":0,"duration":177}),
            ];
            let start = q["offset"].as_u64().unwrap_or(0) as usize;
            let limit = q["limit"].as_u64().unwrap_or(100) as usize;
            // Production GPUI exposes the hydrated page as an array, unlike Electron.
            Ok(json!(
                tracks
                    .into_iter()
                    .skip(start)
                    .take(limit)
                    .collect::<Vec<_>>()
            ))
        })
    }
}
fn manager(root: &Path, host: Arc<Library>) -> PluginManager {
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let gateway = PureRustNcmGateway::new(http.clone(), NcmGatewayConfig::default());
    PluginManager::new(
        PluginManagerConfig {
            plugins_dir: root.join("plugins"),
            bundled_plugins_dir: None,
            data_root: root.join("data"),
            state_file: root.join("states.json"),
            host_version: "2.0.3".into(),
            allow_loopback_http: false,
            idle_hibernate_ms: 60_000,
            official_ncm_login_available: false,
        },
        http,
        gateway,
        Some(host),
    )
    .with_isolation_mode(PluginIsolationMode::StrictWorker)
}
async fn ask(m: &PluginManager, r: Value) -> Value {
    let label = r["type"].as_str().unwrap_or("request");
    m.invoke_experience_request(ID, &r)
        .await
        .unwrap_or_else(|e| panic!("{label}: {e}"))
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn echo_compat_activates_persists_and_scans_without_node_or_model() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let host = Arc::new(Library::default());
    let m = manager(root, host.clone());
    m.discover_plugins().await.unwrap();
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins/compat/echo-assistant");
    let installed = m.install_dev_directory(&source, true).await.unwrap();
    assert_eq!(installed.id, ID);
    m.ensure_plugin_active(ID).await.unwrap();
    let diag = m.worker_diagnostics(Some(ID)).await.remove(0);
    assert!(diag.alive && diag.isolation_mode == "subprocess");
    let first = diag.pid.unwrap();
    let buttons = m.list_ui_contributions().await;
    assert!(
        buttons.iter().any(|c| c.plugin_id == ID
            && c.id == "echo-assistant-titlebar"
            && c.experience_id.as_deref() == Some("chat")),
        "title bar entry did not carry its experience: {buttons:?}"
    );
    let s = ask(&m, json!({"type":"state"})).await;
    assert_eq!(s["ready"], true);
    assert_eq!(s["profiles"], json!([]));
    assert_eq!(s["sessions"], json!([]));
    assert_eq!(s["usage"]["calls"], 0);
    let prompt = s["promptDefaults"]["presets"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let created = ask(&m, json!({"type":"session.new"})).await;
    let id = created["session"]["id"].as_str().unwrap().to_owned();
    assert_eq!(created["session"]["title"], "新对话");
    assert!(
        m.invoke_experience_request(
            ID,
            &json!({"type":"chat.send","sessionId":id,"text":"hello"})
        )
        .await
        .unwrap_err()
        .to_string()
        .contains("尚未配置")
    );
    let edited = ask(
        &m,
        json!({"type":"session.prompt.set","sessionId":id,"presetId":prompt}),
    )
    .await;
    assert_eq!(edited["session"]["prompt"]["presetId"], prompt);
    let saved=ask(&m,json!({"type":"profile.save","profile":{"id":"offline","protocol":"openai-chat","baseUrl":"https://echo-fixture.invalid/v1","model":"fixture-model","apiKey":"fixture-secret-only"}})).await;
    assert_eq!(saved["activeProfileId"], "offline");
    assert!(!saved.to_string().contains("fixture-secret-only"));
    // A host with the normal release policy must reject plain HTTP before
    // sending model credentials or even opening the loopback socket.
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = format!("http://{}/v1", listener.local_addr().unwrap());
    let denied=m.invoke_experience_request(ID,&json!({"type":"models.list","protocol":"openai-chat","baseUrl":addr,"apiKey":"not-a-real-key"})).await.unwrap_err().to_string();
    assert!(
        denied.to_lowercase().contains("http")
            && (denied.contains("block") || denied.contains("disabled")),
        "unexpected transport error: {denied}"
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(listener);
    let mut results = Vec::new();
    for (kind, title) in [
        ("quality", "检查我的曲库质量"),
        ("duplicates", "查找曲库中的疑似重复"),
    ] {
        let start = ask(&m, json!({"type":"workflow.start","kind":kind})).await;
        let sid = start["sessionId"].as_str().unwrap();
        assert_eq!(start["title"], title);
        let settled = tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let read = ask(&m, json!({"type":"session.load","id":sid})).await;
                if read["run"]["phase"] == "error" {
                    panic!("workflow {kind}: {}", read["run"]["error"])
                }
                if read["session"]["messages"].as_array().unwrap().len() > 1 {
                    break read;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("workflow did not finish");
        let result = &settled["session"]["messages"][1]["report"]["result"];
        assert_eq!(result["complete"], true);
        assert_eq!(result["scanned"], 2, "{kind}: {settled}");
        assert_eq!(result["libraryTotal"], 2);
        if kind == "quality" {
            assert_eq!(result["missingGenre"], 1);
            assert_eq!(result["lossless"], 1);
        } else {
            assert_eq!(result["totalGroups"], 1);
        }
        results.push((kind, sid.to_owned()));
    }
    m.shutdown_all().await;
    drop(m);
    let m = manager(root, host);
    m.discover_plugins().await.unwrap();
    m.ensure_plugin_active(ID).await.unwrap();
    let second = m.worker_diagnostics(Some(ID)).await.remove(0);
    assert!(second.alive);
    assert_ne!(second.pid, Some(first));
    let cold = ask(&m, json!({"type":"state"})).await;
    assert_eq!(cold["sessions"].as_array().unwrap().len(), 3);
    assert_eq!(cold["activeProfileId"], "offline");
    let loaded = ask(&m, json!({"type":"session.load","id":id})).await;
    assert_eq!(loaded["session"]["prompt"]["presetId"], prompt);
    let deleted = ask(&m, json!({"type":"session.delete","id":id})).await;
    assert_eq!(deleted["sessions"].as_array().unwrap().len(), 2);
    let receipt = json!({"installed":ID, "workerPids":[first,second.pid.unwrap()],"coldSessions":3,"afterDelete":2,"workflows":results,"privatePromptRestored":true,"maskedProfileRestored":!cold.to_string().contains("fixture-secret-only")});
    println!("{receipt}");
    if let Some(out) = std::env::var_os("TWILIGHT_ECHO_COMPAT_RECEIPT") {
        std::fs::write(out, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    }
    m.shutdown_all().await;
}

async fn await_phase(m: &PluginManager, session: &str, target: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            let s = ask(m, json!({"type":"session.load","id":session})).await;
            if s["run"]["phase"] == target {
                return s;
            }
            if s["run"]["phase"] == "error" && target != "error" {
                panic!("{}: {}", target, s["run"]["error"]);
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("session {session} never reached {target}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn echo_quickjs_model_bytes_cancellation_and_confirmation() {
    let tmp = tempfile::tempdir().unwrap();
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins/compat/echo-assistant");
    let dir = tmp.path().join("fixture-plugin");
    std::fs::create_dir_all(dir.join("agent")).unwrap();
    for n in ["gateway.mjs", "LICENSE", "NOTICE", "icon.png"] {
        std::fs::copy(src.join(n), dir.join(n)).unwrap();
    }
    for e in std::fs::read_dir(src.join("agent")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dir.join("agent").join(e.file_name())).unwrap();
    }
    let mut manifest: Value =
        serde_json::from_slice(&std::fs::read(src.join("plugin.json")).unwrap()).unwrap();
    manifest["main"] = json!("offline-fixture.mjs");
    manifest["runtimeFiles"]
        .as_array_mut()
        .unwrap()
        .push(json!("gateway.mjs"));
    std::fs::write(
        dir.join("plugin.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("offline-fixture.mjs"),
        include_str!("fixtures/echo_model_replies.mjs"),
    )
    .unwrap();
    let host = Arc::new(Library::default());
    let m = manager(tmp.path(), host.clone());
    m.discover_plugins().await.unwrap();
    m.install_dev_directory(&dir, true).await.unwrap();
    m.ensure_plugin_active(ID).await.unwrap();
    let url = "https://model-fixture.invalid/v1";
    let mut rpc = Vec::new();
    for (protocol, answer) in [
        ("openai-chat", "夜航 🎵"),
        ("openai-responses", "回应 🎵"),
        ("anthropic", "声波 🎵"),
    ] {
        ask(&m,json!({"type":"profile.save","profile":{"id":protocol,"protocol":protocol,"model":"fixture","baseUrl":url,"apiKey":"local-test"}})).await;
        ask(&m, json!({"type":"profile.activate","id":protocol})).await;
        let data = ask(&m, json!({"type":"chat.send","text":"离线模型回执"})).await;
        let state = await_phase(&m, data["sessionId"].as_str().unwrap(), "done").await;
        assert_eq!(
            state["session"]["messages"][1]["content"][0]["text"],
            answer
        );
        rpc.push(protocol);
    }
    let usage = ask(&m, json!({"type":"usage.summary"})).await;
    assert_eq!(usage["calls"], 3);
    assert_eq!(usage["inputTokens"], 21);
    assert_eq!(usage["outputTokens"], 9);
    let models=ask(&m,json!({"type":"models.list","profileId":"openai-chat","protocol":"openai-chat","baseUrl":url})).await;
    assert!(models["models"].to_string().contains("chat-fixture"));
    for (model, goal) in [
        ("wait-fixture", "generating"),
        ("tool-fixture", "confirming"),
    ] {
        ask(&m,json!({"type":"profile.save","profile":{"id":"special","protocol":"openai-chat","model":model,"baseUrl":url,"apiKey":"fixture"}})).await;
        ask(&m, json!({"type":"profile.activate","id":"special"})).await;
        let data = ask(&m, json!({"type":"chat.send","text":"请处理"})).await;
        let id = data["sessionId"].as_str().unwrap();
        let active = await_phase(&m, id, goal).await;
        if goal == "generating" {
            let c = ask(
                &m,
                json!({"type":"chat.cancel","sessionId":id,"runId":active["run"]["id"]}),
            )
            .await;
            assert_eq!(c["cancelled"], true);
            assert_eq!(
                await_phase(&m, id, "cancelled").await["run"]["hadWrites"],
                false
            );
        } else {
            let cid = &active["run"]["cards"][0]["card"]["id"];
            assert!(cid.is_string());
            let c = ask(
                &m,
                json!({"type":"chat.confirm","cardId":cid,"approved":false}),
            )
            .await;
            assert_eq!(c["resolved"], true);
            let state = await_phase(&m, id, "done").await;
            assert_eq!(state["run"]["hadWrites"], false);
            assert_eq!(state["run"]["cards"][0]["approved"], false);
            assert_eq!(host.writes.load(Ordering::Relaxed), 0);
        }
    }
    println!(
        "QuickJS synthetic response bytes, real RPC/AbortSignal/tools: {rpc:?}, usage {usage}"
    );
    if let Some(out) = std::env::var_os("TWILIGHT_ECHO_COMPAT_RECEIPT") {
        std::fs::write(PathBuf::from(out).with_file_name("offline-model-contract.json"),serde_json::to_vec_pretty(&json!({"worker":"strict","transport":"in-process fixed response bytes; no socket","protocols":rpc,"modelList":models,"cancelledWhileWaiting":true,"declinedToolWrote":false,"usage":usage})).unwrap()).unwrap();
    }
    m.shutdown_all().await;
}
