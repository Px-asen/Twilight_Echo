use super::*;
use twilight_core::twilight_db::queue::QueueInsertItem;
use twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID as ID;

// Mono 48 kHz, 16-bit verbatim subframes. Each block has a distinct level,
// and the 256 KiB and 512 KiB boundaries both split an encoded frame.
const BLOCKS: u8 = 90;
const SAMPLES: usize = 4096;
const PAGE: usize = 256 * 1024;

fn flac() -> Vec<u8> {
    verbatim_flac(48_000, SAMPLES, 1, BLOCKS)
}

fn verbatim_flac(rate: u32, samples: usize, channels: u8, blocks: u8) -> Vec<u8> {
    let mut b = b"fLaC\x80\0\0\x22".to_vec();
    let mut info = [0u8; 34];
    info[..2].copy_from_slice(&(samples as u16).to_be_bytes());
    info[2..4].copy_from_slice(&(samples as u16).to_be_bytes());
    let format = (rate << 12) | (u32::from(channels - 1) << 9) | (15 << 4);
    info[10..14].copy_from_slice(&format.to_be_bytes());
    info[14..18].copy_from_slice(&(u32::from(blocks) * samples as u32).to_be_bytes());
    b.extend(info);
    let code = match samples {
        4096 => 0xc0,
        4608 => 0x50,
        _ => unreachable!(),
    };
    for k in 0..blocks {
        let start = b.len();
        b.extend([0xff, 0xf8, code, (channels - 1) << 4, k]);
        let mut header_crc = 0u8;
        for &v in &b[start..] {
            header_crc ^= v;
            for _ in 0..8 {
                header_crc = (header_crc << 1) ^ if header_crc & 0x80 != 0 { 7 } else { 0 };
            }
        }
        b.push(header_crc);
        for _ in 0..channels {
            b.push(2);
            for _ in 0..samples {
                b.extend([k + 1, 0]);
            }
        }
        b.extend(frame_crc(&b[start..]));
    }
    b
}

fn frame_crc(bytes: &[u8]) -> [u8; 2] {
    let mut crc = 0u16;
    for &v in bytes {
        crc ^= u16::from(v) << 8;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x8000 != 0 { 0x8005 } else { 0 };
        }
    }
    crc.to_be_bytes()
}

pub(super) async fn inject_fault(
    socket: &mut tokio::net::TcpStream,
    uri: &str,
    start: usize,
    bytes: &[u8],
    events: &Mutex<Vec<String>>,
) -> bool {
    let key = format!("{}:{start}", uri.split_once('?').unwrap().1);
    let first = {
        let mut events = events.lock().unwrap();
        let first = !events.contains(&key);
        events.push(key);
        first
    };
    if uri.ends_with("?expired") && start == PAGE || uri.ends_with("?denied") {
        socket
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        return true;
    }
    if uri.ends_with("?waiting") {
        let mut buf = [0; 1];
        let _ = socket.read(&mut buf).await;
        events.lock().unwrap().push("disconnected".into());
        return true;
    }
    if uri.ends_with("?corrupt-once") && start == PAGE && first {
        // HTTP length, range and frame CRC all check out. Only the decoder
        // can reject this reserved subframe type at sample 22 * 4608.
        let frame_bytes = 6 + 2 * (1 + 4608 * 2) + 2;
        let frame = 42 + 22 * frame_bytes - start;
        let mut body = bytes[start..start + PAGE].to_vec();
        body[frame + 6] = 4;
        let end = frame + frame_bytes - 2;
        let crc = frame_crc(&body[frame..end]);
        body[end..end + 2].copy_from_slice(&crc);
        let header = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {PAGE}\r\nConnection: close\r\n\r\n",
            start + PAGE - 1, bytes.len()
        );
        socket.write_all(header.as_bytes()).await.unwrap();
        socket.write_all(&body).await.unwrap();
        return true;
    }
    if uri.ends_with("?changed") && start == 0 {
        let header = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Range: bytes 0-{}/{}\r\nContent-Length: {PAGE}\r\nConnection: close\r\n\r\n",
            PAGE - 1,
            bytes.len()
        );
        let mut body = bytes[..PAGE].to_vec();
        body[PAGE - 1] ^= 1;
        socket.write_all(header.as_bytes()).await.unwrap();
        socket.write_all(&body).await.unwrap();
        return true;
    }
    if uri.ends_with("?old-signed") && start == PAGE && first {
        let header = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {PAGE}\r\nConnection: close\r\n\r\n",
            start + PAGE - 1,
            bytes.len()
        );
        socket.write_all(header.as_bytes()).await.unwrap();
        socket.write_all(&bytes[start..start + 1024]).await.unwrap();
        return true;
    }
    if uri.ends_with("?old-signed") && start == 2 * PAGE
        || uri.contains("unavailable") && start == PAGE
    {
        socket
            .write_all(
                b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        return true;
    }
    false
}

