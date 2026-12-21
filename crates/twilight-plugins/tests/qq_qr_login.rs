#![cfg(feature = "provider-fixtures")]

use serde_json::{Value, json};
use std::time::Duration;
use twilight_plugins::{
    NcmGatewayConfig, PluginIsolationMode, PluginManager, PluginManagerConfig,
    ProxyAwareHttpClient, PureRustNcmGateway, QQMUSIC_PLUGIN_ID as ID,
    runtime::official_bili_fixture::install_pinned,
};

async fn start(tmp: &tempfile::TempDir) -> PluginManager {
    start_package(tmp, "qqmusic-0.3.2").await
}

async fn start_package(tmp: &tempfile::TempDir, package: &str) -> PluginManager {
    let root = tmp.path();
    install_pinned(package, &root.join("bundled/qq")).unwrap();
    let http = ProxyAwareHttpClient::new(Default::default())
        .unwrap()
        .with_offline_bili();
    let m = PluginManager::new(
        PluginManagerConfig {
            plugins_dir: root.join("plugins"),
            bundled_plugins_dir: Some(root.join("bundled")),
            data_root: root.join("data"),
            state_file: root.join("states.json"),
            host_version: "2.0.3".into(),
            allow_loopback_http: false,
            idle_hibernate_ms: 300000,
            official_ncm_login_available: false,
        },
        http.clone(),
        PureRustNcmGateway::new(http, NcmGatewayConfig::default()),
        None,
    )
    .with_isolation_mode(PluginIsolationMode::StrictWorker);
    m.discover_plugins().await.unwrap();
    m.ensure_plugin_active(ID).await.unwrap();
    m.settings_repository()
        .set(
            ID,
            "disclaimer",
            json!({"disclaimerVersion":"qqmusic-v1"}),
            false,
        )
        .unwrap();
    m
}

async fn call(m: &PluginManager, method: &str, args: &[Value]) -> Value {
    m.invoke_provider(ID, "qq", method, args, None)
        .await
        .unwrap()
}

async fn poll(m: &PluginManager, key: &Value) -> Value {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let v = call(m, "checkQrLogin", std::slice::from_ref(key)).await;
            if !matches!(v["code"].as_i64().unwrap(), 66 | 67) {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("QR state did not advance")
}

#[tokio::test]
async fn approval_before_ticket_does_not_consume_the_qr() {
    check_approval_before_ticket("qqmusic-0.3.2").await;
}

#[tokio::test]
async fn market_qq_accepts_separate_approval_and_ticket() {
    check_approval_before_ticket("qqmusic-0.4.7").await;
}

async fn check_approval_before_ticket(package: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let m = start_package(&tmp, package).await;
    let key = &call(&m, "getQrLogin", &[]).await["key"];
    m.fixture_qq_phone("scanned").unwrap();
    m.fixture_qq_phone("approval-only").unwrap();
    m.fixture_qq_phone("authorized").unwrap();
    let status = poll(&m, key).await;
    assert_eq!(status["code"], 0, "{status}");
    assert_eq!(
        call(&m, "checkLogin", &[]).await["profile"]["userId"],
        "41029"
    );
    assert_eq!(
        m.fixture_qq_calls()
            .iter()
            .filter(|s| s.ends_with(" Login"))
            .count(),
        1
    );
    m.shutdown_all().await;
}

#[tokio::test]
async fn canceled_approval_can_be_retried_with_a_fresh_qr() {
    let tmp = tempfile::tempdir().unwrap();
    let m = start(&tmp).await;
    let old = &call(&m, "getQrLogin", &[]).await["key"];
    m.fixture_qq_phone("scanned").unwrap();
    m.fixture_qq_phone("approval-only").unwrap();
    m.fixture_qq_phone("cancel").unwrap();
    assert_eq!(poll(&m, old).await["code"], 65);
    assert!(m.settings_repository().get(ID, "auth").unwrap().is_none());
    let fresh = &call(&m, "getQrLogin", &[]).await["key"];
    assert_eq!(poll(&m, old).await["code"], 65);
    m.fixture_qq_phone("scanned").unwrap();
    m.fixture_qq_phone("authorized").unwrap();
    assert_eq!(poll(&m, fresh).await["code"], 0);
    assert_eq!(call(&m, "checkLogin", &[]).await["loggedIn"], true);
    call(&m, "logout", &[]).await;
    assert_eq!(call(&m, "checkLogin", &[]).await["loggedIn"], false);
    assert!(m.settings_repository().get(ID, "auth").unwrap().is_none());
    m.shutdown_all().await;
}

#[tokio::test]
async fn app_account_survives_numeric_mqtt_id_and_worker_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let m = start(&tmp).await;
    let key = &call(&m, "getQrLogin", &[]).await["key"];
    m.fixture_qq_phone("scanned").unwrap();
    m.fixture_qq_phone("app-ticket").unwrap();
    let status = poll(&m, key).await;
    assert_eq!(status["code"], 0, "{status}");
    let auth = m.settings_repository().get(ID, "auth").unwrap().unwrap();
    assert_eq!(auth["credential"]["musicid"], "1152921504606846977");
    assert_eq!(auth["credential"]["loginType"], 1);
    m.shutdown_all().await;
    let reopened = start(&tmp).await;
    let state = call(&reopened, "checkLogin", &[]).await;
    assert_eq!(state["profile"]["userId"], "1152921504606846977");
    assert_eq!(state["profile"]["nickname"], "海风收藏家");
    reopened.shutdown_all().await;
}

#[tokio::test]
async fn incomplete_ticket_never_writes_a_session() {
    let tmp = tempfile::tempdir().unwrap();
    let m = start(&tmp).await;
    let key = &call(&m, "getQrLogin", &[]).await["key"];
    m.fixture_qq_phone("scanned").unwrap();
    m.fixture_qq_phone("incomplete").unwrap();
    let status = poll(&m, key).await;
    assert_eq!(status["code"], 502);
    assert!(
        status["message"].as_str().unwrap().contains("凭据"),
        "{status}"
    );
    assert!(!status.to_string().contains("41029"));
    assert!(m.settings_repository().get(ID, "auth").unwrap().is_none());
    assert!(!m.fixture_qq_calls().iter().any(|s| s.ends_with(" Login")));
    m.shutdown_all().await;
}
