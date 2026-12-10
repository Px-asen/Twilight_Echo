use super::tests::{fixture, request};
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn start(rt: &std::sync::Arc<TwilightRuntime>) -> std::net::SocketAddr {
    rt.start_remote_server(twilight_bridge::RemoteHttpServerConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        server_name: "Original client contract".into(),
        mode: twilight_bridge::RemoteServerMode::Full,
        tls: None,
        trust_store_path: None,
        static_root: None,
        initial_pin: Some("765432".into()),
    })
    .await
    .unwrap()
}
async fn http(
    addr: std::net::SocketAddr,
    path: &str,
    bearer: Option<&str>,
    body: Option<Value>,
) -> Value {
    let mut socket = tokio::net::TcpStream::connect(addr).await.unwrap();
    let data = body.map(|b| b.to_string());
    let mut head = format!(
        "{} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n",
        if data.is_some() { "POST" } else { "GET" }
    );
    if let Some(token) = bearer {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(ref data) = data {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            data.len()
        ));
    }
    head.push_str("\r\n");
    socket.write_all(head.as_bytes()).await.unwrap();
    if let Some(data) = data {
        socket.write_all(data.as_bytes()).await.unwrap();
    }
    let mut out = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(15),
        socket.read_to_end(&mut out),
    )
    .await
    .unwrap()
    .unwrap();
    let reply = String::from_utf8(out).unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap()
}
async fn event(socket: &mut tokio::net::TcpStream, volume: f64) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let mut text = String::new();
        loop {
            let mut bytes = [0; 16384];
            let n = socket.read(&mut bytes).await.unwrap();
            assert!(n > 0, "SSE closed");
            text.push_str(std::str::from_utf8(&bytes[..n]).unwrap());
            for frame in text.split("\n\n") {
                if let Some(data) = frame
                    .split_once("event: core_state\ndata: ")
                    .map(|(_, v)| v)
                    && let Ok(v) = serde_json::from_str::<Value>(data)
                    && v["snapshot"]["playback"]["volume"]
                        .as_f64()
                        .is_some_and(|n| (n - volume).abs() < 0.0001)
                {
                    return v;
                }
            }
        }
    })
    .await
    .expect("did not receive original Core event")
}