struct Fixture {
    _temp: tempfile::TempDir,
    rt: Arc<TwilightRuntime>,
    engine: Arc<Engine>,
    requests: Arc<Mutex<Vec<String>>>,
    log: std::path::PathBuf,
    server: tokio::task::JoinHandle<()>,
}

fn ncm_item(id: u32) -> QueueInsertItem {
    QueueInsertItem {
        track_id: format!("ncm:{id}"),
        snapshot_json: Some(
            json!({
                "id":format!("ncm:{id}"), "ncmSongId":id, "source":"ncm", "duration":7.68,
                "playlistSourceSnapshot":true,
                "nativeProviderAudio":{"providerId":"ncm", "pluginId":ID,
                    "quality":"standard", "token":format!("test-{id}")}
            })
            .to_string(),
        ),
    }
}

async fn setup(old: &str, new: &str, restore: bool) -> Fixture {
    let audio = if old == "corrupt-once" {
        verbatim_flac(44_100, 4608, 2, 40)
    } else {
        flac()
    };
    let (proxy, requests, server) = serve_audio(audio).await;
    let temp = tempfile::tempdir().unwrap();
    let bundled = temp.path().join("bundled");
    let dir = bundled.join(ID);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("plugin.json"),
        include_str!("../../../../resources/plugins/ncm-provider/plugin.json"),
    )
    .unwrap();
    fs::write(dir.join("index.mjs"), r#"
        export async function activate(ctx) {
          await ctx.twilight.providers.register({
            id: 'ncm', name: 'NCM', capabilities: ['playbackUrl', 'library'],
            async fetchRecommendSongs() {
              return [{id:'ncm:1', ncmSongId:1, source:'ncm', title:'Ranges', artist:'Test', duration:7.68}]
            },
            async getPlaybackUrl(track, options) {
              if (track.testFile && !options.force) return {streamUrl: track.testFile}
              if (track.loginRequired) throw new Error('请登录后重试 https://recordings.example/private-ticket')
              return {streamUrl: 'http://recordings.example/song.flac?' + (options.force ? 'new-signed' : 'old-signed')}
            }
          })
        }
    "#.replace("old-signed", old).replace("new-signed", new)).unwrap();
    let engine = Arc::new(Engine::new().unwrap());
    let mut cfg =
        TwilightRuntimeConfig::isolated(temp.path().join("profile"), Some(engine.clone()));
    cfg.bundled_plugins_dir = Some(bundled);
    cfg.auto_activate_bundled_providers = true;
    cfg.proxy = Some(proxy);
    let log = cfg.paths.data_dir.join("audio-recovery.jsonl");
    if restore {
        // A paused occurrence has no primed grant on desktop startup.
        let mut seed = cfg.clone();
        seed.native_engine = None;
        let rt = TwilightRuntime::new(seed).unwrap();
        rt.app()
            .update_settings(|s| {
                s.playback_resume_mode = twilight_core::PlaybackResumeMode::TrackAndPosition;
            })
            .unwrap();
        rt.app()
            .playback()
            .load_tracks(
                &[ncm_item(1)],
                0,
                twilight_core::PlaybackOrderMode::Sequential,
                "streaming",
                false,
            )
            .unwrap();
        rt.shutdown_async().await.unwrap();
    }
    let rt = TwilightRuntime::new(cfg).unwrap();
    bridge_output(&rt);
    rt.initialize_async().await.unwrap();
    Fixture {
        _temp: temp,
        rt,
        engine,
        log,
        requests,
        server,
    }
}

