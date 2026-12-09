use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig, twilight_bridge as bridge, twilight_network as net,
};

#[tokio::test]
async fn offline_save_seals_secrets_and_connection_tests_use_the_remote_service() {
    let dir = tempfile::tempdir().unwrap();
    let manager = net::NetworkSourcesManager::with_data_dir(dir.path());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let available = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let up = available.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut conn, _) = listener.accept().await.unwrap();
            let mut buf = [0; 4096];
            let n = conn.read(&mut buf).await.unwrap();
            let hdr = String::from_utf8_lossy(&buf[..n]);
            assert!(
                hdr.starts_with("PROPFIND /albums"),
                "unexpected fixture request method/path"
            );
            count.fetch_add(1, Ordering::SeqCst);
            let reply = if up.load(Ordering::SeqCst) {
                (
                    "207 Multi-Status",
                    "<D:multistatus xmlns:D=\"DAV:\"><D:response><D:href>/albums/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response></D:multistatus>",
                )
            } else {
                ("503 Service Unavailable", "unavailable")
            };
            conn.write_all(format!("HTTP/1.1 {}\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",reply.0,reply.1.len(),reply.1).as_bytes()).await.unwrap();
        }
    });
    let input:net::NetworkSourceProfileInput=serde_json::from_value(json!({"name":"Studio","protocol":"webdav","host":format!("http://{addr}/albums"),"credentialKind":"password","username":"test","password":"synthetic-fixture-secret"})).unwrap();
    let id = manager
        .create_profile(input.normalize_desktop_endpoint().unwrap())
        .await
        .unwrap()
        .id;
    assert_eq!(calls.load(Ordering::SeqCst), 0, "save attempted to connect");
    let path = dir.path().join("network-sources/profiles.json");
    assert!(
        !std::fs::read_to_string(path)
            .unwrap()
            .contains("synthetic-fixture-secret")
    );
    drop(manager);
    let manager = net::NetworkSourcesManager::with_data_dir(dir.path());
    let p = manager.list_profiles().await.unwrap().pop().unwrap();
    assert_eq!(p.id, id);
    assert_eq!(p.base_path, "/albums");
    assert!(p.credential.has_password);
    assert!(p.credential.password_encrypted.is_none());
    assert!(manager.test_connection(&id).await.is_err());
    available.store(true, Ordering::SeqCst);
    manager.test_connection(&id).await.unwrap();
    manager
        .toggle_bookmark(&id, "/albums", false)
        .await
        .unwrap();
    let p = manager.list_profiles().await.unwrap().pop().unwrap();
    assert!(p.credential.has_password);
    assert_eq!(p.bookmarks, vec!["/albums"]);
    manager.test_connection(&id).await.unwrap();
    assert!(calls.load(Ordering::SeqCst) >= 3);
    assert!(manager.delete_profile(&id).await.unwrap());
    assert!(manager.list_profiles().await.unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn remote_status_observes_an_actual_listener_and_stop_releases_it() {
    let dir = tempfile::tempdir().unwrap();
    let rt = Arc::new(
        TwilightRuntime::bootstrap(TwilightRuntimeConfig::isolated(dir.path(), None))
            .await
            .unwrap(),
    );
    assert!(rt.remote_listener_snapshot().await.is_none());
    let address = rt
        .start_remote_server(bridge::RemoteHttpServerConfig {
            bind_addr: ([127, 0, 0, 1], 0).into(),
            server_name: "Fixture".into(),
            mode: bridge::RemoteServerMode::Full,
            tls: None,
            trust_store_path: None,
            static_root: None,
            initial_pin: Some("123456".into()),
        })
        .await
        .unwrap();
    let before = rt.remote_listener_snapshot().await.unwrap();
    assert_eq!(before.address, address);
    assert!(before.full_control);
    assert_eq!(before.name, "Fixture");
    assert_eq!(before.pin, "123456");
    let _conn = tokio::net::TcpStream::connect(address).await.unwrap();
    rt.rotate_remote_pin().await.unwrap();
    rt.stop_remote_server().await;
    assert!(rt.remote_listener_snapshot().await.is_none());
    assert!(tokio::net::TcpStream::connect(address).await.is_err());
    rt.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn saved_native_consent_restores_service_but_failed_bind_or_save_never_reports_running() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = TwilightRuntimeConfig::isolated(dir.path(), None);
    let rt = TwilightRuntime::bootstrap(cfg.clone()).await.unwrap();
    rt.app()
        .settings()
        .update(|s| s.remote_control_enabled = true)
        .unwrap();
    rt.shutdown_async().await.unwrap();
    drop(rt);

    let rt = TwilightRuntime::bootstrap(cfg.clone()).await.unwrap();
    assert!(
        rt.remote_listener_snapshot().await.is_none(),
        "old config flag alone cannot authorize a listener"
    );
    let taken = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = taken.local_addr().unwrap().port();
    rt.app()
        .settings()
        .update(|s| s.remote_control_port = port)
        .unwrap();
    assert!(rt.set_desktop_remote_enabled(true).await.is_err());
    assert_eq!(
        rt.desktop_remote_error().as_deref(),
        Some(format!("端口 {port} 已被占用，远控未启动。释放端口后重试。").as_str())
    );
    assert!(!rt.configured_desktop_remote());
    assert!(rt.remote_listener_snapshot().await.is_none());
    drop(taken);
    let path = rt.app().paths().settings_path.clone();
    let backup = path.with_extension("saved-fixture");
    std::fs::rename(&path, &backup).unwrap();
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("block"), b"fixture").unwrap();
    assert!(rt.set_desktop_remote_enabled(true).await.is_err());
    assert!(
        rt.remote_listener_snapshot().await.is_none(),
        "settings failure left listener open"
    );
    std::fs::remove_file(path.join("block")).unwrap();
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&backup, &path).unwrap();
    rt.set_desktop_remote_enabled(true).await.unwrap();
    assert!(rt.desktop_remote_error().is_none());
    assert!(rt.configured_desktop_remote());
    let running = rt.remote_listener_snapshot().await.unwrap();
    assert_eq!(running.address.port(), port);
    assert!(running.address.ip().is_loopback());
    // A listening server is not evidence of authorized remote control.
    let mut client = tokio::net::TcpStream::connect(running.address)
        .await
        .unwrap();
    client
        .write_all(b"GET /api/state HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).await.unwrap();
    assert!(
        response.starts_with("HTTP/1.1 401") || response.starts_with("HTTP/1.1 403"),
        "unauthenticated state read was not rejected"
    );
    rt.shutdown_async().await.unwrap();
    drop(rt);
    let rt = TwilightRuntime::bootstrap(cfg.clone()).await.unwrap();
    assert_eq!(
        rt.remote_listener_snapshot().await.unwrap().address.port(),
        port
    );
    rt.set_desktop_remote_enabled(false).await.unwrap();
    assert!(rt.remote_listener_snapshot().await.is_none());
    assert!(!rt.configured_desktop_remote());
    rt.shutdown_async().await.unwrap();
    drop(rt);
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    assert!(rt.remote_listener_snapshot().await.is_none());
    rt.shutdown_async().await.unwrap();
}
