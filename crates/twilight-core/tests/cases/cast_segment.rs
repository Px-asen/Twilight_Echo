use super::*;
use std::time::Duration;
use twilight_core::PlaybackOrderMode;
use twilight_db::queue::QueueInsertItem;

/// Same signal and source range as the Electron analysis-worker / DLNA test.
fn disc(path: &Path) -> Vec<u8> {
    let rate = 44100u32;
    let mut data = Vec::with_capacity((rate * 18) as usize);
    for i in 0..rate as i64 * 3 * 2 {
        let v = (((i * 100003 + 17) % 0x1000000) - 0x800000) as i32;
        data.extend_from_slice(&v.to_le_bytes()[..3]);
    }
    let mut f = File::create(path).unwrap();
    let size = data.len() as u32;
    for field in [
        b"RIFF".as_slice(),
        &(size + 36).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &2u16.to_le_bytes(),
        &rate.to_le_bytes(),
        &(rate * 6).to_le_bytes(),
        &6u16.to_le_bytes(),
        &24u16.to_le_bytes(),
        b"data",
        &size.to_le_bytes(),
        &data,
    ] {
        f.write_all(field).unwrap();
    }
    data
}

async fn get(addr: SocketAddr, resource: &str, range: &str) -> (String, Vec<u8>) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(
        format!("GET {resource} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n{range}\r\n")
            .as_bytes(),
    )
    .await
    .unwrap();
    let mut all = Vec::new();
    s.read_to_end(&mut all).await.unwrap();
    let end = all.windows(4).position(|x| x == b"\r\n\r\n").unwrap() + 4;
    (
        String::from_utf8(all[..end].to_vec()).unwrap(),
        all[end..].to_vec(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selecting_a_cue_sends_only_its_pcm_and_stop_retires_its_url_not_the_full_server() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("中文 # 百分号 %.wav");
    let pcm = disc(&path);
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("rt"), None);
    cfg.bundled_plugins_dir = Some(tmp.path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    rt.app().update_settings(|s|s.library_folders=vec![tmp.path().to_string_lossy().into_owned()]).unwrap();

    let addr = rt
        .start_remote_server(RemoteHttpServerConfig {
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            server_name: "Cast media fixture".into(),
            mode: RemoteServerMode::Full,
            tls: None,
            trust_store_path: None,
            static_root: None,
            initial_pin: Some("123456".into()),
        })
        .await
        .unwrap();
    let shared = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let log = shared.clone();
    let stop_failure = Arc::new(AtomicBool::new(false));
    let fail = stop_failure.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let device_addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut position = String::from("0:00:00");
        while let Ok((mut sock, _)) = listener.accept().await {
            let (_, _, headers, body) = read_http_request(&mut sock).await;
            let action = headers
                .get("soapaction")
                .unwrap()
                .split('#')
                .next_back()
                .unwrap()
                .trim_matches('"')
                .to_string();
            let error = action == "Stop" && fail.load(Ordering::Acquire);
            let body = String::from_utf8(body).unwrap();
            // This renderer holds the CUE paused at the last acknowledged seek.
            let response = match action.as_str() {
                "Seek" => {
                    position = twilight_bridge::extract_xml_tag(&body, "Target").unwrap();
                    String::new()
                }
                "GetTransportInfo" => "<u:GetTransportInfoResponse><CurrentTransportState>PAUSED_PLAYBACK</CurrentTransportState></u:GetTransportInfoResponse>".into(),
                "GetPositionInfo" => format!("<u:GetPositionInfoResponse><RelTime>{position}</RelTime><TrackDuration>0:00:01.7</TrackDuration></u:GetPositionInfoResponse>"),
                _ => String::new(),
            };
            log.lock().push((action, body));
            let status = if error {
                "500 Internal Server Error"
            } else {
                "200 OK"
            };
            sock.write_all(
                format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len())
                    .as_bytes(),
            )
            .await
            .unwrap();
        }
    });
    let device = CastDeviceInfo {
        usn: "uuid:local-renderer".into(),
        friendly_name: "本地测试投送端".into(),
        location: format!("http://{device_addr}/desc"),
        manufacturer: "fixture".into(),
        model_name: "loopback".into(),
        av_transport_url: Some(format!("http://{device_addr}/avt")),
        rendering_control_url: None,
        last_seen_at_ms: 0,
        protocol: CastProtocol::Dlna,
        host: None,
        port: None,
    };
    let selected = json!({"id":"cue-one","source":"local","title":"Selected CUE","artist":"Artist","album":"Album","filePath":path,"duration":1.7,"cueRange":{"startSeconds":1.,"endSeconds":2.5,"pregapSeconds":0.2,"virtualPregapSeconds":0.2,"sourcePregapSeconds":0.1}});
    rt.app()
        .playback()
        .load_tracks(
            &[QueueInsertItem {
                track_id: "cue-one".into(),
                snapshot_json: Some(selected.to_string()),
            }],
            0,
            PlaybackOrderMode::Sequential,
            "library",
            false,
        )
        .unwrap();
    rt.app().playback().seek(0.125).unwrap();
    rt.cast_active_track_to_device(device.clone())
        .await
        .unwrap();
    let uri = {
        let log = shared.lock();
        let (_, xml) = log
            .iter()
            .find(|(name, _)| name == "SetAVTransportURI")
            .unwrap();
        assert!(xml.contains("Selected CUE"));
        xml.split("<CurrentURI>")
            .nth(1)
            .unwrap()
            .split("</CurrentURI>")
            .next()
            .unwrap()
            .to_string()
    };
    assert!(
        shared
            .lock()
            .iter()
            .any(|(a, body)| a == "Seek" && body.contains(">0:00:00.125<"))
    );
    let clock = rt.app().playback().snapshot().clock;
    assert_eq!(clock.state, twilight_core::PlaybackTransportState::Paused);
    assert_eq!(clock.position, 0.125);
    let resource = uri.strip_prefix(&format!("http://{addr}")).unwrap();
    let (head, data) = get(addr, resource, "").await;
    assert!(head.starts_with("HTTP/1.1 200"));
    assert_eq!(&data[..4], b"RIFF");
    let pregap = 8820 * 6;
    let mut expected = vec![0; pregap];
    expected.extend_from_slice(&pcm[44100 * 6..110250 * 6]);
    assert_eq!(
        data.len(),
        44 + 74970 * 6,
        "should contain only the selected CUE plus its virtual pregap"
    );
    assert!(data[44..] == expected);
    let (partial, bytes) = get(addr, resource, "Range: bytes=44-143\r\n").await;
    assert!(partial.starts_with("HTTP/1.1 206"));
    assert_eq!(bytes, &expected[..100]);
    rt.execute_remote_command(PlayerRemoteCommand::Seek {
        position_seconds: 1.25,
    })
    .await
    .unwrap();
    assert!(
        shared
            .lock()
            .iter()
            .any(|(a, body)| a == "Seek" && body.contains(">0:00:01.25<"))
    );
    assert_eq!(rt.app().playback().snapshot().clock.position, 1.25);
    stop_failure.store(true, Ordering::Release);
    assert!(rt.disconnect_cast().await.is_err());
    assert!(
        get(addr, resource, "Range: bytes=0-3\r\n")
            .await
            .0
            .starts_with("HTTP/1.1 206")
    );
    stop_failure.store(false, Ordering::Release);
    rt.disconnect_cast().await.unwrap();
    assert!(get(addr, resource, "").await.0.starts_with("HTTP/1.1 404"));
    assert!(rt.remote_listener_snapshot().await.unwrap().full_control);
    assert_eq!(
        fs::read_dir(rt.app().paths().cache_dir.join("cast-media"))
            .unwrap()
            .count(),
        0
    );
    let mut unsupported = selected;
    unsupported.as_object_mut().unwrap().remove("cueRange");
    unsupported["subTrack"] = json!("stereo:1");
    rt.app()
        .playback()
        .load_tracks(
            &[QueueInsertItem {
                track_id: "disc-sub".into(),
                snapshot_json: Some(unsupported.to_string()),
            }],
            0,
            PlaybackOrderMode::Sequential,
            "library",
            false,
        )
        .unwrap();
    assert!(rt.cast_active_track_to_device(device).await.is_err());
    assert_eq!(
        shared
            .lock()
            .iter()
            .filter(|(n, _)| n == "SetAVTransportURI")
            .count(),
        1
    );
    rt.shutdown_async().await.unwrap();
    server.abort();
}

