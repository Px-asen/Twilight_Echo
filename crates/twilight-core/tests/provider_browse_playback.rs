use serde_json::json;
use std::{
    fs,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    tae::Engine,
    twilight_plugins::proxy::{ProxyConfig, ProxyMode},
};

#[path = "provider_browse_playback/ncm_ranges.rs"]
mod ncm_ranges;

fn wav_fixture() -> Vec<u8> {
    let mut wav = Vec::new();
    let n = 20 * 48000u32;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + n * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&48000u32.to_le_bytes());
    wav.extend_from_slice(&96000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(n * 2).to_le_bytes());
    wav.resize(44 + n as usize * 2, 0);
    wav
}

async fn audio_server() -> (
    ProxyConfig,
    Arc<Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
) {
    serve_audio(wav_fixture()).await
}

async fn serve_audio(audio: Vec<u8>) -> (
    ProxyConfig,
    Arc<Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
) {
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = tcp.local_addr().unwrap();
    let bytes = Arc::new(audio);
    let log = Arc::new(Mutex::new(Vec::new()));
    let events = log.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut socket, _)) = tcp.accept().await {
            let (bytes, events) = (bytes.clone(), events.clone());
            tokio::spawn(async move {
                let mut req = vec![];
                let mut buf = [0; 2048];
                while !req.windows(4).any(|s| s == b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 || req.len() > 32768 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                }
                let req = String::from_utf8(req).unwrap();
                let uri = req.split_whitespace().nth(1).unwrap();
                let range = req
                    .lines()
                    .find_map(|s| {
                        s.to_lowercase()
                            .strip_prefix("range: bytes=")
                            .map(str::to_owned)
                    })
                    .unwrap();
                let (a, b) = range.split_once('-').unwrap();
                let start = a.parse::<usize>().unwrap();
                let end = b.parse::<usize>().unwrap().min(bytes.len() - 1);
                let mime = if bytes.starts_with(b"fLaC") {
                    if ncm_ranges::inject_fault(&mut socket, uri, start, &bytes, &events).await {
                        return;
                    }
                    "audio/flac"
                } else {
                    events.lock().unwrap().push(uri.into());
                    assert!(uri.starts_with("http://recordings.example/song.wav?"));
                    if uri.ends_with("?stale") || uri.contains("?unavailable") {
                        let _ = socket.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        return;
                    }
                    if uri.ends_with("?expires-mid-song") && start >= bytes.len() / 2 {
                        let _ = socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        return;
                    }
                    "audio/wav"
                };
                let modified = if uri.contains("?local-time-") {
                    // This CDN supports ranges but treats its own non-GMT timestamp
                    // in If-Range as a mismatch, even on a fresh signed URL.
                    if req.lines().any(|s| s.to_ascii_lowercase().starts_with("if-range:")) {
                        events.lock().unwrap().push(format!("200:{start}"));
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(&bytes).await;
                        return;
                    }
                    "Last-Modified: Sun, 06 Nov 1994 16:49:37 +0800\r\n"
                } else {
                    ""
                };
                let header = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: {mime}\r\n{modified}Content-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len(),
                    end - start + 1
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&bytes[start..=end]).await;
            });
        }
    });
    (
        ProxyConfig {
            mode: ProxyMode::Custom,
            custom_url: Some(format!("http://{addr}")),
            no_proxy: Some("localhost".into()),
            ..Default::default()
        },
        log,
        task,
    )
}
fn bridge_output(runtime: &TwilightRuntime) {
    let pb = runtime.app().playback();
    let engine = &pb.native().unwrap().engine;
    let config = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id:"48000/2".into(), ..Default::default()
    };
    engine.set_output_backend(&config.output).unwrap();
    engine.set_output_device(&config.device_id).unwrap();
    pb.apply_output_config(config).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn provider_renews_a_failed_range_and_keeps_playing_the_same_occurrence() {
    use twilight_core::tae::PlaybackState;
    let (proxy, requests, server) = audio_server().await;
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("plugins");
    let plugin = "com.example.recovery";
    let dir = plugins.join(plugin);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"), json!({
        "id":plugin, "version":"1.0.0", "name":"Recovery", "description":"Playback fixture",
        "author":"Twilight QA", "license":"MIT", "main":"index.mjs", "type":["provider"],
        "permissions":["network","library:read"], "engines":{"twilightEcho":">=0.20.0"}, "apiVersion":4
    }).to_string()).unwrap();
    fs::write(dir.join("index.mjs"), r#"
        export async function activate(ctx) {
          await ctx.twilight.providers.register({
            id: 'recovery', name: 'Recovery', capabilities: ['playbackUrl', 'library'],
            async fetchRecommendSongs() {
              return [{ id: 'recovery:1', source: 'recovery', title: 'Song', artist: 'Artist', duration: 20 }]
            },
            async getPlaybackUrl(track, options) {
              return { streamUrl: 'http://recordings.example/song.wav?' +
                (options.force ? 'renewed' : 'expires-mid-song') }
            }
          })
        }
    "#).unwrap();
    let engine = Arc::new(Engine::new().unwrap());
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path().join("profile"), Some(engine.clone()));
    cfg.proxy = Some(proxy);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(temp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    bridge_output(&rt);
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled(plugin, true).await.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let page = rt.open_provider_browse(
        json!({"providerId":"recovery", "method":"fetchRecommendSongs", "args":[]}), &cancel,
    ).await.unwrap();
    let current = rt.play_browse_recording(
        page.scope, 0, "recovery:1".into(), json!({}), false, cancel,
    ).await.unwrap().window.unwrap().current.unwrap();
    let source = format!("twilight-provider://audio/{}", current.entry_id);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let info = engine.playback_info().unwrap();
        assert_eq!(info.source, source);
        if info.position > 16.0 { break; }
        assert!(matches!(info.state, PlaybackState::Playing | PlaybackState::Buffering)
            && std::time::Instant::now() < deadline,
            "stalled at {}s: {:?}", info.position, engine.diagnostic_log(0, 50));
        for _ in 0..8 { engine.pull_bridge_audio(2048).unwrap(); }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(requests.lock().unwrap().iter().any(|u| u.ends_with("?renewed")));
    let log = engine.diagnostic_log(0, 50).unwrap();
    let recovery = log.entries.iter().find(|e| e.category == "decode.reconnect.complete").unwrap();
    assert_eq!(recovery.details["attempt"], 1);
    assert!(recovery.details["resumeFrame"].as_u64().unwrap() >= 10 * 48000);
    assert!(!log.entries.iter().any(|e| e.category == "decode.failed"));
    rt.shutdown_async().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ncm_daily_playback_refreshes_failed_audio_and_survives_mv_errors() {
    use twilight_core::twilight_plugins::{INTERNAL_NCM_PLUGIN_ID as ID, PluginError};
    let (proxy, requests, server) = audio_server().await;
    let temp = tempfile::tempdir().unwrap();
    let bundled = temp.path().join("bundled");
    let dir = bundled.join(ID);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("plugin.json"),
        include_str!("../../../resources/plugins/ncm-provider/plugin.json"),
    )
    .unwrap();
    fs::write(
        dir.join("index.mjs"),
        r#"
        export async function activate(ctx) {
          await ctx.twilight.providers.register({
            id: 'ncm', name: 'NCM', capabilities: ['playbackUrl', 'library', 'mv'],
            async fetchRecommendSongs() {
              return [1, 2].map(n => ({ id: 'ncm:' + n, ncmSongId: n, source: 'ncm',
                title: 'Song ' + n, artist: 'Artist', duration: 20, mvId: 7 }))
            },
            async getTrackMv() { throw new Error('MV unavailable') },
            async getPlaybackUrl(track, options) {
              const key = track.ncmSongId === 1 ? (options.force ? 'fresh' : 'stale')
                : 'unavailable-' + options.force
              return { streamUrl: 'http://recordings.example/song.wav?' + key }
            }
          })
        }
    "#,
    )
    .unwrap();
    let engine = Arc::new(Engine::new().unwrap());
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path().join("profile"), Some(engine.clone()));
    cfg.bundled_plugins_dir = Some(bundled);
    cfg.auto_activate_bundled_providers = true;
    cfg.proxy = Some(proxy);
    let rt = TwilightRuntime::new(cfg).unwrap();
    bridge_output(&rt);
    rt.initialize_async().await.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let page = rt
        .open_provider_browse(
            json!({"providerId":"ncm", "method":"fetchRecommendSongs", "args":[]}),
            &cancel,
        )
        .await
        .unwrap();
    let play = |index: usize| {
        rt.play_browse_recording(
            page.scope.clone(), index, format!("ncm:{}", index + 1), json!({}), false, cancel.clone(),
        )
    };
    // Check the retry bound before the engine starts prefetching the next track.
    let err = play(1).await.unwrap_err().to_string();
    assert!(err.contains("500") && !err.contains("MV"), "{err}");
    assert_eq!(
        *requests.lock().unwrap(),
        ["http://recordings.example/song.wav?unavailable-false",
         "http://recordings.example/song.wav?unavailable-true"]
    );
    let current = play(0).await.unwrap().window.unwrap().current.unwrap();
    assert_eq!(current.track_id, "ncm:1");
    assert!(engine.playback_info().unwrap().source.starts_with("twilight-provider://audio/"));
    assert!(requests.lock().unwrap()[2].ends_with("?stale"));
    assert!(requests.lock().unwrap()[3].ends_with("?fresh"));

    let pm = rt.plugin_manager();
    let mv = || pm.resolve_provider_movie(ID, "ncm", &page.items[0], "auto", false);
    for _ in 0..3 {
        assert!(matches!(mv().await, Err(PluginError::Runtime(_))));
    }
    assert!(matches!(mv().await, Err(PluginError::CircuitOpen(_))));
    let err = play(1).await.unwrap_err().to_string();
    assert!(err.contains("500") && !err.contains("MV"), "{err}");
    let retained = rt.app().playback().snapshot().window.unwrap().current.unwrap();
    assert_eq!(retained.entry_id, current.entry_id);
    let again = play(0).await.unwrap().window.unwrap().current.unwrap();
    assert_eq!(again.track_id, "ncm:1");
    assert!(matches!(mv().await, Err(PluginError::CircuitOpen(_))));
    rt.shutdown_async().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scoped_provider_list_keeps_every_occurrence_and_renews_audio_on_jump() {
    let (proxy, requests, server) = audio_server().await;
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("plugins");
    let dir = plugins.join("com.example.harbor");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"),json!({"id":"com.example.harbor","version":"1.0.0","name":"Harbor","description":"fixture","author":"Twilight QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string()).unwrap();
    fs::write(
        dir.join("index.mjs"),
        include_str!("../../../scripts/fixtures/streaming-provider/index.mjs"),
    )
    .unwrap();
    let e = Arc::new(Engine::new().unwrap());
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path().join("profile"), Some(e.clone()));
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(temp.path().join("absent"));
    cfg.proxy = Some(proxy);
    cfg.auto_activate_bundled_providers = false;
    let mut cold_config = cfg.clone();
    cold_config.native_engine = None;
    let rt = TwilightRuntime::new(cfg).unwrap();
    bridge_output(&rt);
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled("com.example.harbor", true)
        .await
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let source = json!({"providerId":"harbor","method":"fetchPlaylistTracksPage","args":["tides",0,200,false],"paging":{"offsetArg":1,"limitArg":2}});
    let first = rt.open_provider_browse(source, &cancel).await.unwrap();
    assert_eq!(
        (first.items.len(), first.loaded, first.total, first.complete),
        (200, 200, 405, false)
    );
    let second = rt
        .provider_browse_window(&first.scope, 200, 200, &json!({}), &cancel)
        .await
        .unwrap();
    assert_eq!(second.items[1]["title"], "Cape Mendocino");
    assert!(
        requests.lock().unwrap().is_empty(),
        "browsing fetched audio"
    );
    let playing = rt
        .play_browse_recording(
            first.scope.clone(),
            201,
            "harbor:201".into(),
            json!({}),
            false,
            cancel.clone(),
        )
        .await
        .unwrap();
    let win = playing.window.unwrap();
    let cur = win.current.unwrap();
    assert_eq!(win.queue.total, 405);
    assert_eq!(
        rt.queue_playlist_origin(&win.queue.id).unwrap(),
        Some(("harbor".to_string(), json!("tides")))
    );
    assert_eq!(cur.position, 201);
    assert_eq!(cur.track_id, "harbor:201");
    assert!(
        e.playback_info()
            .unwrap()
            .source
            .starts_with("twilight-provider://audio/")
    );
    let page =
        twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &win.queue.id, 0, 405)
            .unwrap();
    assert_eq!(page.items[7].track_id, page.items[199].track_id);
    assert_ne!(page.items[7].entry_id, page.items[199].entry_id);
    assert!(page.items.iter().all(|s| {
        !s.snapshot_json
            .as_ref()
            .unwrap()
            .contains("recordings.example")
    }));
    let loaded = requests.lock().unwrap().clone();
    assert!(!loaded.is_empty());
    assert!(
        loaded
            .iter()
            .all(|s| s.contains("201") || s.contains("202")),
        "eager audio: {loaded:?}"
    );
    let liked = rt.toggle_playing_favorite(cur.entry_id).await.unwrap();
    assert!(liked);
    let jumped = {
        let app = rt.app().clone();
        tokio::task::spawn_blocking(move || app.playback().jump_to_queue_index(404, None, true))
            .await
            .unwrap()
            .unwrap()
    };
    let last = jumped.window.unwrap().current.unwrap();
    assert_eq!(last.track_id, "harbor:404");
    assert!(requests.lock().unwrap().iter().any(|s| s.contains("404")));
    let epoch = rt.plugin_manager().provider_epoch();
    rt.observe_favorite(Some(&last));
    for _ in 0..50 {
        if !rt.observe_favorite(Some(&last)).loading { break; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let f = rt.observe_favorite(Some(&last));
    assert_eq!(rt.plugin_manager().provider_epoch(),epoch,"a read of isTrackLiked invalidated the provider registration");
    assert!(!f.loading && f.available && !f.liked, "{f:?}");
    let prior = rt.app().playback().snapshot().window.unwrap().queue.id;
    assert!(
        rt.play_browse_recording(
            first.scope.clone(),
            201,
            "harbor:999".into(),
            json!({}),
            false,
            cancel.clone()
        )
        .await
        .is_err()
    );
    assert_eq!(
        rt.app().playback().snapshot().window.unwrap().queue.id,
        prior
    );
    let search = rt
        .search_collections(
            twilight_core::CollectionSearchRequest {
                query: "Tide".into(),
                kind: twilight_core::twilight_db::collection_search::Kind::Playlists,
                scope: twilight_core::SongSearchScope::Provider("harbor".into()),
                offset: 0,
                limit: 30,
            },
            cancel.clone(),
        )
        .await
        .unwrap();
    let key = twilight_core::hub::collection_key(&search.items[0]);
    let search = Arc::new(search);
    let detail = rt
        .open_collection(search.clone(), &key, 0, None, cancel.clone())
        .await
        .unwrap();
    let second = Arc::new(
        rt.open_collection(
            search,
            &key,
            detail.next_offset.unwrap(),
            detail.provider_tracks,
            cancel.clone(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(second.display_offset, 30);
    let row_key = twilight_core::SongSearchPage::row_key(&second.songs.items[4].track).unwrap();
    let from_search = rt
        .play_provider_collection_row(second, 4, &row_key, cancel.clone())
        .await
        .unwrap()
        .window
        .unwrap();
    assert_eq!(
        (
            from_search.queue.total,
            from_search.current.unwrap().position
        ),
        (405, 34)
    );
    // Select the last occurrence in this new queue before saving and reopening it.
    let app = rt.app().clone();
    let last =
        tokio::task::spawn_blocking(move || app.playback().jump_to_queue_index(404, None, true))
            .await
            .unwrap()
            .unwrap()
            .window
            .unwrap()
            .current
            .unwrap();
    let prior = from_search.queue.id;
    let lib = rt
        .provider_library(Some("harbor".into()), false, cancel.clone())
        .await
        .unwrap();
    assert!(lib.logged_in && lib.profile.is_null());
    assert_eq!(lib.playlists[0]["name"], "Tide Tables");
    let filtered =
        json!({"query":"Cape Mendocino","sort":"title","direction":"desc","complete":true});
    let f = rt
        .provider_browse_window(&first.scope, 0, 200, &filtered, &cancel)
        .await
        .unwrap();
    assert_eq!((f.total, f.positions[0]), (1, 201));
    rt.app()
        .update_settings(|s| {
            s.playback_resume_mode = twilight_core::PlaybackResumeMode::TrackAndPosition
        })
        .unwrap();
    rt.app().playback().pause().unwrap();
    rt.app().playback().seek(6.).unwrap();
    rt.close_provider_browse(&first.scope).await.unwrap();
    rt.shutdown_async().await.unwrap();
    drop(rt);
    drop(e);
    let original_count = requests.lock().unwrap().len();
    let fresh = Arc::new(Engine::new().unwrap());
    cold_config.native_engine = Some(fresh.clone());
    let rt = TwilightRuntime::new(cold_config).unwrap();
    bridge_output(&rt);
    rt.initialize_async().await.unwrap();
    let restored = rt.app().playback().snapshot();
    let queue = restored.window.as_ref().unwrap();
    assert_eq!(queue.queue.id, prior);
    assert_eq!(queue.current.as_ref().unwrap().entry_id, last.entry_id);
    assert_eq!(queue.queue.total, 405);
    assert!(
        (restored.clock.position - 6.).abs() < 0.1,
        "restored {:?}",
        restored.clock
    );
    assert_eq!(
        requests.lock().unwrap().len(),
        original_count,
        "restoring a paused session must not open a recording"
    );
    let app = rt.app().clone();
    let resumed = tokio::task::spawn_blocking(move || app.playback().play())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resumed.window.unwrap().current.unwrap().position, 404);
    assert!(
        fresh
            .playback_info()
            .unwrap()
            .source
            .starts_with("twilight-provider://audio/")
    );
    assert!(
        requests.lock().unwrap()[original_count..]
            .iter()
            .any(|s| s.contains("404"))
    );
    let home = rt
        .provider_library(Some("harbor".into()), false, cancel.clone())
        .await
        .unwrap();
    let detail = rt
        .open_library_playlist(&home, &home.playlists[0], false, &cancel)
        .await
        .unwrap();
    let state = rt
        .play_browse_recording(
            detail.scope.clone(),
            0,
            "harbor:201".into(),
            filtered,
            false,
            cancel.clone(),
        )
        .await
        .unwrap();
    let window = state.window.unwrap();
    assert_eq!(window.queue.total, 1);
    assert_eq!(window.current.unwrap().track_id, "harbor:201");
    use twilight_core::{BrowseCommand as Act, BrowseReceipt, BrowseSelection, PlaybackOrderMode};
    let selection = BrowseSelection {
        row: 201,
        track_id: "harbor:201".into(),
        ranges: vec![7..8, 199..203],
        order: json!({}),
    };
    let operate = |s: BrowseSelection, cmd| {
        rt.run_browse_command(detail.scope.clone(), s, cmd, cancel.clone())
    };
    let next = BrowseSelection {
        row: 202,
        track_id: "harbor:202".into(),
        ranges: std::iter::once(202..203).collect(),
        order: json!({}),
    };
    let original = rt
        .app()
        .playback()
        .snapshot()
        .window
        .unwrap()
        .current
        .unwrap();
    operate(next, Act::PlayNext).await.unwrap();
    let edited = rt.app().playback().snapshot().window.unwrap();
    assert_eq!(edited.queue.total, 2);
    assert_eq!(edited.current.unwrap().entry_id, original.entry_id);
    assert_eq!(edited.next.unwrap().track_id, "harbor:202");
    let copied = operate(selection.clone(), Act::Copy).await.unwrap();
    let BrowseReceipt::Copy(text) = copied else {
        panic!("expected clipboard receipt")
    };
    assert_eq!(text.lines().count(), 5);
    assert_eq!(
        text.lines()
            .filter(|s| *s == "Station 007 - Meridian Ensemble")
            .count(),
        2
    );
    assert!(
        !rt.browse_menu_info(&detail.scope, &selection, &cancel)
            .await
            .unwrap()
            .favorite
    );
    operate(selection.clone(), Act::Favorite(true))
        .await
        .unwrap();
    assert!(
        rt.browse_menu_info(&detail.scope, &selection, &cancel)
            .await
            .unwrap()
            .favorite
    );
    operate(
        selection.clone(),
        Act::Aggregate {
            target: None,
            name: "Coast Mix".into(),
        },
    )
    .await
    .unwrap();
    let info = rt
        .browse_menu_info(&detail.scope, &selection, &cancel)
        .await
        .unwrap();
    let (id, _) = info
        .aggregates
        .iter()
        .find(|(_, n)| n == "Coast Mix")
        .unwrap();
    operate(
        selection.clone(),
        Act::Aggregate {
            target: Some(id.clone()),
            name: String::new(),
        },
    )
    .await
    .unwrap();
    let view = Arc::new(
        twilight_core::twilight_db::playlist_view::open_playlist(
            rt.app().db(),
            id,
            &Default::default(),
        )
        .unwrap(),
    );
    assert_eq!(view.entry_ids.len(), 4);
    assert!(view.aggregate.is_some());
    let played = rt
        .play_saved_playlist(view, 2, PlaybackOrderMode::Sequential, cancel.clone())
        .await
        .unwrap()
        .window
        .unwrap();
    assert_eq!(played.queue.total, 4);
    assert_eq!(played.current.unwrap().track_id, "harbor:201");
    rt.set_plugin_enabled("com.example.harbor", false)
        .await
        .unwrap();
    assert!(
        rt.provider_browse_window(&detail.scope, 0, 200, &json!({}), &cancel)
            .await
            .is_err()
    );
    rt.set_plugin_enabled("com.example.harbor", true)
        .await
        .unwrap();
    assert!(
        rt.provider_browse_window(&detail.scope, 0, 200, &json!({}), &cancel)
            .await
            .is_err(),
        "a re-enabled registration must not inherit an old display session"
    );
    rt.close_provider_browse(&detail.scope).await.unwrap();
    rt.app().playback().stop().unwrap();
    rt.shutdown_async().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn account_changes_release_private_pages_and_keep_each_users_playlist_order() {
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("plugins");
    let dir = plugins.join("com.example.tide-account");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"),json!({"id":"com.example.tide-account","version":"1.0.0","name":"Tide Account","description":"Local session fixture","author":"Twilight QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string()).unwrap();
    fs::write(dir.join("index.mjs"),r#"let who=null,calls=0;export async function activate(ctx){
      await ctx.twilight.providers.register({id:'tide-account',name:'Tide Account',capabilities:['login','library','playlist'],
        async checkLogin(){return {loggedIn:who!==null,profile:who===null?null:{userId:who,nickname:who}}},
        async loginWithServer(_url,name){who=name;return {loggedIn:true}},async logout(){who=null},
        async fetchUserLibrary(){if(who===null)throw Error('private page read before sign-in');calls++;
          return {likedPlaylist:null,playlists:[{id:7,name:who+' Seven',owned:true},{id:'bay',name:who+' Bay',owned:false}]}},
        async fetchPlaylistTracks(id){return [{id:'tide:7',title:who+':'+id,artist:'Tide',album:'Bay',duration:20,source:'tide-account'},{id:'local:tide-mix',title:'Catalog Cut',artist:'Tide',album:'Bay',duration:22,source:'local',filePath:'old-library-path.wav'}]}
      })}
    "#).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(
        temp.path().join("profile"),
        Some(Arc::new(Engine::new().unwrap())),
    );
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(temp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.initialize_async().await.unwrap();
    let plugin = "com.example.tide-account";
    let provider = "tide-account";
    rt.set_plugin_enabled(plugin, true).await.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let read = || rt.provider_library(Some(provider.into()), false, cancel.clone());
    let guest = read().await.unwrap();
    assert!(!guest.logged_in && guest.playlists.is_empty() && guest.error.is_none());
    let pm = rt.plugin_manager();
    pm.invoke_provider(
        plugin,
        provider,
        "loginWithServer",
        &[json!("https://tide.example"), json!("North"), json!("")],
        None,
    )
    .await
    .unwrap();
    let mut north = read().await.unwrap();
    assert!(north.logged_in);
    assert_eq!(north.profile["nickname"], "North");
    let page = rt
        .open_library_playlist(&north, &north.playlists[0], false, &cancel)
        .await
        .unwrap();
    assert_eq!(page.items[0]["title"], "North:7");
    let path = temp
        .path()
        .join("moved-library-cut.wav")
        .to_string_lossy()
        .into_owned();
    fs::write(&path, wav_fixture()).unwrap();
    use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
    upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "local:tide-mix".into(),
            source: "local".into(),
            title: "Catalog Cut".into(),
            artist: "Tide".into(),
            album: "Bay".into(),
            file_path: path.clone(),
            ..Default::default()
        }],
    )
    .unwrap();
    let mixed = rt
        .play_browse_recording(
            page.scope.clone(),
            1,
            "local:tide-mix".into(),
            json!({}),
            false,
            cancel.clone(),
        )
        .await
        .unwrap()
        .window
        .unwrap();
    let local = mixed.current.unwrap();
    assert_eq!(mixed.queue.total, 2);
    assert_eq!(local.position, 1);
    assert!(local.snapshot_json.is_none());
    assert_eq!(
        std::path::Path::new(&local.track.unwrap().portable_path),
        std::path::Path::new(&path)
    );
    north.move_playlist(&rt, "bay", "7");
    assert_eq!(read().await.unwrap().playlists[0]["id"], "bay");
    pm.invoke_provider(plugin, provider, "logout", &[], None)
        .await
        .unwrap();
    pm.invoke_provider(
        plugin,
        provider,
        "loginWithServer",
        &[json!("https://tide.example"), json!("South"), json!("")],
        None,
    )
    .await
    .unwrap();
    let south = read().await.unwrap();
    assert_eq!(south.profile["nickname"], "South");
    assert_eq!(south.playlists[0]["id"], 7);
    assert!(
        rt.provider_browse_window(&page.scope, 0, 200, &json!({}), &cancel)
            .await
            .is_err()
    );
    assert!(
        rt.open_library_playlist(&north, &north.playlists[0], false, &cancel)
            .await
            .is_err()
    );
    rt.close_provider_browse(&page.scope).await.unwrap();
    rt.shutdown_async().await.unwrap()
}
