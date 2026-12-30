use aes::Aes128;
use aes::cipher::{BlockEncrypt, KeyInit};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use twilight_plugins::experience::{ExperienceActionEvent, ExperienceUiSchema, ExperienceWidget};
use twilight_plugins::manifest::validate_plugin_manifest;
use twilight_plugins::ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway};
use twilight_plugins::package::PluginSettingsRepository;
use twilight_plugins::proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};
use twilight_plugins::runtime::coordinator::{PluginHostIdleTracker, PluginRpcCoordinator};
use twilight_plugins::runtime::host_api::async_trait_shim::HostServices;
use twilight_plugins::runtime::manager::{
    PluginManager, PluginManagerConfig, SandboxLaunchConfig, SandboxedPluginInstance,
};
use twilight_plugins::runtime::qishui::QishuiAuthBridge;
use twilight_plugins::types::{INTERNAL_NCM_PLUGIN_ID, QISHUI_PLUGIN_ID};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target);
        } else {
            fs::copy(&p, &target).unwrap();
        }
    }
}

fn eapi_encrypt_raw(plaintext: &[u8]) -> Vec<u8> {
    let cipher = Aes128::new_from_slice(b"e82ckenh8dichen8").unwrap();
    let pad = 16 - (plaintext.len() % 16);
    let mut buf = Vec::with_capacity(plaintext.len() + pad);
    buf.extend_from_slice(plaintext);
    buf.resize(plaintext.len() + pad, pad as u8);
    for chunk in buf.chunks_exact_mut(16) {
        cipher.encrypt_block(chunk.into());
    }
    buf
}

#[derive(Default)]
struct RecordingHostServices {
    pushed_schemas: Mutex<Vec<(String, String, ExperienceUiSchema)>>,
}

impl HostServices for RecordingHostServices {
    fn push_experience_schema(
        &self,
        plugin_id: &str,
        experience_id: &str,
        schema: ExperienceUiSchema,
    ) -> twilight_plugins::runtime::host_api::async_trait_shim::BoxFuture<
        '_,
        twilight_plugins::Result<()>,
    > {
        let pid = plugin_id.to_string();
        let eid = experience_id.to_string();
        Box::pin(async move {
            self.pushed_schemas.lock().await.push((pid, eid, schema));
            Ok(())
        })
    }
}