/// Route the syntactically public test hostname through a disposable local
/// proxy in a child process. Production URL/redirect policy is unchanged.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authorized_upstream_cue_and_cancel_use_only_private_staging() {
    const MARK: &str = "TWILIGHT_CAST_CONTROLLED_PROXY_TEST";
    if let Some(root) = std::env::var_os(MARK) {
        remote_child(PathBuf::from(root)).await;
        return;
    }
    let tmp = TempDir::new().unwrap();
    let wav = tmp.path().join("input.wav");
    disc(&wav);
    let bytes = Arc::new(fs::read(wav).unwrap());
    let dir = tmp.path().to_path_buf();
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = proxy.local_addr().unwrap();
    let worker = tokio::spawn(async move {
        while let Ok((mut s, _)) = proxy.accept().await {
            let bytes = bytes.clone();
            let dir = dir.clone();
            tokio::spawn(async move {
                let (_, uri, _, _) = read_http_request(&mut s).await;
                assert!(
                    uri.starts_with("http://audio.cast-fixture.invalid/"),
                    "unexpected proxy request: {uri}"
                );
                if uri.ends_with("/redirect") {
                    s.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                    return;
                }
                if uri.ends_with("/slow") {
                    fs::write(dir.join("began"), b"1").unwrap();
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
                if uri.ends_with("/stale") {
                    fs::write(dir.join("stale-began"), b"1").unwrap();
                    for _ in 0..500 {
                        if dir.join("release").is_file() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
                let _ = s
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        )
                        .as_bytes(),
                    )
                    .await;
                let _ = s.write_all(&bytes).await;
            });
        }
    });
    let exe = std::env::current_exe().unwrap();
    let root = tmp.path().to_owned();
    let result = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "cast_segment::authorized_upstream_cue_and_cancel_use_only_private_staging",
                "--nocapture",
            ])
            .env(MARK, root)
            .env("HTTP_PROXY", format!("http://{address}"))
            .env("http_proxy", format!("http://{address}"))
            .env("NO_PROXY", "127.0.0.1,localhost,::1")
            .env("no_proxy", "127.0.0.1,localhost,::1")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    worker.abort();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}