async fn play(old: &str, new: &str) -> Fixture {
    let f = setup(old, new, false).await;
    let rt = &f.rt;
    let cancel = Arc::new(AtomicBool::new(false));
    let page = rt
        .open_provider_browse(
            json!({"providerId":"ncm", "method":"fetchRecommendSongs", "args":[]}),
            &cancel,
        )
        .await
        .unwrap();
    rt.play_browse_recording(page.scope, 0, "ncm:1".into(), json!({}), false, cancel)
        .await
        .unwrap();
    f
}

async fn assert_complete_flac(f: &Fixture) -> Vec<String> {
    let engine = &f.engine;
    let mut levels = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < deadline {
        if let Some(pcm) = engine.pull_bridge_pcm_timeline(1024, 2, 16384).unwrap() {
            for chunk in pcm.pcm_samples.chunks_exact(2) {
                if chunk[0] > 0.0001 {
                    levels.push(chunk[0]);
                }
            }
        }
        if engine.playback_info().unwrap().position >= 7.67 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let info = engine.playback_info().unwrap();
    let events = f.requests.lock().unwrap().clone();
    f.rt.shutdown_async().await.unwrap();
    f.server.abort();
    assert_eq!(info.codec, "flac");
    assert!(
        info.position >= 7.67,
        "stopped at {}, {events:?}",
        info.position
    );
    assert_eq!(levels.len(), BLOCKS as usize * SAMPLES, "{events:?}");
    let scale = levels[SAMPLES * 10] / 11.0;
    for (k, block) in levels.chunks_exact(SAMPLES).enumerate().skip(1) {
        let level = block[SAMPLES / 2] / scale;
        assert!(
            (level - (k + 1) as f32).abs() < 0.01,
            "frame {k} got {level}"
        );
    }
    events
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_fm_binds_the_actual_lookahead_after_skipping_a_missing_track() {
    use twilight_core::tae::InputProvider;
    use twilight_core::twilight_db::queue::{QueueOrder, create_library_queue, read_queue_page};
    let f = setup("healthy", "renewed", false).await;
    let db = f.rt.app().db();
    let missing = QueueInsertItem {
        track_id: "deleted-local".into(),
        snapshot_json: None,
    };
    let queue = create_library_queue(
        db,
        None,
        &[ncm_item(1), missing, ncm_item(3)],
        QueueOrder::Original,
        None,
        Some(0),
        "streaming",
        Some(r#"{"providerId":"ncm","personalized":{"key":"fm"}}"#),
    )
    .unwrap();
    let third = read_queue_page(db, &queue.id, 2, 1)
        .unwrap()
        .items
        .remove(0);
    let source = format!("twilight-provider://audio/{}", third.entry_id);
    f.rt.app()
        .playback()
        .bind_queue(
            &queue.id,
            twilight_core::PlaybackOrderMode::Sequential,
            true,
            0.,
        )
        .unwrap();
    assert_eq!(
        f.engine
            .playback_info()
            .unwrap()
            .upcoming_track
            .unwrap()
            .source,
        source
    );
    let stream =
        f.rt.network_input_provider()
            .open(&source)
            .expect("lookahead must be bound");
    let mut magic = [0; 4];
    assert_eq!(stream.read_at(0, &mut magic), 4);
    assert_eq!(&magic, b"fLaC");
    f.rt.shutdown_async().await.unwrap();
    f.server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_reopens_from_the_provider_after_cache_eviction() {
    let f = setup("old", "fresh", false).await;
    let cache = f.rt.app().paths().cache_dir.join("ncm-cache");
    fs::create_dir_all(&cache).unwrap();
    let path = cache.join("cached.flac");
    fs::write(&path, flac()).unwrap();
    let mut item = ncm_item(2);
    let mut dto: serde_json::Value =
        serde_json::from_str(item.snapshot_json.as_deref().unwrap()).unwrap();
    dto["testFile"] = json!(path);
    item.snapshot_json = Some(dto.to_string());
    let pb = f.rt.app().playback();
    pb.load_tracks(
        &[item],
        0,
        twilight_core::PlaybackOrderMode::Sequential,
        "streaming",
        true,
    )
    .unwrap();
    pb.stop().unwrap();
    assert!(f.requests.lock().unwrap().is_empty());
    fs::rename(&path, cache.join("evicted.flac")).unwrap();
    pb.play().unwrap();
    assert_eq!(f.requests.lock().unwrap()[0], "fresh:0");
    f.rt.shutdown_async().await.unwrap();
    f.server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_login_failure_survives_open_without_exposing_the_plugin_exception() {
    let f = setup("old", "fresh", false).await;
    let mut item = ncm_item(2);
    let mut dto: serde_json::Value =
        serde_json::from_str(item.snapshot_json.as_deref().unwrap()).unwrap();
    dto["loginRequired"] = true.into();
    item.snapshot_json = Some(dto.to_string());
    let pb = f.rt.app().playback();
    let error = pb
        .load_tracks(
            &[item],
            0,
            twilight_core::PlaybackOrderMode::Sequential,
            "streaming",
            true,
        )
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("登录") || error.contains("sign in"),
        "{error}"
    );
    let log = fs::read_to_string(&f.log).unwrap();
    assert!(
        log.contains("provider.audio.open") && log.contains("\"stage\":\"login\""),
        "{log}"
    );
    for text in [error, log] {
        assert!(!text.contains("private-ticket") && !text.contains("recordings.example"));
    }
    assert!(f.requests.lock().unwrap().is_empty());
    f.rt.shutdown_async().await.unwrap();
    f.server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_resume_renews_a_rejected_first_range_before_decoding() {
    let f = setup("denied", "fresh", true).await;
    let pb = f.rt.app().playback();
    let current = pb.snapshot().window.unwrap().current.unwrap();
    assert!(f.requests.lock().unwrap().is_empty());
    let playing = pb.play().unwrap();
    assert_eq!(
        playing.window.unwrap().current.unwrap().entry_id,
        current.entry_id
    );
    let events = assert_complete_flac(&f).await;
    assert_eq!(
        events,
        ["denied:0", "fresh:0", "fresh:262144", "fresh:524288"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_resume_reports_persistent_denial_without_leaking_the_grant() {
    let f = setup("denied", "denied", true).await;
    let pb = f.rt.app().playback();
    let err = pb.play().unwrap_err().to_string();
    assert!(
        err.contains("HTTP 403") && !err.contains("-1330794744"),
        "{err}"
    );
    assert!(!err.contains("recordings.example") && !err.contains("twilight-provider:"));
    assert_eq!(*f.requests.lock().unwrap(), ["denied:0", "denied:0"]);
    assert_eq!(
        pb.snapshot().clock.state,
        twilight_core::PlaybackTransportState::Paused
    );
    f.rt.shutdown_async().await.unwrap();
    f.server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_flac_ignores_non_gmt_if_range_without_renewing() {
    let f = play("local-time-old", "local-time-new").await;
    let events = assert_complete_flac(&f).await;
    assert_eq!(
        events,
        [
            "local-time-old:0",
            "local-time-old:262144",
            "local-time-old:524288"
        ]
    );
    let text = fs::read_to_string(&f.log).unwrap_or_default();
    assert!(!text.contains("provider.audio.read"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_flac_reconnect_discards_corrupt_cached_packet_at_frame_101376() {
    let f = play("corrupt-once", "renewed").await;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < deadline {
        let _ = f.engine.pull_bridge_pcm_timeline(1024, 2, 16384).unwrap();
        if f.engine.playback_info().unwrap().position >= 4.1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let info = f.engine.playback_info().unwrap();
    let log = f.engine.diagnostic_log(0, 100).unwrap();
    let events = f.requests.lock().unwrap().clone();
    f.rt.shutdown_async().await.unwrap();
    f.server.abort();
    assert!(info.position >= 4.1, "stopped at {}, {events:?}, {log:?}", info.position);
    let reconnect = log.entries.iter().find(|e| e.category == "decode.reconnect.complete").unwrap();
    assert_eq!(reconnect.details["attempt"], 1);
    assert!(!log.entries.iter().any(|e| e.category == "decode.failed"));
    assert!(events.iter().all(|e| e.starts_with("corrupt-once:")), "{events:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_flac_continues_across_short_read_and_expired_cdn() {
    let f = play("old-signed", "new-signed").await;
    let events = assert_complete_flac(&f).await;
    for (key, count) in [
        ("old-signed:262144", 2),
        ("old-signed:524288", 2),
        ("new-signed:0", 1),
        ("new-signed:524288", 1),
    ] {
        assert_eq!(
            events.iter().filter(|e| e.as_str() == key).count(),
            count,
            "{events:?}"
        );
    }
    let text = fs::read_to_string(&f.log).unwrap();
    assert!(!text.contains("signed") && !text.contains("recordings.example"));
    let rows = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["details"].clone())
        .collect::<Vec<_>>();
    assert!(
        rows.iter().any(|r| r["phase"] == "retrying"
            && r["rangeStart"] == PAGE
            && r["receivedBytes"] == 1024),
        "{text}"
    );
    assert!(
        rows.iter().any(|r| r["phase"] == "recovered"
            && r["attempt"] == "renew"
            && r["httpStatus"] == 503),
        "{text}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_flac_rejects_same_length_different_recording() {
    let f = play("expired", "changed").await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let _ = f.engine.pull_bridge_pcm_timeline(1024, 2, 16384).unwrap();
            if fs::read_to_string(&f.log)
                .unwrap_or_default()
                .contains("renewed media bytes changed")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await
    .unwrap();
    let events = f.requests.lock().unwrap().clone();
    assert_eq!(
        events.iter().filter(|v| *v == "expired:262144").count(),
        1,
        "{events:?}"
    );
    assert_eq!(
        events.iter().filter(|v| *v == "changed:0").count(),
        1,
        "{events:?}"
    );
    assert!(!events.iter().any(|v| v == "changed:262144"));
    f.rt.shutdown_async().await.unwrap();
    f.server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_flac_persistent_failure_has_bounded_requests() {
    let f = play("unavailable-old", "unavailable-new").await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let _ = f.engine.pull_bridge_pcm_timeline(1024, 2, 16384).unwrap();
            let text = fs::read_to_string(&f.log).unwrap_or_default();
            if text.lines().any(|line| {
                let Ok(row) = serde_json::from_str::<serde_json::Value>(line) else {
                    return false;
                };
                let d = &row["details"];
                d["phase"] == "failed" && d["attempt"] == "renew" && d["httpStatus"] == 503
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await
    .unwrap();
    // FFmpeg flushes the frame cut off by the failed range into the decoder.
    // Report the failed read, not the invalid data it caused.
    let failed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let _ = f.engine.pull_bridge_pcm_timeline(1024, 2, 16384).unwrap();
            let log = f.engine.diagnostic_log(0, 100).unwrap();
            if let Some(e) = log.entries.iter().find(|e| e.category == "decode.failed") {
                break e.message.clone();
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await
    .unwrap();
    assert!(failed.starts_with("Audio source read failed"), "{failed}");
    f.rt.shutdown_async().await.unwrap();
    let events = f.requests.lock().unwrap().clone();
    assert_eq!(
        events
            .iter()
            .filter(|v| *v == "unavailable-old:262144")
            .count(),
        2,
        "{events:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|v| *v == "unavailable-new:262144")
            .count(),
        1,
        "{events:?}"
    );
    f.server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_flac_stop_cancels_inflight_renewal() {
    let f = play("expired", "waiting").await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !f.requests.lock().unwrap().iter().any(|v| v == "waiting:0") {
            let _ = f.engine.pull_bridge_pcm_timeline(1024, 2, 16384).unwrap();
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await
    .unwrap();
    let now = std::time::Instant::now();
    f.rt.app().playback().stop().unwrap();
    assert!(now.elapsed() < Duration::from_secs(1));
    tokio::time::timeout(Duration::from_secs(1), async {
        while !f
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|v| v == "disconnected")
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        !fs::read_to_string(&f.log)
            .unwrap()
            .contains("\"phase\":\"failed\"")
    );
    f.rt.shutdown_async().await.unwrap();
    f.server.abort();
}