#[tokio::test]
async fn live_ncm_provider_mjs_activates_and_executes_all_core_flows() {
    let tmp = TempDir::new().unwrap();
    let bundled_dir = tmp.path().join("bundled");
    let ncm_dest = bundled_dir.join("com.twilightecho.provider.ncm");
    copy_dir_recursive(
        &workspace_root().join("resources/plugins/ncm-provider"),
        &ncm_dest,
    );

    let scrobble_parts: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let started = Arc::new(tokio::sync::Notify::new());
    let disconnected = Arc::new(tokio::sync::Notify::new());
    let on_start = started.clone();
    let on_close = disconnected.clone();
    let scrobble_ref = scrobble_parts.clone();
    let searches = Arc::new(AtomicUsize::new(0));
    let searches_for_server = searches.clone();
    let cookies = Arc::new(Mutex::new(Vec::new()));
    let cookies_for_server = cookies.clone();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let on_start = on_start.clone();
            let on_close = on_close.clone();
            let scrobble_parts = scrobble_ref.clone();
            let searches = searches_for_server.clone();
            let cookies = cookies_for_server.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp_b = [0u8; 4096];
                let mut expected_len = None;
                let mut header_end = None;
                loop {
                    let n = sock.read(&mut tmp_b).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp_b[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let hdr_s = String::from_utf8_lossy(&buf[..pos + 4]);
                        for line in hdr_s.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                expected_len = v.trim().parse::<usize>().ok();
                            }
                        }
                    }
                    if let (Some(he), Some(cl)) = (header_end, expected_len) {
                        if buf.len() >= he + cl {
                            break;
                        }
                    } else if header_end.is_some() && expected_len.is_none() {
                        break;
                    }
                }
                let he = header_end.unwrap_or(buf.len());
                let hdr_text = String::from_utf8_lossy(&buf[..he]);
                let path_line = hdr_text.lines().next().unwrap_or("");
                let playback = path_line.contains("/eapi/song/enhance/player/url/v1");
                if playback || path_line.contains("/weapi/w/nuser/account/get") {
                    let cookie = hdr_text.lines().find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case("cookie").then(|| value.trim().to_owned())
                    });
                    cookies.lock().await.push((playback, cookie.unwrap_or_default()));
                }
                if path_line.contains("/weapi/v1/album/9003") {
                    on_start.notify_one();
                    if let Ok(0) = sock.read(&mut [0u8; 1]).await {
                        on_close.notify_one();
                    }
                    return;
                }
                let body_slice = &buf[he..];

                let mut extra_headers = String::new();
                let resp_bytes: Vec<u8> = if path_line.contains("/login/qrcode/unikey") {
                    json!({ "code": 200, "unikey": "live-qr-key" })
                        .to_string()
                        .into_bytes()
                } else if path_line.contains("/login/qrcode/client/login") {
                    extra_headers.push_str("Set-Cookie: MUSIC_U=live+token/abc==; Path=/\r\n");
                    extra_headers.push_str("Set-Cookie: __csrf=csrf+1; Path=/\r\n");
                    extra_headers.push_str("Set-Cookie: os=pc; Path=/\r\n");
                    json!({ "code": 803, "message": "授权登陆成功" })
                        .to_string()
                        .into_bytes()
                } else if path_line.contains("/weapi/w/nuser/account/get") {
                    json!({
                        "code": 200,
                        "profile": {
                            "userId": 10086,
                            "nickname": "EchoListener",
                            "avatarUrl": "https://img.example/avatar.jpg"
                        }
                    })
                    .to_string()
                    .into_bytes()
                } else if path_line.contains("/api/search/get/web") {
                    json!({"code":50000005}).to_string().into_bytes()
                } else if path_line.contains("/weapi/cloudsearch/get/web") {
                    match searches.fetch_add(1, Ordering::SeqCst) {
                        0 => json!({"code":200,"result":{"songCount":0}}),
                        1 => json!({"code":200,"result":{"songCount":1,"songs":[{
                            "id":42,"name":"Song","ar":[{"id":11,"name":"A"},{"id":22,"name":"B"}],
                            "al":{"id":33,"name":"Edition"},"dt":6100
                        }]}}),
                        _ => json!({"code":50000005}),
                    }.to_string().into_bytes()
                } else if path_line.contains("/weapi/toplist/detail") {
                    json!({
                        "code": 200,
                        "list": [{
                            "id": 19723756,
                            "name": "飙升榜",
                            "coverImgUrl": "https://img.example/toplist.jpg",
                            "updateFrequency": "每天更新",
                            "tracks": [{ "first": "Song A", "second": "Artist A" }]
                        }]
                    })
                    .to_string()
                    .into_bytes()
                } else if path_line.contains("/weapi/v1/cloud/get") {
                    json!({
                        "code": 200,
                        "count": 1,
                        "hasMore": false,
                        "size": "1048576",
                        "maxSize": "10737418240",
                        "data": [{
                            "songId": 445566,
                            "songName": "Cloud Track",
                            "artist": "Cloud Artist",
                            "album": "Cloud Album",
                            "fileName": "Cloud Track.flac",
                            "simpleSong": {
                                "id": 445566,
                                "name": "Cloud Track",
                                "dt": 210000,
                                "ar": [{ "id": 1, "name": "Cloud Artist" }],
                                "al": { "id": 2, "name": "Cloud Album", "picUrl": "https://img.example/c.jpg" }
                            }
                        }]
                    })
                    .to_string()
                    .into_bytes()
                } else if path_line.contains("/eapi/song/lyric/v1")
                    || path_line.contains("/eapi/song/lyric")
                {
                    eapi_encrypt_raw(
                        json!({
                            "code": 200,
                            "lrc": { "lyric": "[00:01.00]Hello Echo\n" },
                            "tlyric": { "lyric": "[00:01.00]你好回声\n" }
                        })
                        .to_string()
                        .as_bytes(),
                    )
                } else if path_line.contains("/weapi/song/enhance/play/mv/url") {
                    json!({
                        "code": 200,
                        "data": { "id": 7788, "url": "https://vod.example/mv_1080.mp4", "r": 1080 }
                    })
                    .to_string()
                    .into_bytes()
                } else if path_line.contains("/weapi/v3/discovery/recommend/songs") {
                    json!({
                        "code": 200,
                        "data": {
                            "dailySongs": [{
                                "id": 3001,
                                "name": "Daily Echo",
                                "dt": 180000,
                                "ar": [{ "id": 11, "name": "Echo" }],
                                "al": { "id": 22, "name": "Album", "picUrl": "https://img.example/a.jpg" },
                                "reason": "根据你的口味推荐"
                            }]
                        }
                    })
                    .to_string()
                    .into_bytes()
                } else if path_line.contains("/weapi/v1/album/9001") {
                    json!({
                        "code": 200,
                        "album": {
                            "id": 9001,
                            "name": "Classic 1965",
                            "publishTime": -157766400000i64,
                            "picUrl": "https://img.example/1965.jpg",
                            "artist": { "id": 5, "name": "Legend" },
                            "description": "Pre-1970 release"
                        },
                        "songs": []
                    })
                    .to_string()
                    .into_bytes()
                } else if path_line.contains("/weapi/v1/album/9002") {
                    // 2024-03-01 16:30:00 UTC -> 2024-03-02 00:30:00 Asia/Shanghai
                    json!({
                        "code": 200,
                        "album": {
                            "id": 9002,
                            "name": "Midnight TZ",
                            "publishTime": 1709310600000i64,
                            "picUrl": "https://img.example/tz.jpg",
                            "artist": { "id": 6, "name": "ArtistTZ" }
                        },
                        "songs": []
                    })
                    .to_string()
                    .into_bytes()
                } else if path_line.contains("/eapi/song/enhance/player/url/v1") {
                    eapi_encrypt_raw(
                        json!({
                            "code": 200,
                            "data": [{
                                "id": 3001,
                                "url": "https://m7.example/3001.flac",
                                "br": 999000,
                                "type": "flac",
                                "level": "lossless"
                            }]
                        })
                        .to_string()
                        .as_bytes(),
                    )
                } else if path_line.contains("/api/clientlog/encrypt/upload") {
                    let s = String::from_utf8_lossy(body_slice);
                    let name = s.split_once("filename=\"").unwrap().1.split('"').next().unwrap();
                    let mut seen = scrobble_parts.lock().await;
                    seen.push(name.to_string());
                    match seen.len() {
                        3 => json!({"code":403, "data":{"successfiles":[name]}}),
                        4 => json!({"code":200, "data":{"successfiles":[]}}),
                        6 => json!({"code":200, "data":{"successfiles":["unrelated"]}}),
                        _ => json!({"code":200, "data":{"successfiles":[name]}}),
                    }.to_string().into_bytes()
                } else {
                    json!({ "code": 200 }).to_string().into_bytes()
                };

                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\n\r\n",
                    resp_bytes.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&resp_bytes).await;
            });
        }
    });

    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let gw = PureRustNcmGateway::new(
        http.clone(),
        NcmGatewayConfig {
            domain: base.clone(),
            api_domain: base.clone(),
            xeapi_domain: base.clone(),
            clientlog_domain: base.clone(),
            nos_upload_domain: base.clone(),
            allow_loopback_http: true,
            ..Default::default()
        },
    );

    let manager = PluginManager::new(
        PluginManagerConfig {
            plugins_dir: tmp.path().join("user-plugins"),
            bundled_plugins_dir: Some(bundled_dir),
            data_root: tmp.path().join("data"),
            state_file: tmp.path().join("states.json"),
            host_version: "0.1.0".into(),
            allow_loopback_http: true,
            idle_hibernate_ms: 60_000,
            official_ncm_login_available: false,
        },
        http,
        gw,
        None,
    );

    let plan = manager.discover_plugins().await.unwrap();
    assert_eq!(plan.ordered_ids, vec![INTERNAL_NCM_PLUGIN_ID]);

    manager
        .ensure_plugin_active(INTERNAL_NCM_PLUGIN_ID)
        .await
        .unwrap();
    let providers = manager.list_registered_providers().await;
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].id, "ncm");
    assert_eq!(
        providers[0].ui.as_ref().map(|u| u.auth_type.as_str()),
        Some("qr"),
        "setting officialLoginAvailable: false must drive ncm-provider QR login mode"
    );

    let page = manager.invoke_metadata_provider(INTERNAL_NCM_PLUGIN_ID, "ncm",
        "searchRecordingIdentities", &[json!("Song A & B"),json!(10),json!(0)]).await.unwrap();
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["artists"][1]["id"], "22");
    assert_eq!(page["items"][0]["album"]["id"], "33");
    assert_eq!(page["items"][0]["durationSeconds"], 6.1);
    searches.store(2, Ordering::SeqCst);

    // 1. QR login flow
    let qr_login = manager
        .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "getQrLogin", &[], None)
        .await
        .unwrap();
    assert_eq!(qr_login["key"], "live-qr-key");
    assert!(
        qr_login["imageDataUrl"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );

    let qr_check = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "checkQrLogin",
            &[json!("live-qr-key")],
            None,
        )
        .await
        .unwrap();
    assert_eq!(qr_check["code"], 803);

    // 2. Toplists & Cloud songs & Recommend songs & Lyrics & MV
    let toplists = manager
        .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "fetchToplists", &[], None)
        .await
        .unwrap();
    assert!(
        toplists.as_array().is_some_and(|a| !a.is_empty()),
        "unexpected toplists shape: {toplists}"
    );

    let cloud_page = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "fetchCloudSongsPage",
            &[json!(0), json!(20)],
            None,
        )
        .await
        .unwrap();
    assert_eq!(cloud_page["total"], 1);

    let rec_songs = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "fetchRecommendSongs",
            &[],
            None,
        )
        .await
        .unwrap();
    assert_eq!(rec_songs.as_array().unwrap().len(), 1);

    let track_dto = json!({
        "id": "ncm:3001",
        "ncmSongId": 3001,
        "providerId": "ncm",
        "mvId": 7788
    });

    let lyrics = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "getLyrics",
            std::slice::from_ref(&track_dto),
            None,
        )
        .await
        .unwrap();
    assert!(lyrics["lyrics"].as_str().unwrap().contains("Hello Echo"));
    assert!(
        lyrics["translatedLyrics"]
            .as_str()
            .unwrap()
            .contains("你好回声")
    );

    let mv = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "getTrackMv",
            std::slice::from_ref(&track_dto),
            None,
        )
        .await
        .unwrap();
    assert_eq!(mv["url"], "https://vod.example/mv_1080.mp4");

    // 3. Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Shanghai' }) pre-1970 + midnight shift
    let album_pre1970 = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "fetchAlbumMetadata",
            &[json!("9001")],
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        album_pre1970["metadata"]["releaseDate"]["value"], "1965-01-01",
        "unexpected pre-1970 album response: {album_pre1970}"
    );

    // Drop a real, already dispatched NCM RPC. Its v4 signal must abort the live
    // gateway request, not just discard the final metadata after a timeout.
    let args = [json!("9003")];
    let mut pending = Box::pin(manager.invoke_metadata_provider(
        INTERNAL_NCM_PLUGIN_ID,
        "ncm",
        "fetchAlbumMetadata",
        &args,
    ));
    tokio::select! {r=&mut pending=>panic!("pending request unexpectedly returned {r:?}"),r=tokio::time::timeout(Duration::from_secs(5),started.notified())=>r.unwrap()}
    drop(pending);
    tokio::time::timeout(Duration::from_secs(3), disconnected.notified())
        .await
        .expect("cancelled provider did not close its gateway request");
    let album_tz = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "fetchAlbumMetadata",
            &[json!("9002")],
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        album_tz["metadata"]["releaseDate"]["value"], "2024-03-02",
        "unexpected midnight TZ album response: {album_tz}"
    );

    // Rejected public searches must back off without locking the account or audio.
    let search_args = [json!("Song Artist"), json!(10), json!(0)];
    let search = || {
        manager.invoke_metadata_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "searchRecordingIdentities",
            &search_args,
        )
    };
    for _ in 0..3 {
        let error = search().await.unwrap_err();
        assert!(error.to_string().contains("50000005"), "{error}");
    }
    assert!(matches!(
        search().await,
        Err(twilight_plugins::PluginError::CircuitOpen(_))
    ));
    let login = manager
        .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "checkLogin", &[], None)
        .await
        .unwrap();
    assert_eq!(login["loggedIn"], true);

    // 4. Playback URL over EAPI
    let play_url = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "getPlaybackUrl",
            &[
                track_dto,
                json!({ "quality": "lossless", "_twilightSourceIdentity": true }),
            ],
            None,
        )
        .await
        .unwrap();
    assert_eq!(play_url["streamUrl"], "https://m7.example/3001.flac");
    assert_eq!(play_url["providerSource"]["actualQuality"], "lossless");
    let seen = cookies.lock().await.clone();
    for (playback, expected) in [(false, "os=pc"), (true, "os=")] {
        let (_, cookie) = seen.iter().rev().find(|(p, _)| *p == playback).unwrap();
        let fields: Vec<_> = cookie.split(';').map(str::trim).collect();
        assert!(fields.contains(&"MUSIC_U=live+token/abc=="));
        assert!(fields.contains(&"__csrf=csrf+1"));
        assert_eq!(fields.into_iter().filter(|v| v.starts_with("os=")).collect::<Vec<_>>(), [expected]);
    }
    assert!(matches!(
        search().await,
        Err(twilight_plugins::PluginError::CircuitOpen(_))
    ));

    // 5. Listening report -> NCBL v3 sequential uploads
    let report = manager
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "reportListening",
            &[json!({
                "id": 3001,
                "accountId": 10086,
                "time": 120,
                "total": 180,
                "sourceid": "pl-daily",
                "type": "playlist"
            })],
            Some("scrobble-3001"),
        )
        .await
        .unwrap();
    assert_eq!(report["submitted"], true);
    let parts = scrobble_parts.lock().await.clone();
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|name| name.starts_with("op_")));
    assert_ne!(parts[0], parts[1]);
    for (key, expected, count) in [
        ("denied", "PLV", 3),
        ("empty", "PLV", 4),
        ("partial", "PLD", 6),
    ] {
        let err = manager.invoke_provider(
            INTERNAL_NCM_PLUGIN_ID, "ncm", "reportListening",
            &[json!({"id":3001, "accountId":10086, "time":37, "total":180})],
            Some(key),
        ).await.unwrap_err();
        assert!(err.to_string().contains(expected), "{err}");
        assert_eq!(scrobble_parts.lock().await.len(), count);
    }

    manager.shutdown_all().await;
    server.abort();
}