async fn remote_child(root: PathBuf) {
    let mut cfg = TwilightRuntimeConfig::isolated(root.join("rt"), None);
    cfg.bundled_plugins_dir = Some(root.join("none"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    let addr = rt
        .start_remote_server(RemoteHttpServerConfig {
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            server_name: "Cast remote".into(),
            mode: RemoteServerMode::Full,
            tls: None,
            trust_store_path: None,
            static_root: None,
            initial_pin: Some("123456".into()),
        })
        .await
        .unwrap();
    let soap = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let to = soap.local_addr().unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let fail_load = Arc::new(AtomicBool::new(false));
    let fail = fail_load.clone();
    let service = tokio::spawn(async move {
        while let Ok((mut sock, _)) = soap.accept().await {
            let (_, _, h, b) = read_http_request(&mut sock).await;
            let action = h["soapaction"]
                .split('#')
                .next_back()
                .unwrap()
                .trim_matches('"')
                .to_string();
            let failed = action == "Play" && fail.load(Ordering::Acquire);
            log.lock().push((action, String::from_utf8(b).unwrap()));
            sock.write_all(if failed {
                b"HTTP/1.1 500 Failed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            })
            .await
            .unwrap();
        }
    });
    let dev = CastDeviceInfo {
        usn: "loopback".into(),
        friendly_name: "QA".into(),
        location: format!("http://{to}/desc"),
        av_transport_url: Some(format!("http://{to}/avt")),
        manufacturer: String::new(),
        model_name: String::new(),
        rendering_control_url: None,
        last_seen_at_ms: 0,
        protocol: CastProtocol::Dlna,
        host: None,
        port: None,
    };
    let set = |name: &str| {
        let s = json!({"id":"remote-cue","source":"provider","title":"Remote slice","streamUrl":format!("http://audio.cast-fixture.invalid/{name}"),"duration":1.7,"cueRange":{"startSeconds":1.,"endSeconds":2.5,"virtualPregapSeconds":0.2}});
        rt.app()
            .playback()
            .load_tracks(
                &[QueueInsertItem {
                    track_id: "remote-cue".into(),
                    snapshot_json: Some(s.to_string()),
                }],
                0,
                PlaybackOrderMode::Sequential,
                "library",
                false,
            )
            .unwrap()
            .window
            .unwrap()
            .current
            .unwrap()
            .entry_id
    };
    let count = || {
        calls
            .lock()
            .iter()
            .filter(|(a, _)| a == "SetAVTransportURI")
            .count()
    };
    let resource = || {
        let list = calls.lock();
        let xml = &list
            .iter()
            .rev()
            .find(|(a, _)| a == "SetAVTransportURI")
            .unwrap()
            .1;
        let uri = xml
            .split("<CurrentURI>")
            .nth(1)
            .unwrap()
            .split("</CurrentURI>")
            .next()
            .unwrap();
        uri.strip_prefix(&format!("http://{addr}"))
            .unwrap()
            .to_owned()
    };
    let scratch = rt.app().paths().cache_dir.join("cast-media");
    let empty = || assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);
    set("disc");
    rt.cast_active_track_to_device(dev.clone()).await.unwrap();
    let (_, wav) = get(addr, &resource(), "").await;
    let input = fs::read(root.join("input.wav")).unwrap();
    assert_eq!(
        &wav[44 + 8820 * 6..],
        &input[44 + 44100 * 6..44 + 110250 * 6]
    );
    assert!(wav[44..44 + 8820 * 6].iter().all(|v| *v == 0));
    assert_eq!(
        fs::read_dir(
            fs::read_dir(&scratch)
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path()
        )
        .unwrap()
        .filter(|x| x.as_ref().unwrap().file_name() == "source.audio")
        .count(),
        0
    );
    rt.disconnect_cast().await.unwrap();
    empty();
    set("redirect");
    assert!(rt.cast_active_track_to_device(dev.clone()).await.is_err());
    assert_eq!(count(), 1);
    empty();
    for (kind, sentinel) in [("stale", "stale-began"), ("slow", "began")] {
        let id = set(kind);
        let cast = {
            let rt = rt.clone();
            let d = dev.clone();
            tokio::spawn(async move { rt.cast_occurrence_to_device(d, &id).await })
        };
        for _ in 0..500 {
            if root.join(sentinel).is_file() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(root.join(sentinel).is_file());
        if kind == "stale" {
            set("replacement");
            fs::write(root.join("release"), b"1").unwrap();
        } else {
            tokio::time::timeout(Duration::from_secs(3), rt.disconnect_cast())
                .await
                .unwrap()
                .unwrap();
        }
        assert!(cast.await.unwrap().is_err());
        empty();
        assert_eq!(count(), 1);
    }
    set("disc");
    fail_load.store(true, Ordering::Release);
    assert!(rt.cast_active_track_to_device(dev).await.is_err());
    let pending = resource();
    assert!(
        get(addr, &pending, "Range: bytes=0-3\r\n")
            .await
            .0
            .starts_with("HTTP/1.1 206")
    );
    assert!(
        rt.execute_remote_command(PlayerRemoteCommand::Play)
            .await
            .is_err()
    );
    assert_eq!(
        rt.app().playback().snapshot().clock.state,
        twilight_core::PlaybackTransportState::Paused
    );
    rt.disconnect_cast().await.unwrap();
    assert!(get(addr, &pending, "").await.0.starts_with("HTTP/1.1 404"));
    empty();
    rt.shutdown_async().await.unwrap();
    service.abort();
}
