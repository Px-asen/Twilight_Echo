//! The bundled NetEase plugin exposes public charts even when its private home requires a login.
use serde_json::json;
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicBool},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use twilight_core::{
    DiscoveryKind, TwilightRuntime, TwilightRuntimeConfig,
    twilight_plugins::{
        INTERNAL_NCM_PLUGIN_ID as ID, NcmGatewayConfig,
        proxy::{ProxyConfig, ProxyMode},
    },
};
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signed_out_public_charts_load_on_demand_without_starting_private_recommendations() {
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", tcp.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let requests = log.clone();
    let server = tokio::spawn(async move {
        while let Ok((mut s, _)) = tcp.accept().await {
            let log = requests.clone();
            tokio::spawn(async move {
                let mut buf = vec![];
                let mut b = [0; 2048];
                while !buf.windows(4).any(|v| v == b"\r\n\r\n") {
                    let n = s.read(&mut b).await.unwrap_or_default();
                    if n == 0 || buf.len() > 64 * 1024 {
                        return;
                    }
                    buf.extend_from_slice(&b[..n]);
                }
                let path = String::from_utf8_lossy(&buf)
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_owned();
                log.lock().unwrap().push(path.clone());
                let response = if path.contains("toplist/detail") {
                    json!({"code":200,"list":(0..7).map(|i|json!({"id":301+i,"name":format!("Chart {i}"),"trackCount":3,"tracks":[{"first":"夜航","second":"Meridian"}],"updateFrequency":"每周更新"})).collect::<Vec<_>>()})
                } else if path.contains("playlist/detail") {
                    json!({"code":200,"playlist":{"id":301,"trackIds":[{"id":781},{"id":782},{"id":783}],"trackCount":3}})
                } else if path.contains("song/detail") {
                    json!({"code":200,"songs":(781..784).map(|id|json!({"id":id,"name":format!("海岸 {id}"),"ar":[{"id":117,"name":"Meridian"}],"al":{"id":98,"name":"波纹"},"dt":20000})).collect::<Vec<_>>()})
                } else {
                    json!({"code":404})
                };
                let data = response.to_string();
                let _=s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",data.len(),data).as_bytes()).await;
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("providers").join(ID);
    fs::create_dir_all(&dest).unwrap();
    let official =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins/ncm-provider");
    for f in ["index.mjs", "plugin.json"] {
        fs::copy(official.join(f), dest.join(f)).unwrap();
    }
    let mut cfg = TwilightRuntimeConfig::isolated(dir.path().join("profile"), None);
    cfg.bundled_plugins_dir = Some(dir.path().join("providers"));
    cfg.allow_loopback_http = true;
    cfg.auto_activate_bundled_providers = true;
    cfg.ncm_gateway_config = NcmGatewayConfig {
        domain: base.clone(),
        api_domain: base.clone(),
        xeapi_domain: base.clone(),
        clientlog_domain: base.clone(),
        nos_upload_domain: base,
        allow_loopback_http: true,
        ..Default::default()
    };
    cfg.proxy = Some(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    });
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled(ID, true).await.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let ctx = rt
        .discovery_context(DiscoveryKind::Home, Some("ncm".into()), cancel.clone())
        .await
        .unwrap();
    assert_eq!(ctx.active.as_ref().unwrap().id, "ncm");
    assert!(ctx.home_locked());
    let feed = rt
        .discovery_home(&ctx, false, cancel.clone())
        .await
        .unwrap();
    assert!(feed.sections.is_empty() && feed.playlists.is_empty());
    assert_eq!(feed.charts.len(), 7);
    assert_eq!(feed.charts[0]["previewTracks"][0]["title"], "夜航");
    assert_eq!(log.lock().unwrap().len(), 1);
    assert!(log.lock().unwrap()[0].contains("toplist/detail"));
    assert_eq!(
        rt.discovery_charts(&ctx, true, &cancel)
            .await
            .unwrap()
            .len(),
        7
    );
    let rows = rt
        .discovery_chart_tracks(&ctx, json!(301), &cancel)
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2]["title"], "海岸 783");
    assert!(!rt.discovery_chart_can_play(&ctx, &cancel).await.unwrap());
    assert!(rt.app().playback().snapshot().window.is_none());
    rt.shutdown_async().await.unwrap();
    server.abort();
}
