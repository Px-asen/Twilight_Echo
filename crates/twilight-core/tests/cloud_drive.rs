use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    cloud_drive::{Access, Board, Session, Task, safe_filename},
    tae::Engine,
    twilight_plugins::{
        INTERNAL_NCM_PLUGIN_ID as PLUGIN, NcmGatewayConfig,
        proxy::{ProxyConfig, ProxyMode},
    },
};

fn wav() -> Vec<u8> {
    let n = 2 * 48000u32;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(48000u32.to_le_bytes());
    b.extend(96000u32.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    b.resize(44 + n as usize, 0);
    b
}
#[derive(Default)]
struct Events {
    mix: AtomicBool,
    paths: Mutex<Vec<String>>,
    nos: Mutex<Vec<Vec<u8>>>,
    pages: AtomicUsize,
    skip_bytes: AtomicBool,
    slow: AtomicBool,
    bad: AtomicBool,
    deny_publish: AtomicBool,
    pause_authorization: AtomicBool,
    authorizing: tokio::sync::Notify,
    aborted_authorization: tokio::sync::Notify,
}
async fn endpoint() -> (String, Arc<Events>, tokio::task::JoinHandle<()>) {
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", tcp.local_addr().unwrap());
    let addr = base.clone();
    let events = Arc::new(Events::default());
    let log = events.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = tcp.accept().await {
            let log = log.clone();
            let base = addr.clone();
            tokio::spawn(async move {
                let mut raw = vec![];
                let mut buf = [0u8; 8192];
                let end = loop {
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 || raw.len() > 65536 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                };
                let headers = String::from_utf8_lossy(&raw[..end]).into_owned();
                let path = headers.split_whitespace().nth(1).unwrap().to_string();
                let lower = headers.to_lowercase();
                let length = lower
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: "))
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                while raw.len() < end + length {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                log.paths.lock().unwrap().push(path.clone());
                let mut extra = String::new();
                let mut code = 200;
                let mut bytes = None;
                let value = if path.contains("/login/qrcode/client/login") {
                    extra = "Set-Cookie: MUSIC_U=fixture-session; Path=/\r\n".into();
                    json!({"code":803})
                } else if path.contains("/w/nuser/account/get") {
                    json!({"code":200,"profile":{"userId":1234,"nickname":"测试云盘","signature":"","follows":0,"followeds":0}})
                } else if path.contains("/v1/cloud/get") {
                    let page = log.pages.fetch_add(1, Ordering::SeqCst);
                    let n = if page == 0 { 50 } else { 2 };
                    json!({"code":200,"count":52,"hasMore":page==0,"data":(0..n).map(|i|{let j=if page==0{i}else{50+i};json!({"songId":4000+j,"fileName":format!("Cloud {j:02}.wav"),"addTime":1718000000000i64,"fileSize":96044,"simpleSong":{"id":if j==51{101}else{100+j},"name":format!("Station {j:02}"),"dt":1000,"ar":[{"id":10,"name":"Cloud pilot"}],"al":{"id":2,"name":"Cloud disc"}}})}).collect::<Vec<_>>()})
                } else if path.contains("/song/enhance/player/url") && log.mix.load(Ordering::Acquire) {
                    json!({"code":200,"data":[{"code":200,"url":format!("{base}/stream.wav"),"type":"wav","size":2112044,"expi":900,"br":768000}]})
                } else if path.contains("/song/enhance/player/url") {
                    json!({"code":200,"data":[{"code":200,"url":"http://cloud-audio.example/stream.wav","type":"wav","size":96044,"expi":900,"br":768000}]})
                } else if path.contains("/stream.wav") {
                    if log.mix.load(Ordering::Acquire) && !lower.contains("range: bytes=") {
                        let mut audio = wav();
                        audio.truncate(44);
                        for i in 0..22 * 48000 {
                            let t = f64::from(i) / 48000.;
                            let beat = t % 0.5;
                            let phase = std::f64::consts::TAU * t;
                            let sample = if beat < 0.035 {
                                (-120. * beat).exp() * (0.82 * (110. * phase).sin() + 0.3 * (1760. * phase).sin())
                            } else {
                                0.04 * (220. * phase).sin()
                            };
                            audio.extend(((sample * 32767.) as i16).to_le_bytes());
                        }
                        let len = audio.len() as u32;
                        audio[4..8].copy_from_slice(&(len - 8).to_le_bytes());
                        audio[40..44].copy_from_slice(&(len - 44).to_le_bytes());
                        let hdr = format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nContent-Type: audio/wav\r\nConnection: close\r\n\r\n");
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&audio).await;
                        return;
                    }
                    let song = wav();
                    let range = lower
                        .lines()
                        .find_map(|l| l.strip_prefix("range: bytes="))
                        .unwrap();
                    let (a, b) = range.split_once('-').unwrap();
                    let start = a.parse::<usize>().unwrap();
                    let end = b.parse::<usize>().unwrap().min(song.len() - 1);
                    extra = format!(
                        "Content-Range: bytes {start}-{end}/{}\r\nContent-Type: audio/wav\r\n",
                        song.len()
                    );
                    bytes = Some(song[start..=end].to_vec());
                    code = 206;
                    Value::Null
                } else if path.contains("/eapi/cloud/upload/check") {
                    if log.pause_authorization.load(Ordering::Acquire) {
                        log.authorizing.notify_one();
                        if matches!(sock.read(&mut buf).await, Ok(0)) {
                            log.aborted_authorization.notify_one();
                        }
                        return;
                    }
                    json!({"code":200,"songId":"checking","needUpload":!log.skip_bytes.load(Ordering::SeqCst)})
                } else if path.contains("/nos/token/alloc") {
                    json!({"code":200,"result":{"token":"fixture-storage-grant","objectKey":"bucket/object","resourceId":"fixture-resource"}})
                } else if path.starts_with("/lbs?") {
                    json!({"upload":[base]})
                } else if path.contains("/jd-musicrep-privatecloud-audio-public/") {
                    assert!(lower.contains("x-nos-token: fixture-storage-grant"));
                    assert!(!lower.contains("cookie:"));
                    log.nos
                        .lock()
                        .unwrap()
                        .push(raw[end..end + length].to_vec());
                    json!({"status":200})
                } else if path.contains("/eapi/upload/cloud/info/v2") {
                    json!({"code":200,"songId":"saved"})
                } else if path.contains("/eapi/cloud/pub/v2") {
                    json!({"code":if log.deny_publish.load(Ordering::SeqCst){403}else{200}})
                } else if path.contains("/cloud/dowonload") {
                    json!({"code":200,"data":{"url":format!("{base}/redirect")}})
                } else if path == "/redirect" {
                    assert!(!lower.contains("cookie:"));
                    code = 302;
                    extra = "Location: /bytes\r\n".into();
                    Value::Null
                } else if path == "/bytes" {
                    assert!(!lower.contains("cookie:"));
                    if log.bad.load(Ordering::SeqCst) {
                        code = 503;
                        Value::Null
                    } else if log.slow.load(Ordering::SeqCst) {
                        let _=sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8192\r\nConnection: close\r\n\r\n").await;
                        let _ = sock.write_all(&[b'a'; 2048]).await;
                        tokio::time::sleep(Duration::from_secs(8)).await;
                        return;
                    } else {
                        bytes = Some(wav());
                        Value::Null
                    }
                } else {
                    json!({"code":200})
                };
                let payload = bytes.unwrap_or_else(|| value.to_string().into_bytes());
                let hdr = format!(
                    "HTTP/1.1 {code} Response\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
                    payload.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&payload).await;
            });
        }
    });
    (base, events, task)
}
async fn wait_for(b: &Board, id: &str, ready: impl Fn(&Task) -> bool) -> Task {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Some(t) = b
                .snapshot()
                .tasks
                .into_iter()
                .find(|t| t.id == id && ready(t))
            {
                return t;
            }
            tokio::time::sleep(Duration::from_millis(15)).await
        }
    })
    .await
    .expect("cloud transfer did not reach expected state")
}
async fn fixture(root: &tempfile::TempDir, engine: Arc<Engine>) -> (Arc<TwilightRuntime>, Arc<Events>, tokio::task::JoinHandle<()>) {
    let bundled = root.path().join("bundled");
    let dest = bundled.join(PLUGIN);
    fs::create_dir_all(&dest).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins/ncm-provider");
    for f in ["index.mjs", "plugin.json"] {
        fs::copy(source.join(f), dest.join(f)).unwrap();
    }
    let (base, events, server) = endpoint().await;
    let mut cfg = TwilightRuntimeConfig::isolated(
        root.path().join("profile"),
        Some(engine),
    );
    cfg.bundled_plugins_dir = Some(bundled);
    cfg.allow_loopback_http = true;
    cfg.ncm_gateway_config = NcmGatewayConfig {
        domain: base.clone(),
        api_domain: base.clone(),
        xeapi_domain: base.clone(),
        clientlog_domain: base.clone(),
        nos_upload_domain: base.clone(),
        allow_loopback_http: true,
        ..Default::default()
    };
    cfg.proxy = Some(ProxyConfig {
        mode: ProxyMode::Custom,
        custom_url: Some(base.clone()),
        no_proxy: Some("127.0.0.1,localhost".into()),
        ..Default::default()
    });
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled(PLUGIN, true).await.unwrap();
    assert!(matches!(Session::open(&rt).await.unwrap(), Access::Guest));
    let reply = rt
        .plugin_manager()
        .invoke_provider(PLUGIN, "ncm", "checkQrLogin", &[json!("fixture-key")], None)
        .await
        .unwrap();
    assert_eq!(reply["code"], 803);
    (rt, events, server)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bundled_ncm_automix_uses_managed_files_but_retains_queue_uris() {
    use twilight_core::tae::AutoMixMode;
    for mode in [AutoMixMode::SmartTransition, AutoMixMode::AiDJ] {
        check_ncm_automix(mode).await;
    }
}

async fn check_ncm_automix(mode: twilight_core::tae::AutoMixMode) {
    use twilight_core::{NcmPlaybackQuality, tae::OutputBackend};
    let root = tempfile::tempdir().unwrap();
    let engine = Arc::new(Engine::new().unwrap());
    let (rt, events, server) = fixture(&root, engine.clone()).await;
    events.mix.store(true, Ordering::Release);
    let settings = rt.app().update_settings(|s| {
        s.audio_output = OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.ncm_playback_quality = NcmPlaybackQuality::Lossless;
        s.auto_mix_mode = mode;
        s.auto_mix_stem_mode = "auto".into();
    }).unwrap();
    let coord = rt.app().playback();
    let config = twilight_core::tae::OutputConfig {
        output: settings.audio_output.clone(),
        device_id: settings.audio_device.clone(),
        ..Default::default()
    };
    engine.set_output_backend(&config.output).unwrap();
    engine.set_output_device(&config.device_id).unwrap();
    coord.apply_output_config(config).unwrap();
    let Access::Ready(s) = Session::open(&rt).await.unwrap() else { panic!("login") };
    let first = s.page(&rt, 0).await.unwrap();
    s.play(&rt, &first.items[..2], 0, Arc::new(AtomicBool::new(false))).await.unwrap();
    let start = std::time::Instant::now();
    let next_source = loop {
        engine.pull_bridge_audio(512).unwrap();
        coord.tick(chrono::Utc::now().timestamp_millis()).unwrap();
        let info = engine.playback_info().unwrap();
        let snap = coord.automix_snapshot(&settings, Some(&info));
        if matches!(snap.phase.as_str(), "ready" | "mixing" | "completed") {
            assert!(info.source.starts_with("twilight-provider://audio/"));
            let next = info.upcoming_track.unwrap().source;
            assert!(next.starts_with("twilight-provider://audio/"));
            assert_ne!(next, info.source);
            break next;
        }
        assert!(start.elapsed() < Duration::from_secs(25), "{snap:?}, preload={}", info.preload_ready);
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    // A prepared plan can still fall back to an ordinary gapless handoff.
    // Drive the decoder through the boundary and require actual mixed output.
    let start = std::time::Instant::now();
    let mut mixed_seconds = 0_f64;
    loop {
        engine.pull_bridge_audio(1024).unwrap();
        coord.tick(chrono::Utc::now().timestamp_millis()).unwrap();
        let info = engine.playback_info().unwrap();
        if info.auto_mix_state == "mixing" {
            mixed_seconds = mixed_seconds.max(info.auto_mix_output_seconds);
        }
        if info.source == next_source {
            assert!(mixed_seconds > 0., "{mode:?} advanced without mixing");
            eprintln!("{mode:?}: {mixed_seconds:.3}s of mixed output before handoff");
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20),
            "{mode:?} stalled at {}: {} ({})", info.position, info.auto_mix_state, info.auto_mix_reason);
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let cache = rt.app().paths().cache_dir.join("ncm-cache");
    for id in ["100", "101"] {
        let key = twilight_core::twilight_plugins::canonicalize_cdn_asset_key(
            id, "lossless", "https://audio.example/stream.wav",
        );
        assert!(cache.join(key).is_file(), "missing lossless file for {id}");
    }
    coord.stop().unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bundled_provider_cloud_queue_upload_download_cancel_and_account_fences() {
    let root = tempfile::tempdir().unwrap();
    let (rt, events, server) = fixture(&root, Arc::new(Engine::new().unwrap())).await;
    let Access::Ready(s) = Session::open(&rt).await.unwrap() else {
        panic!("QR login did not open a session")
    };
    let mut first = s.page(&rt, 0).await.unwrap();
    assert_eq!(
        (
            first.total,
            first.items.len(),
            first.next_offset,
            first.has_more
        ),
        (52, 50, 50, true)
    );
    let next = s.page(&rt, first.next_offset).await.unwrap();
    assert_eq!(next.items.len(), 2);
    assert!(!next.has_more);
    first.items.extend(next.items);
    let state = s
        .play(&rt, &first.items, 51, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    let win = state.window.unwrap();
    let cur = win.current.unwrap();
    assert_eq!(
        (win.queue.total, cur.position, cur.track_id.as_str()),
        (52, 51, "ncm:101")
    );
    let rows =
        twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &win.queue.id, 0, 52)
            .unwrap();
    assert_eq!(rows.items[1].track_id, rows.items[51].track_id);
    assert_ne!(rows.items[1].entry_id, rows.items[51].entry_id);
    assert!(rows.items.iter().all(|r| {
        !r.snapshot_json
            .as_deref()
            .unwrap()
            .contains("cloud-audio.example")
    }));

    let board = Arc::new(Board::default());
    board.bind(Some(&s));
    let src = root.path().join("私人录音.wav");
    fs::write(&src, wav()).unwrap();
    let unsupported = root.path().join("note.txt");
    fs::write(&unsupported, b"ignored").unwrap();
    assert!(board.select(&s, vec![src.clone(); 21]).is_err());
    board.select(&s, vec![src.clone(), unsupported]).unwrap();
    let selected = board.snapshot();
    assert_eq!(selected.files.len(), 1);
    assert!(
        !serde_json::to_string(&selected)
            .unwrap()
            .contains("profile")
    );
    let id = board
        .upload(rt.clone(), s.clone(), &selected.files[0].handle)
        .await
        .unwrap();
    let t = wait_for(&board, &id, |t| !t.active()).await;
    assert_eq!(t.stage, "completed", "{:?}", t.error);
    assert_eq!(board.snapshot().uploads_completed, 1);
    assert!(board.snapshot().files.is_empty());
    assert_eq!(events.nos.lock().unwrap().as_slice(), &[wav()]);
    events.skip_bytes.store(true, Ordering::SeqCst);
    events.deny_publish.store(true, Ordering::SeqCst);
    board.select(&s, vec![src.clone()]).unwrap();
    let h = board.snapshot().files[0].handle.clone();
    events.pause_authorization.store(true, Ordering::Release);
    let pending = board.upload(rt.clone(), s.clone(), &h).await.unwrap();
    tokio::time::timeout(Duration::from_secs(8), events.authorizing.notified())
        .await
        .expect("provider reached real upstream authorization");
    assert!(board.cancel(&pending));
    assert_eq!(
        wait_for(&board, &pending, |t| !t.active()).await.stage,
        "cancelled"
    );
    tokio::time::timeout(
        Duration::from_secs(8),
        events.aborted_authorization.notified(),
    )
    .await
    .expect("cancel must release upstream HTTP socket");
    events.pause_authorization.store(false, Ordering::Release);
    let id = board.upload(rt.clone(), s.clone(), &h).await.unwrap();
    let t = wait_for(&board, &id, |t| !t.active()).await;
    assert_eq!(t.stage, "failed", "{:?}", t.error);
    assert_eq!(board.snapshot().files.len(), 1);
    events.deny_publish.store(false, Ordering::SeqCst);
    let id = board.upload(rt.clone(), s.clone(), &h).await.unwrap();
    assert_eq!(
        wait_for(&board, &id, |t| !t.active()).await.stage,
        "completed"
    );
    assert_eq!(
        events.nos.lock().unwrap().len(),
        1,
        "server reuse should not resend bytes"
    );

    let dir = root.path().join("downloads");
    fs::create_dir(&dir).unwrap();
    let target = dir.join("saved.wav");
    fs::write(&target, b"old").unwrap();
    let song = &first.items[0];
    events.slow.store(true, Ordering::SeqCst);
    let id = board
        .download(rt.clone(), s.clone(), song, target.clone())
        .await
        .unwrap();
    let mid = wait_for(&board, &id, |t| t.bytes > 0).await;
    assert_eq!(mid.percent(), Some(25));
    assert!(
        board
            .download(rt.clone(), s.clone(), song, target.clone())
            .await
            .is_err()
    );
    assert!(board.cancel(&id));
    assert_eq!(
        wait_for(&board, &id, |t| !t.active()).await.stage,
        "cancelled"
    );
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(dir.read_dir().unwrap().count(), 1);
    events.slow.store(false, Ordering::SeqCst);
    events.bad.store(true, Ordering::SeqCst);
    let id = board
        .download(rt.clone(), s.clone(), song, target.clone())
        .await
        .unwrap();
    assert_eq!(wait_for(&board, &id, |t| !t.active()).await.stage, "failed");
    assert_eq!(fs::read(&target).unwrap(), b"old");
    events.bad.store(false, Ordering::SeqCst);
    let id = board
        .download(rt.clone(), s.clone(), song, target.clone())
        .await
        .unwrap();
    assert_eq!(
        wait_for(&board, &id, |t| !t.active()).await.stage,
        "completed"
    );
    assert_eq!(fs::read(&target).unwrap(), wav());
    assert_eq!(dir.read_dir().unwrap().count(), 1);
    assert_eq!(safe_filename("NUL.wav"), "网易云云盘歌曲.wav");
    board.select(&s, vec![src.clone()]).unwrap();
    let h = board.snapshot().files[0].handle.clone();
    board.remove(&h);
    assert!(board.snapshot().files.is_empty());
    board.select(&s, vec![src]).unwrap();
    let expired = board.snapshot().files[0].handle.clone();
    rt.plugin_manager()
        .invoke_provider(PLUGIN, "ncm", "logout", &[], None)
        .await
        .unwrap();
    assert!(s.page(&rt, 0).await.is_err());
    assert!(board.upload(rt.clone(), s.clone(), &expired).await.is_err());
    assert!(matches!(Session::open(&rt).await.unwrap(), Access::Guest));
    board.bind(None);
    assert!(board.snapshot().files.is_empty());
    assert!(
        events
            .paths
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.contains("/eapi/cloud/dowonload"))
    );
    server.abort();
    rt.shutdown_async().await.unwrap();
}