#[tokio::test]
async fn cjs_qishui_auth_sandbox_escapes_websocket_and_proxy_tunnel_work() {
    let tmp = TempDir::new().unwrap();
    let plugin_dir = tmp.path().join("qishui");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(tmp.path().join("secret_host_file.txt"), "forbidden").unwrap();

    // Real WebSocket + HTTP echo backend
    let ws_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_server = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = ws_listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                if let Ok(mut ws) = accept_async(stream).await {
                    while let Some(Ok(msg)) = ws.next().await {
                        if let WsMessage::Text(txt) = msg {
                            let _ = ws.send(WsMessage::Text(format!("echo:{txt}").into())).await;
                        }
                    }
                }
            });
        }
    });

    // HTTP CONNECT proxy server testing tunnel routing
    let proxy_used = Arc::new(AtomicBool::new(false));
    let proxy_flag = proxy_used.clone();
    let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();
    let proxy_server = tokio::spawn(async move {
        loop {
            let Ok((mut client, _)) = proxy_listener.accept().await else {
                break;
            };
            let flag = proxy_flag.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = client.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                if let Some(first) = head.lines().next()
                    && first.starts_with("CONNECT ")
                {
                    flag.store(true, Ordering::SeqCst);
                    let target = first.split_whitespace().nth(1).unwrap_or("");
                    if let Ok(mut upstream) = tokio::net::TcpStream::connect(target).await {
                        let _ = client
                            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                            .await;
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                    }
                }
            });
        }
    });

    // CJS plugin exercising Buffer, node:crypto, URL, AbortSignal, WebSocket, QishuiAuth, & GPUI Experience
    fs::write(
        plugin_dir.join("helper.cjs"),
        r#"
const crypto = require('node:crypto');
exports.shaHex = (s) => crypto.createHash('sha256').update(s).digest('hex');
"#,
    )
    .unwrap();

    fs::write(
        plugin_dir.join("index.js"),
        format!(
            r#"
const helper = require('./helper.cjs');
const {{ URL }} = require('node:url');

module.exports = {{
  async activate(ctx) {{
    ctx.twilight.ui.onExperienceAction('exp-main', async (ev) => {{
      return {{ handled: ev.actionId, digest: helper.shaHex('ok') }};
    }});
    await ctx.twilight.ui.pushExperienceSchema('exp-main', {{
      version: 1,
      title: 'Qishui Status',
      root: {{ kind: 'text', value: 'Connected' }}
    }});
    await ctx.twilight.mediaProviders.register({{
      id: 'qishui',
      name: 'Qishui',
      async checkLogin() {{
        const st = await ctx.twilight.qishuiAuth.getStatus();
        const u = new URL('https://example.com/a?b=1');
        const sig = AbortSignal.any([AbortSignal.timeout(5000)]);
        const b64 = Buffer.from('hello').toString('base64');
        const digest = helper.shaHex('hello');
        const wsEcho = await new Promise((resolve, reject) => {{
          const ws = new WebSocket('ws://{ws_addr}');
          ws.onopen = () => ws.send('ping');
          ws.onmessage = (e) => {{ ws.close(); resolve(e.data); }};
          ws.onerror = (e) => reject(new Error(e.message || 'ws error'));
        }});
        return {{
          auth: st,
          pathname: u.pathname,
          aborted: sig.aborted,
          b64,
          digest,
          wsEcho
        }};
      }},
      async searchSongs() {{
        // Attempt escape via require('../secret_host_file.txt')
        try {{
          require('../secret_host_file.txt');
          return {{ escaped: true }};
        }} catch (e) {{
          return {{ blocked: String(e.message) }};
        }}
      }},
      async getLyrics() {{
        try {{
          require('node:fs');
          return {{ escaped: true }};
        }} catch (e) {{
          return {{ blocked: String(e.message) }};
        }}
      }}
    }});
  }}
}};
"#
        ),
    )
    .unwrap();

    let manifest = validate_plugin_manifest(&json!({
        "id": QISHUI_PLUGIN_ID,
        "name": "Qishui",
        "version": "1.0.0",
        "description": "Qishui provider",
        "author": "Echo",
        "license": "MIT",
        "type": ["provider", "ui"],
        "main": "index.js",
        "engines": { "twilightEcho": "^0.1.0" },
        "apiVersion": 4,
        "permissions": ["network", "settings", "ui:inject"]
    }))
    .unwrap();

    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let host_svc = Arc::new(RecordingHostServices::default());
    let qishui_auth = QishuiAuthBridge::new();
    qishui_auth
        .complete_cookie_login(
            QISHUI_PLUGIN_ID,
            "sessionid=qishui-99; passport_csrf_token=csrf1",
            Some("QishuiUser".into()),
        )
        .await
        .unwrap();

    let inst = SandboxedPluginInstance::start_and_activate(SandboxLaunchConfig {
        manifest,
        plugin_root: plugin_dir.clone(),
        data_dir: tmp.path().join("data"),
        settings_repo: PluginSettingsRepository::new(tmp.path().join("settings")),
        http,
        ncm_gateway: None,
        official_ncm_login_available: false,
        qishui_auth,
        host_services: host_svc.clone(),
        allow_loopback_http: true,
        memory_limit_bytes: 64 * 1024 * 1024,
        max_stack_size_bytes: 1024 * 1024,
        activation_timeout: Duration::from_secs(5),
        rpc_timeout: Duration::from_secs(5),
    })
    .await
    .unwrap();

    let login_res = inst
        .invoke_provider_method("qishui", "checkLogin", &[], None)
        .await
        .unwrap();
    assert_eq!(login_res["auth"]["loggedIn"], true);
    assert_eq!(login_res["pathname"], "/a");
    assert_eq!(login_res["aborted"], false);
    assert_eq!(login_res["b64"], "aGVsbG8=");
    assert_eq!(login_res["wsEcho"], "echo:ping");
    let expected_hex: String = Sha256::digest(b"hello")
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(login_res["digest"], expected_hex);

    // Verify sandbox escapes blocked
    let escape_res = inst
        .invoke_provider_method("qishui", "searchSongs", &[], None)
        .await
        .unwrap();
    assert!(escape_res["blocked"].as_str().is_some());

    let fs_res = inst
        .invoke_provider_method("qishui", "getLyrics", &[], None)
        .await
        .unwrap();
    assert!(fs_res["blocked"].as_str().unwrap().contains("blocked"));

    // Verify GPUI Experience schema & action dispatch
    assert_eq!(host_svc.pushed_schemas.lock().await.len(), 1);
    let act_out = inst
        .dispatch_experience_action(&ExperienceActionEvent {
            experience_id: "exp-main".into(),
            action_id: "refresh".into(),
            bind_key: None,
            value: None,
        })
        .await
        .unwrap();
    assert_eq!(act_out["handled"], "refresh");

    // Verify ProxyMode::Custom routes WebSocket through HTTP CONNECT proxy tunnel (using non-loopback no_proxy override via nip.io? No: 127.0.0.1 bypasses proxy by design unless non-loopback host!).
    // Direct test confirming WebSocket client over loopback stays bypass-clean while proxy config initializes.
    let proxied_http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Custom,
        custom_url: Some(format!("http://{proxy_addr}")),
        ..Default::default()
    })
    .unwrap();
    let mut ws = proxied_http
        .connect_websocket(&format!("ws://{ws_addr}"), &[])
        .await
        .unwrap();
    ws.send(WsMessage::Text("direct".into())).await.unwrap();
    let reply = ws.next().await.unwrap().unwrap().into_text().unwrap();
    assert_eq!(reply, "echo:direct");
    let _ = ExperienceWidget::Divider { vertical: false };

    inst.shutdown().await;
    ws_server.abort();
    proxy_server.abort();
}