#[tokio::test]
async fn original_http_client_and_sse_follow_desktop_changes_with_exact_manifest() {
    let (_dir, rt) = fixture();
    let addr = start(&rt).await;
    let status = http(addr, "/api/status", None, None).await;
    assert_eq!(status["capabilities"]["queries"], json!(query_names()));
    assert_eq!(status["capabilities"]["commands"], json!(command_names()));
    assert!(
        status["capabilities"]["queries"]
            .as_array()
            .unwrap()
            .contains(&json!("zones.queue.page"))
    );
    let pair = http(addr, "/api/pair", None, Some(json!({"pin":"765432"}))).await;
    let token = pair["token"].as_str().unwrap();
    let boot = http(
        addr,
        "/api/core/rpc",
        Some(token),
        Some(request(
            "initial",
            "query",
            "state.snapshot",
            json!({}),
            "boot",
        )),
    )
    .await;
    assert_eq!(boot["ok"], true, "{boot}");
    let epoch = boot["epoch"].as_str().unwrap();
    let mut socket = tokio::net::TcpStream::connect(addr).await.unwrap();
    socket.write_all(format!("GET /api/core/events HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\n\r\n").as_bytes()).await.unwrap();
    let initial = event(&mut socket, rt.app.playback().snapshot().volume).await;
    assert_eq!(initial["kind"], "state");
    assert_eq!(initial["epoch"], epoch);
    assert_eq!(initial["sequence"], initial["snapshot"]["sequence"]);
    rt.app.playback().set_volume(0.23).unwrap();
    rt.refresh_remote_snapshot().await;
    let changed = event(&mut socket, 0.23).await;
    assert!(changed["sequence"].as_u64() > initial["sequence"].as_u64());
    let heart = http(
        addr,
        "/api/core/rpc",
        Some(token),
        Some(request(
            epoch,
            "command",
            "playback.setPlayMode",
            json!({"mode":"heart"}),
            "heart",
        )),
    )
    .await;
    assert_eq!(heart["ok"], true, "{heart}");
    assert_eq!(heart["value"]["snapshot"]["playback"]["playMode"], "heart");
    rt.stop_remote_server().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn original_catalog_metadata_lyrics_and_media_use_actual_local_owners() {
    let (dir, rt) = fixture();
    rt.app
        .update_settings(|s| {
            s.watch_library = false;
            s.library_folders = vec![dir.path().to_string_lossy().into()];
            s.music_identification.new_imports = false;
            s.music_identification.history = false;
        })
        .unwrap();
    let path = dir.path().join("private-audio.aac");
    std::fs::write(&path, [0x55; 8192]).unwrap();
    std::fs::write(
        path.with_extension("lrc"),
        "[00:01.00]Original lyric\n[00:02.00]Second line\n",
    )
    .unwrap();
    twilight_db::library::upsert_tracks(
        rt.app.db(),
        &[twilight_db::library::TrackInput {
            id: "local-file".into(),
            file_key: "file-key".into(),
            source: "local".into(),
            title: "Original song".into(),
            artist: "Mira Chen".into(),
            album: "Night".into(),
            duration: 3.,
            file_path: path.to_string_lossy().into(),
            ..Default::default()
        }],
    )
    .unwrap();
    while !twilight_db::local_catalog::backfill_batch(rt.app.db(), 200)
        .unwrap()
        .complete
    {}
    let addr = start(&rt).await;
    let boot = rt
        .handle_remote_protocol(
            request("initial", "query", "state.snapshot", json!({}), "boot"),
            None,
            false,
        )
        .await;
    let epoch = boot["epoch"].as_str().unwrap();
    let catalog = rt
        .handle_remote_protocol(
            request(
                epoch,
                "query",
                "catalog.query",
                json!({"kind":"recording"}),
                "catalog",
            ),
            None,
            false,
        )
        .await;
    assert_eq!(catalog["ok"], true, "{catalog}");
    let entity = &catalog["value"]["items"][0]["id"];
    let revision = &catalog["value"]["revision"];
    let detail = rt
        .handle_remote_protocol(
            request(
                epoch,
                "query",
                "catalog.detail",
                json!({"id":entity,"revision":revision}),
                "detail",
            ),
            None,
            false,
        )
        .await;
    assert_eq!(detail["value"]["entity"]["title"], "Original song");
    let sources = rt
        .handle_remote_protocol(
            request(
                epoch,
                "query",
                "catalog.sources",
                json!({"entityId":entity,"revision":revision}),
                "sources",
            ),
            None,
            false,
        )
        .await;
    assert_eq!(sources["ok"], true, "{sources}");
    assert!(
        !sources.to_string().contains("private-audio") && !sources.to_string().contains("filePath")
    );
    let source = &sources["value"]["items"][0]["id"];
    let metadata = rt
        .handle_remote_protocol(
            request(
                epoch,
                "query",
                "metadata.entity.detail",
            json!({"entityId":entity,"language":"zh-Hans","sourceProvider":"local","includeAutomaticArtwork":true}),
                "metadata",
            ),
            None,
            false,
        )
        .await;
    assert_eq!(metadata["ok"], true, "{metadata}");
    let invalid_artwork = rt
        .handle_remote_protocol(
            request(
                epoch,
                "query",
                "metadata.entity.detail",
                json!({"entityId":entity,"language":"zh-Hans","includeAutomaticArtwork":"yes"}),
                "invalid-artwork",
            ),
            None,
            false,
        )
        .await;
    assert_eq!(invalid_artwork["error"]["code"], "INVALID_REQUEST");
    let wrong_source = rt
        .handle_remote_protocol(
            request(
                epoch,
                "query",
                "metadata.entity.detail",
                json!({"entityId":entity,"language":"zh-Hans","sourceProvider":"foreign-provider"}),
                "wrong-source",
            ),
            None,
            false,
        )
        .await;
    assert_eq!(
        wrong_source["ok"], false,
        "sourceProvider must reach the metadata owner: {wrong_source}"
    );
    let info = rt
        .handle_remote_protocol(
            request(epoch, "query", "library.info", json!({}), "info"),
            None,
            false,
        )
        .await;
    let library = &info["value"]["libraryId"];
    let payload = json!({"libraryId":library,"sourceId":source});
    let forbidden = rt
        .handle_remote_protocol(
            request(
                epoch,
                "query",
                "media.resolve",
                payload.clone(),
                "forbidden",
            ),
            None,
            false,
        )
        .await;
    assert_eq!(forbidden["error"]["code"], "FORBIDDEN");
    let media = rt
        .handle_remote_protocol(
            request(epoch, "query", "media.resolve", payload.clone(), "media"),
            Some("phone-test"),
            true,
        )
        .await;
    assert_eq!(media["ok"], true, "{media}");
    assert_eq!(media["value"]["contentType"], "audio/aac");
    assert_eq!(media["value"]["size"], 8192);
    assert!(!media.to_string().contains("private-audio"));
    assert!(media["value"]["expiresAt"].as_u64().unwrap() <= now_epoch_ms() as u64 + 900_000);
    let lyric = rt
        .handle_remote_protocol(
            request(epoch, "query", "media.lyrics", payload.clone(), "lyrics"),
            Some("phone-test"),
            true,
        )
        .await;
    assert_eq!(lyric["ok"], true, "{lyric}");
    assert_eq!(lyric["value"]["lines"][0]["text"], "Original lyric");
    assert_eq!(lyric["value"]["lines"][0]["timeMs"], 1000);
    let mut changed = payload;
    changed["sourceVersion"] = "old-file".into();
    let stale = rt
        .handle_remote_protocol(
            request(epoch, "query", "media.resolve", changed, "stale"),
            Some("phone-test"),
            true,
        )
        .await;
    assert_eq!(stale["error"]["code"], "SOURCE_CHANGED");
    rt.app
        .update_settings(|s| s.library_folders.clear())
        .unwrap();
    let revoked = rt
        .handle_remote_protocol(
            request(
                epoch,
                "query",
                "media.resolve",
                json!({"libraryId":library,"sourceId":source}),
                "revoked",
            ),
            Some("phone-test"),
            true,
        )
        .await;
    assert_eq!(revoked["error"]["code"], "PERMISSION_EXPIRED");
    let _ = addr;
    rt.shutdown_async().await.unwrap();
}
