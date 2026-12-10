#[path = "fixtures/discovery_audio.rs"]
mod audio;
use serde_json::json;
use std::{fs, sync::Arc};
use twilight_core::{
    PlaybackOrderMode, TwilightRuntime, TwilightRuntimeConfig,
    twilight_db::{
        manual_members::Members,
        personal::{PlaylistItemInput, upsert_playlist},
        playlist_view::open_playlist,
    },
};
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn provider_id_placeholders_resolve_at_play_or_insert_and_remain_replayable() {
    let tmp = tempfile::tempdir().unwrap();
    let plugins = tmp.path().join("plugins");
    let dir = plugins.join("com.example.meridian");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("plugin.json"),
        include_str!("../../../scripts/fixtures/discovery-provider/plugin.json"),
    )
    .unwrap();
    fs::write(
        dir.join("index.mjs"),
        include_str!("../../../scripts/fixtures/discovery-provider/index.mjs"),
    )
    .unwrap();
    let (proxy, server) = audio::serve().await;
    let mut cfg = TwilightRuntimeConfig::isolated(
        tmp.path().join("profile"),
        Some(Arc::new(twilight_core::tae::Engine::new().unwrap())),
    );
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(tmp.path().join("empty"));
    cfg.proxy = Some(proxy);
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    rt.set_plugin_enabled("com.example.meridian", true)
        .await
        .unwrap();
    let rows=(0..3).map(|i|{let id=format!("meridian:{i}");PlaylistItemInput{entry_id:Some(format!("e{i}")),track_id:id.clone(),source:"meridian".into(),file_path:id.clone(),snapshot_json:Some(json!({"id":id,"source":"meridian","title":format!("Tide {i}"),"filePath":id,"duration":20}).to_string()),added_at:i}}).collect::<Vec<_>>();
    upsert_playlist(
        rt.app().db(),
        "mix",
        "Mixed",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &rows,
    )
    .unwrap();
    let view = Arc::new(open_playlist(rt.app().db(), "mix", &Default::default()).unwrap());
    rt.play_saved_playlist(
        view.clone(),
        1,
        PlaybackOrderMode::Sequential,
        Arc::default(),
    )
    .await
    .unwrap();
    let before = rt.app().playback().snapshot().window.unwrap();
    assert_eq!(before.current.as_ref().unwrap().track_id, "meridian:1");
    assert_eq!(before.queue.total, 3);
    let v: serde_json::Value = serde_json::from_str(
        before
            .current
            .as_ref()
            .unwrap()
            .snapshot_json
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    assert!(v["nativeProviderAudio"].is_object(), "{v}");
    assert!(v["streamUrl"].is_null());
    assert!(v["filePath"].is_null());
    let selected = Arc::new(Members::capture(rt.app().db(), &view, 2, &[]).unwrap());
    rt.enqueue_saved_members(selected, true, Arc::default())
        .await
        .unwrap();
    let q = rt.app().playback().snapshot().window.unwrap();
    assert_eq!(q.queue.total, 4);
    assert_eq!(
        q.current.as_ref().unwrap().entry_id,
        before.current.as_ref().unwrap().entry_id
    );
    rt.shutdown_async().await.unwrap();
    server.abort();
}