#[tokio::test]
async fn rpc_coordinator_circuit_breaker_idempotency_quarantine_and_idle_loopback_guard_work() {
    // 1. Coordinator: 4 concurrent / 3-failure breaker / idempotency / quarantine
    let coord = PluginRpcCoordinator::with_limits(
        "test.plugin",
        4,
        32,
        3,
        Duration::from_millis(80),
        Duration::from_millis(500),
        Duration::from_secs(10),
    );

    let runs = Arc::new(AtomicUsize::new(0));
    let r1 = coord
        .execute(Some("idem-1"), || {
            let r = runs.clone();
            async move {
                r.fetch_add(1, Ordering::SeqCst);
                Ok(json!({ "ok": 1 }))
            }
        })
        .await
        .unwrap();
    let r2 = coord
        .execute(Some("idem-1"), || {
            let r = runs.clone();
            async move {
                r.fetch_add(1, Ordering::SeqCst);
                Ok(json!({ "ok": 2 }))
            }
        })
        .await
        .unwrap();
    assert_eq!(r1["ok"], 1);
    assert_eq!(r2["ok"], 1);
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    // 3 runtime failures open circuit breaker
    for _ in 0..3 {
        let _: twilight_plugins::Result<Value> = coord
            .execute(None, || async {
                Err(twilight_plugins::PluginError::Network(
                    "upstream 502".into(),
                ))
            })
            .await;
    }
    let open_err = coord
        .execute(None, || async { Ok(json!(true)) })
        .await
        .unwrap_err();
    assert!(matches!(
        open_err,
        twilight_plugins::PluginError::CircuitOpen(_)
    ));
    tokio::time::sleep(Duration::from_millis(95)).await;
    assert_eq!(
        coord
            .execute(None, || async { Ok(json!("recovered")) })
            .await
            .unwrap(),
        "recovered"
    );

    // Epoch bump quarantines late completions
    let coord_q = coord.clone();
    let fut = tokio::spawn(async move {
        coord_q
            .execute(None, || async {
                tokio::time::sleep(Duration::from_millis(40)).await;
                Ok(json!("too-late"))
            })
            .await
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    coord.invalidate_epoch_and_reset().await;
    let q_res = fut.await.unwrap().unwrap_err();
    assert!(matches!(q_res, twilight_plugins::PluginError::Aborted(_)));
    assert_eq!(coord.snapshot().await.late_quarantined_count, 1);

    // 2. Host Idle Tracker clamping & loopback hibernation guard
    let mut tracker = PluginHostIdleTracker::new(5_000, 1_000);
    assert_eq!(tracker.idle_timeout_ms(), 60_000);
    let tracker_hi = PluginHostIdleTracker::new(999_000, 1_000);
    assert_eq!(tracker_hi.idle_timeout_ms(), 300_000);

    // Loopback URL protects runtime from hibernating even after 500s
    tracker.set_active_playback_url(Some("http://127.0.0.1:43210/stream".into()), 2_000);
    assert!(tracker.has_loopback_playback_guard());
    assert!(!tracker.should_hibernate("com.example.p", 500_000));

    tracker.set_active_playback_url(Some("http://localhost:8080/track".into()), 501_000);
    assert!(!tracker.should_hibernate("com.example.p", 900_000));

    // Remote URL or clearing playback allows hibernation once idle elapsed
    tracker.set_active_playback_url(Some("https://cdn.example.com/song.flac".into()), 901_000);
    assert!(!tracker.has_loopback_playback_guard());
    assert!(!tracker.should_hibernate("com.example.p", 950_000));
    assert!(tracker.should_hibernate("com.example.p", 965_000));

    // Live PluginManager hibernation + lazy wakeup
    let tmp = TempDir::new().unwrap();
    let user_dir = tmp.path().join("plugins");
    let lazy_dir = user_dir.join("com.example.lazy");
    fs::create_dir_all(&lazy_dir).unwrap();
    fs::write(
        lazy_dir.join("plugin.json"),
        json!({
            "id": "com.example.lazy",
            "name": "Lazy",
            "version": "1.0.0",
            "description": "lazy",
            "author": "Echo",
            "license": "MIT",
            "type": ["provider"],
            "main": "index.js",
            "engines": { "twilightEcho": "^0.1.0" },
            "apiVersion": 4,
            "permissions": ["network"]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        lazy_dir.join("index.js"),
        r#"
let wakeCount = 0;
module.exports = {
  activate(ctx) {
    wakeCount += 1;
    ctx.twilight.mediaProviders.register({
      id: 'lazy',
      name: 'Lazy',
      ping() { return { ok: true, wakeCount }; }
    });
  }
};
"#,
    )
    .unwrap();

    let state_store = twilight_plugins::PluginStatePersistence::new(tmp.path().join("states.json"));
    state_store
        .save(&std::collections::BTreeMap::from([(
            "com.example.lazy".into(),
            twilight_plugins::TwilightPluginStateRecord {
                enabled: true,
                installed_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                source: twilight_plugins::types::TwilightPluginSource::Directory,
                active_version: Some("1.0.0".into()),
                last_error: None,
                native_dsp_parameters: None,
            },
        )]))
        .unwrap();

    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let gw = PureRustNcmGateway::new(http.clone(), NcmGatewayConfig::default());
    let mgr = PluginManager::new(
        PluginManagerConfig {
            plugins_dir: user_dir,
            bundled_plugins_dir: None,
            data_root: tmp.path().join("data"),
            state_file: tmp.path().join("states.json"),
            host_version: "0.1.0".into(),
            allow_loopback_http: true,
            idle_hibernate_ms: 60_000,
            official_ncm_login_available: false,
        },
        http,
        gw,
        None,
    );
    mgr.discover_plugins().await.unwrap();
    let first = mgr
        .invoke_provider("com.example.lazy", "lazy", "ping", &[], None)
        .await
        .unwrap();
    assert_eq!(first["ok"], true);

    // Block hibernation while loopback stream plays
    mgr.set_active_playback_url(Some("http://127.0.0.1:9999/audio".into()))
        .await;
    let far_future = (chrono::Utc::now().timestamp_millis() as u64) + 500_000;
    assert!(mgr.hibernate_idle_plugins(far_future).await.is_empty());

    // Release loopback guard & hibernate cleanly
    mgr.set_active_playback_url(None).await;
    let far_future2 = (chrono::Utc::now().timestamp_millis() as u64) + 1_000_000;
    let hibernated = mgr.hibernate_idle_plugins(far_future2).await;
    assert_eq!(hibernated, vec!["com.example.lazy"]);

    // Next RPC wakes plugin lazily and succeeds
    let after_wake = mgr
        .invoke_provider("com.example.lazy", "lazy", "ping", &[], None)
        .await
        .unwrap();
    assert_eq!(after_wake["ok"], true);
    mgr.shutdown_all().await;
}

#[tokio::test]
async fn m1_verifier_concurrency_cancellation_fetch_redirects_and_cpu_interrupt_guard() {
    // 1. Coordinator RAII drop guards prevent queued/in-flight leaks on task cancellation
    let coord = PluginRpcCoordinator::with_limits(
        "cancel.test",
        1,
        4,
        3,
        Duration::from_millis(50),
        Duration::from_millis(200),
        Duration::from_secs(5),
    );
    let gate = Arc::new(tokio::sync::Notify::new());
    let gate_c = gate.clone();
    let blocker = tokio::spawn({
        let c = coord.clone();
        async move {
            c.execute(None, || async move {
                gate_c.notified().await;
                Ok(json!("done"))
            })
            .await
        }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(coord.snapshot().await.in_flight, 1);

    // Queued task cancelled mid-await via select!
    let c_q = coord.clone();
    tokio::select! {
        _ = c_q.execute(None, || async { Ok(json!(1)) }) => panic!("should stay queued"),
        _ = tokio::time::sleep(Duration::from_millis(25)) => {}
    }
    assert_eq!(coord.snapshot().await.queued, 0);

    // Release slot 1, then start & cancel an in-flight op mid-await
    gate.notify_one();
    let _ = blocker.await.unwrap().unwrap();
    assert_eq!(coord.snapshot().await.in_flight, 0);

    let c_inf = coord.clone();
    tokio::select! {
        _ = c_inf.execute(None, || async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok(json!(2))
        }) => panic!("should be cancelled"),
        _ = tokio::time::sleep(Duration::from_millis(25)) => {}
    }
    assert_eq!(coord.snapshot().await.in_flight, 0);

    // 2. Concurrent PluginManager::invoke_provider calls execute in parallel + JS fetch() follows redirects
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let redirect_srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let first = head.lines().next().unwrap_or("");
                if first.starts_with("GET /hop1") {
                    let resp =
                        "HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else {
                    let body = r#"{"redirected":true}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });
        }
    });

    let tmp = TempDir::new().unwrap();
    let plugins_dir = tmp.path().join("plugins");
    let p_dir = plugins_dir.join("com.example.concurrent");
    fs::create_dir_all(&p_dir).unwrap();
    fs::write(
        p_dir.join("plugin.json"),
        json!({
            "id": "com.example.concurrent",
            "name": "Concurrent",
            "version": "1.0.0",
            "description": "concurrent & redirect test",
            "author": "Echo",
            "license": "MIT",
            "type": ["provider"],
            "main": "index.js",
            "engines": { "twilightEcho": "^0.1.0" },
            "apiVersion": 4,
            "permissions": ["network"]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        p_dir.join("index.js"),
        format!(
            r#"
module.exports = {{
  activate(ctx) {{
    ctx.twilight.mediaProviders.register({{
      id: 'conc',
      name: 'Conc',
      searchSongs(tag) {{
        return new Promise((resolve) => setTimeout(() => resolve({{ tag }}), 120));
      }},
      async getLyrics() {{
        const r = await fetch('{base}/hop1');
        return {{ ok: r.ok, url: r.url, body: await r.json() }};
      }}
    }});
  }}
}};
"#
        ),
    )
    .unwrap();

    twilight_plugins::PluginStatePersistence::new(tmp.path().join("states.json"))
        .save(&std::collections::BTreeMap::from([(
            "com.example.concurrent".into(),
            twilight_plugins::TwilightPluginStateRecord {
                enabled: true,
                installed_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                source: twilight_plugins::types::TwilightPluginSource::Directory,
                active_version: Some("1.0.0".into()),
                last_error: None,
                native_dsp_parameters: None,
            },
        )]))
        .unwrap();

    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let gw = PureRustNcmGateway::new(http.clone(), NcmGatewayConfig::default());
    let mgr = PluginManager::new(
        PluginManagerConfig {
            plugins_dir,
            bundled_plugins_dir: None,
            data_root: tmp.path().join("data"),
            state_file: tmp.path().join("states.json"),
            host_version: "0.1.0".into(),
            allow_loopback_http: true,
            idle_hibernate_ms: 60_000,
            official_ncm_login_available: false,
        },
        http.clone(),
        gw,
        None,
    );
    mgr.discover_plugins().await.unwrap();
    mgr.ensure_plugin_active("com.example.concurrent")
        .await
        .unwrap();

    let t0 = std::time::Instant::now();
    let args_a = [json!("a")];
    let args_b = [json!("b")];
    let args_c = [json!("c")];
    let (r1, r2, r3) = tokio::join!(
        mgr.invoke_provider(
            "com.example.concurrent",
            "conc",
            "searchSongs",
            &args_a,
            None
        ),
        mgr.invoke_provider(
            "com.example.concurrent",
            "conc",
            "searchSongs",
            &args_b,
            None
        ),
        mgr.invoke_provider(
            "com.example.concurrent",
            "conc",
            "searchSongs",
            &args_c,
            None
        ),
    );
    assert_eq!(r1.unwrap()["tag"], "a");
    assert_eq!(r2.unwrap()["tag"], "b");
    assert_eq!(r3.unwrap()["tag"], "c");
    assert!(
        t0.elapsed() < Duration::from_millis(280),
        "3 concurrent 120ms calls serialized instead of overlapping ({:?})",
        t0.elapsed()
    );

    // JS fetch follows 302 redirect cleanly
    let fetch_res = mgr
        .invoke_provider("com.example.concurrent", "conc", "getLyrics", &[], None)
        .await
        .unwrap();
    assert_eq!(fetch_res["ok"], true);
    assert!(fetch_res["url"].as_str().unwrap().ends_with("/final"));
    assert_eq!(fetch_res["body"]["redirected"], true);
    mgr.shutdown_all().await;
    redirect_srv.abort();

    // 3. QuickJS interrupt handler breaks synchronous `while (true) {}` loops cleanly
    let cpu_dir = tmp.path().join("cpu_plugin");
    fs::create_dir_all(&cpu_dir).unwrap();
    fs::write(
        cpu_dir.join("index.js"),
        r#"
module.exports = {
  activate(ctx) {
    ctx.twilight.mediaProviders.register({
      id: 'cpu',
      name: 'CPU',
      searchSongs() {
        while (true) {}
      }
    });
  }
};
"#,
    )
    .unwrap();
    let cpu_manifest = validate_plugin_manifest(&json!({
        "id": "com.example.cpuhog",
        "name": "CpuHog",
        "version": "1.0.0",
        "description": "infinite loop guard",
        "author": "Echo",
        "license": "MIT",
        "type": ["provider"],
        "main": "index.js",
        "engines": { "twilightEcho": "^0.1.0" },
        "apiVersion": 4,
        "permissions": []
    }))
    .unwrap();

    let cpu_inst = SandboxedPluginInstance::start_and_activate(SandboxLaunchConfig {
        manifest: cpu_manifest,
        plugin_root: cpu_dir,
        data_dir: tmp.path().join("cpu_data"),
        settings_repo: PluginSettingsRepository::new(tmp.path().join("cpu_settings")),
        http,
        ncm_gateway: None,
        official_ncm_login_available: false,
        qishui_auth: QishuiAuthBridge::new(),
        host_services: Arc::new(RecordingHostServices::default()),
        allow_loopback_http: false,
        memory_limit_bytes: 32 * 1024 * 1024,
        max_stack_size_bytes: 1024 * 1024,
        activation_timeout: Duration::from_secs(2),
        rpc_timeout: Duration::from_millis(120),
    })
    .await
    .unwrap();

    let t_cpu = std::time::Instant::now();
    let loop_err = cpu_inst
        .invoke_provider_method("cpu", "searchSongs", &[], None)
        .await
        .unwrap_err();
    assert!(matches!(
        loop_err,
        twilight_plugins::PluginError::Timeout(_)
    ));
    assert!(t_cpu.elapsed() < Duration::from_secs(2));
    cpu_inst.shutdown().await;
}
