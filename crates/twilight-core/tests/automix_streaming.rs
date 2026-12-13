#[path = "fixtures/discovery_audio.rs"]
mod audio;
use serde_json::json;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use twilight_core::{DiscoveryKind, TwilightRuntime, TwilightRuntimeConfig};

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn natural_automix_cancellation_leaves_latest_streaming_selection_playable() {
    use std::time::Duration;
    use twilight_core::tae::{AutoMixMode, Engine, PlaybackState};

    let tmp = tempfile::tempdir().unwrap();
    let plugins = tmp.path().join("plugins");
    let plugin = plugins.join("com.example.meridian");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(
        plugin.join("plugin.json"),
        include_str!("../../../scripts/fixtures/discovery-provider/plugin.json"),
    )
    .unwrap();
    fs::write(
        plugin.join("index.mjs"),
        include_str!("../../../scripts/fixtures/discovery-provider/index.mjs"),
    )
    .unwrap();

    let barrier = Arc::new(audio::ReadBarrier {
        recording: "track=meridian%3A1-0",
        started: Default::default(),
        resume: Default::default(),
    });
    let (proxy, server) = audio::serve_with_barrier(Some(barrier.clone())).await;
    let engine = Arc::new(Engine::new().unwrap());
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("profile"), Some(engine.clone()));
    cfg.proxy = Some(proxy);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(tmp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    audio::bridge(&rt).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled("com.example.meridian", true)
        .await
        .unwrap();
    rt.app()
        .update_settings(|s| s.auto_mix_mode = AutoMixMode::SmartTransition)
        .unwrap();
    assert_eq!(engine.playback_info().unwrap().auto_mix_mode, "natural");

    let cancel_first = Arc::new(AtomicBool::new(false));
    let ctx = rt
        .discovery_context(DiscoveryKind::Home, None, cancel_first.clone())
        .await
        .unwrap();
    let feed = rt
        .discovery_home(&ctx, false, cancel_first.clone())
        .await
        .unwrap();
    let tracks = &feed.sections[0].tracks[..2];
    let page = rt
        .open_discovery_section(&ctx, tracks, &cancel_first)
        .await
        .unwrap();
    let first_id = page.items[0]["id"].as_str().unwrap().to_owned();
    let latest_id = page.items[1]["id"].as_str().unwrap().to_owned();
    assert_eq!(first_id, "meridian:1-0");
    let first = {
        let rt = rt.clone();
        let scope = page.scope.clone();
        let cancel = cancel_first.clone();
        tokio::spawn(async move {
            rt.play_browse_recording(scope, 0, first_id, json!({}), false, cancel)
                .await
        })
    };

    tokio::time::timeout(Duration::from_secs(10), barrier.started.notified())
        .await
        .expect("first selection never began buffering");
    let transport = rt.app().playback().snapshot().clock;
    engine.cancel_native_automix().unwrap();
    let after = rt.app().playback().snapshot().clock;
    assert_eq!(
        (after.state, after.epoch),
        (transport.state, transport.epoch)
    );
    cancel_first.store(true, Ordering::Release);

    let latest = tokio::time::timeout(
        Duration::from_secs(10),
        rt.play_browse_recording(
            page.scope.clone(),
            1,
            latest_id.clone(),
            json!({}),
            false,
            Arc::new(AtomicBool::new(false)),
        ),
    )
    .await
    .expect("the old buffer blocked the new selection")
    .unwrap();
    assert_eq!(latest.window.unwrap().current.unwrap().track_id, latest_id);
    barrier.resume.notify_one();
    assert!(
        first.await.unwrap().is_err(),
        "the cancelled selection still succeeded"
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let pcm = engine.pull_bridge_pcm_timeline(512, 2, 16 * 1024).unwrap();
            if pcm.is_some_and(|p| p.pcm_samples.iter().any(|sample| sample.abs() > 0.001)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the selected stream never produced audio");
    assert_eq!(
        engine.playback_info().unwrap().state,
        PlaybackState::Playing
    );

    rt.close_provider_browse(&page.scope).await.unwrap();
    rt.shutdown_async().await.unwrap();
    server.abort();
}
