use super::*;
use crate::ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway};
use crate::proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};
use crate::runtime::{
    host_api::async_trait_shim::{BoxFuture, HostServices},
    manager::{PluginIsolationMode, PluginManager, PluginManagerConfig},
};
use reqwest::ResponseBuilderExt;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Monitor(Option<oneshot::Sender<()>>);
impl Drop for Monitor {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}
type StreamIn = mpsc::UnboundedSender<Result<Bytes, std::io::Error>>;
fn fixture(
    http: &ProxyAwareHttpClient,
    path: &str,
) -> (StreamIn, Arc<AtomicUsize>, oneshot::Receiver<()>) {
    let (tx, mut rx) = mpsc::unbounded_channel::<Result<Bytes, std::io::Error>>();
    let (last, drop_rx) = oneshot::channel();
    let count = Arc::new(AtomicUsize::new(0));
    let polls = count.clone();
    let monitor = Monitor(Some(last));
    let body = futures::stream::poll_fn(move |cx| {
        let _ = &monitor;
        polls.fetch_add(1, Ordering::Relaxed);
        rx.poll_recv(cx)
    });
    let r = http::Response::builder().url(
        format!("https://stream-test.invalid{path}")
            .parse()
            .unwrap(),
    );
    http.fixture_stream(
        path,
        r.body(reqwest::Body::wrap_stream(body)).unwrap().into(),
    );
    (tx, count, drop_rx)
}
async fn ask(m: &PluginManager, id: &str, action: &str) -> Value {
    m.invoke_experience_request(id, &json!({"action":action}))
        .await
        .unwrap_or_else(|e| panic!("{action}: {e}"))
}
async fn dropped(drop_rx: oneshot::Receiver<()>) {
    tokio::time::timeout(Duration::from_secs(2), drop_rx)
        .await
        .expect("socket not released")
        .unwrap();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fetch_stream_strict_worker_delivers_headers_and_utf8_before_tail_then_releases() {
    const ID: &str = "com.example.local-stream-check";
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let pkg = root.join("source");
    std::fs::create_dir(&pkg).unwrap();
    std::fs::write(pkg.join("plugin.json"),json!({"id":ID,"name":"Offline stream fixture","version":"1.0.0","description":"Test native body reads","author":"Test","type":["ui"],"apiVersion":4,"license":"MIT","engines":{"twilightEcho":">=0.1.0"},"permissions":["network","ui:inject"],"main":"entry.mjs","contributes":{"experiences":[{"id":"test","name":"test","launch":"panel","bridgeVersion":2,"uiSchema":{"version":1,"root":{"kind":"text","value":"test"}}}]}}).to_string()).unwrap();
    std::fs::write(
        pkg.join("entry.mjs"),
        include_bytes!("../../tests/fixtures/echo_stream_reader.mjs"),
    )
    .unwrap();
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let (s, polled, gone) = fixture(&http, "/split");
    let (j, _, _) = fixture(&http, "/json");
    let (_a, _, aborted) = fixture(&http, "/abort");
    let (_c, _, cancelled) = fixture(&http, "/cancel");
    let (sibling, _, clones_released) = fixture(&http, "/clone-cancel");
    let (_l, _, left_open) = fixture(&http, "/leaked");
    // reqwest uses the decoded Body's size hint, not the Content-Length
    // header (e.g. HEAD or decompression). Supply a known-size body.
    struct KnownBody {
        data: Vec<u8>,
        _monitor: Monitor,
    }
    impl AsRef<[u8]> for KnownBody {
        fn as_ref(&self) -> &[u8] {
            &self.data
        }
    }
    let (released, oversize_dropped) = oneshot::channel();
    let size = 32 * 1024 * 1024 + 1;
    let fixed = Bytes::from_owner(KnownBody {
        data: vec![0; size],
        _monitor: Monitor(Some(released)),
    });
    let oversized: reqwest::Response = http::Response::builder()
        .url("https://stream-test.invalid/size".parse().unwrap())
        .header("content-length", size)
        .body(reqwest::Body::from(fixed))
        .unwrap()
        .into();
    assert_eq!(oversized.content_length(), Some(size as u64));
    http.fixture_stream("/size", oversized);
    http.fixture_stream(
        "/redirect",
        http::Response::builder()
            .status(302)
            .url("https://stream-test.invalid/redirect".parse().unwrap())
            .header("location", "http://127.0.0.1:9/not-allowed")
            .body(reqwest::Body::from(""))
            .unwrap()
            .into(),
    );
    let m = Arc::new(
        PluginManager::new(
            PluginManagerConfig {
                plugins_dir: root.join("plugins"),
                bundled_plugins_dir: None,
                data_root: root.join("data"),
                state_file: root.join("states.json"),
                host_version: "2.0.3".into(),
                allow_loopback_http: false,
                idle_hibernate_ms: 60000,
                official_ncm_login_available: false,
            },
            http.clone(),
            PureRustNcmGateway::new(http, NcmGatewayConfig::default()),
            None,
        )
        .with_isolation_mode(PluginIsolationMode::StrictWorker),
    );
    m.discover_plugins().await.unwrap();
    m.install_dev_directory(&pkg, true).await.unwrap();
    m.ensure_plugin_active(ID).await.unwrap();
    let d = m.worker_diagnostics(Some(ID)).await.remove(0);
    assert!(d.alive && d.isolation_mode == "subprocess");
    // Experience events are notifications, not barriers. Separate awaited
    // calls let the test control exactly when the worker can request bytes.
    let headers = tokio::time::timeout(Duration::from_secs(4), ask(&m, ID, "split-headers"))
        .await
        .expect("headers were held until body completion");
    assert_eq!(headers["status"], 200);
    assert_eq!(
        polled.load(Ordering::Relaxed),
        0,
        "body polled before reader demand"
    );
    s.send(Ok(Bytes::from_static(b"data: \xf0\x9f"))).unwrap();
    let first = tokio::time::timeout(Duration::from_secs(2), ask(&m, ID, "split-first"))
        .await
        .expect("first bytes held until EOF");
    assert_eq!(first["a"], "data: ");
    assert_eq!(first["locked"], true);
    assert_eq!(first["used"], true);
    assert_eq!(
        polled.load(Ordering::Relaxed),
        1,
        "prefetched a second chunk without demand"
    );
    s.send(Ok(Bytes::from_static(b"\x8e\xb5!"))).unwrap();
    drop(s);
    let end = ask(&m, ID, "split-finish").await;
    assert_eq!(
        end,
        json!({"text":"data: 🎵!","done":true,"locked":false,"used":true})
    );
    dropped(gone).await;
    j.send(Ok(Bytes::from_static(b"{\"ok\":"))).unwrap();
    j.send(Ok(Bytes::from_static(b"true}"))).unwrap();
    drop(j);
    let copies = ask(&m, ID, "clone").await;
    assert_eq!(
        copies,
        json!({"one":"{\"ok\":true}","two":{"ok":true},"buffer":"{\"ok\":true}","reused":true})
    );
    assert_eq!(ask(&m, ID, "legacy-reply").await["text"], "large 🎵");
    assert_eq!(ask(&m, ID, "abort").await["aborted"], true);
    dropped(aborted).await;
    assert_eq!(ask(&m, ID, "cancel").await["done"], true);
    dropped(cancelled).await;
    let detached = tokio::time::timeout(Duration::from_secs(2), ask(&m, ID, "cancel-one-clone"))
        .await
        .expect("one cancelled branch waited for the network or its sibling");
    assert_eq!(detached["done"], true);
    sibling.send(Ok(Bytes::from_static(b"sibling"))).unwrap();
    assert_eq!(ask(&m, ID, "finish-sibling").await["text"], "sibling");
    dropped(clones_released).await;
    assert!(
        ask(&m, ID, "size").await["error"]
            .as_str()
            .unwrap()
            .contains("exceeds limit")
    );
    dropped(oversize_dropped).await;
    for (action, reason) in [
        ("http", "https is required"),
        ("seek-denied", "https -> http redirect downgrade"),
    ] {
        let response = ask(&m, ID, action).await;
        let error = response["error"].as_str().unwrap().to_lowercase();
        assert!(
            error.contains(reason),
            "{action} expected {reason}, got {error}"
        );
        println!("{action} refused: {error}");
    }
    assert_eq!(ask(&m, ID, "leave-open").await["headers"], true);
    m.shutdown_all().await;
    dropped(left_open).await;
    println!(
        "Strict worker PID {:?}: first chunk delivered before EOF; body reads demand-driven, split UTF-8 intact, clone/cancel/limit/redirect/teardown passed",
        d.pid
    );
}
#[tokio::test]
async fn fetch_stream_pool_enforces_cumulative_limit_and_ipc_frame_size() {
    let pool = BodyPool::default();
    let limit = FRAME_BYTES + 7;
    let input = Box::pin(futures::stream::iter([
        Ok(Bytes::from(vec![1; limit])),
        Ok(Bytes::from_static(&[2])),
    ]));
    pool.insert(1, input, limit, Duration::from_secs(2))
        .unwrap();
    assert_eq!(pool.pull(1).await.unwrap().unwrap().len(), FRAME_BYTES);
    assert_eq!(pool.pull(1).await.unwrap().unwrap().len(), 7);
    assert!(pool.pull(1).await.unwrap_err().contains("exceeded max"));
    assert!(pool.pull(1).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fetch_stream_echo_publishes_real_delta_before_final_model_bytes() {
    // A reserved origin returns controlled response bytes below the normal
    // transport checks. The installed Echo, worker and model adapter are unmodified.
    const ID: &str = "com.twilightecho.compat.echo";
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let (sender, _, gone) = fixture(&http, "/v1/chat/completions");
    let (tx, mut rx) = mpsc::unbounded_channel();
    struct Events(mpsc::UnboundedSender<Value>);
    impl HostServices for Events {
        fn emit_host_event(
            &self,
            _: &str,
            event: &str,
            data: Value,
        ) -> BoxFuture<'_, crate::Result<()>> {
            if event == "experience:chat" {
                let _ = self.0.send(data);
            }
            Box::pin(async { Ok(()) })
        }
    }
    let m = PluginManager::new(
        PluginManagerConfig {
            plugins_dir: root.join("plugins"),
            bundled_plugins_dir: None,
            data_root: root.join("data"),
            state_file: root.join("states.json"),
            host_version: "2.0.3".into(),
            allow_loopback_http: false,
            idle_hibernate_ms: 60000,
            official_ncm_login_available: false,
        },
        http.clone(),
        PureRustNcmGateway::new(http, NcmGatewayConfig::default()),
        Some(Arc::new(Events(tx))),
    )
    .with_isolation_mode(PluginIsolationMode::StrictWorker);
    m.discover_plugins().await.unwrap();
    let source = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins/compat/echo-assistant");
    m.install_dev_directory(&source, true).await.unwrap();
    m.ensure_plugin_active(ID).await.unwrap();
    let ask = |r: Value| {
        let m = &m;
        async move { m.invoke_experience_request(ID, &r).await.unwrap() }
    };
    ask(json!({"type":"profile.save","profile":{"id":"offline","protocol":"openai-chat","model":"fixture","apiKey":"test-only","baseUrl":"https://stream-test.invalid/v1"}})).await;
    let started = ask(json!({"type":"chat.send","text":"测试分块"})).await;
    let sid = started["sessionId"].as_str().unwrap();
    let data = |s: &str| format!("data: {}\n\n", json!({"choices":[{"delta":{"content":s}}]}));
    sender.send(Ok(Bytes::from(data("正在")))).unwrap();
    let delta = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let e = rx.recv().await.unwrap();
            if e["type"] == "delta" {
                break e;
            }
        }
    })
    .await
    .expect("actual Echo received no delta before the final bytes");
    assert_eq!(delta["text"], "正在");
    let running = ask(json!({"type":"session.load","id":sid})).await;
    assert_eq!(running["run"]["phase"], "generating");
    assert_eq!(running["run"]["streaming"], "正在");
    let tail = Bytes::from(format!("{}data: [DONE]\n\n", data("播放 🎵")));
    let pos = tail.iter().position(|b| *b == 0xf0).unwrap() + 2;
    sender.send(Ok(tail.slice(..pos))).unwrap();
    sender.send(Ok(tail.slice(pos..))).unwrap();
    drop(sender);
    let done = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let e = rx.recv().await.unwrap();
            if e["type"] == "done" {
                break e;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(done["run"]["phase"], "done");
    assert_eq!(
        done["session"]["messages"][1]["content"][0]["text"],
        "正在播放 🎵"
    );
    dropped(gone).await;
    println!(
        "Unmodified Echo gateway in strict QuickJS: first delta ‘正在’ and generating snapshot BEFORE releasing final response bytes; split UTF-8 final reply ‘正在播放 🎵’."
    );
    m.shutdown_all().await;
}
