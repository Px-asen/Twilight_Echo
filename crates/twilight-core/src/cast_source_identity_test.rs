//! End-to-end source resolution against an installed, enabled fixture package. The public
//! address is intentionally non-routable: this test checks the source/lease, not a network.
use super::*;
use crate::{TwilightRuntime, TwilightRuntimeConfig, hub::provider_audio};
use serde_json::json;
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cast_uses_bound_owner_and_resolved_media_not_snapshot_fallbacks() {
    const ID: &str = "com.example.cast-source";
    const SRC: &str = "castfixture";
    const URL: &str = "https://audio.example.invalid/selected.flac";
    let t = tempfile::tempdir().unwrap();
    let pkg = t.path().join("bundled/installed");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("plugin.json"),json!({"id":ID,"name":"Cast source fixture","version":"1.0.0","description":"offline","author":"QA","license":"MIT","type":["provider"],"main":"index.mjs","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network","settings","library:read"]}).to_string()).unwrap();
    let file = t.path().join("library/only-local.wav");
    std::fs::create_dir(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"fixture").unwrap();
    std::fs::write(pkg.join("index.mjs"), format!(r#"export async function activate(c){{await c.twilight.providers.register({{id:'{SRC}',name:'Cast fixture',capabilities:['playbackUrl'],getPlaybackUrl:t=>{{
    if(t.nativeProviderAudio)throw Error('host-only binding leaked to plugin');
    return ({{direct:'{URL}',private:'http://127.0.0.1/track',ticket:'twilight-media:fixture',local:{path}}})[t.id]||null
    }}}})}}"#,path=json!(file.to_string_lossy()))).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(t.path().join("profile"), None);
    cfg.bundled_plugins_dir = Some(t.path().join("bundled"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    rt.plugin_manager().ensure_plugin_active(ID).await.unwrap();
    rt.app()
        .update_settings(|s| {
            s.library_folders = vec![file.parent().unwrap().to_string_lossy().into()]
        })
        .unwrap();
    let entry = |id: &str, plugin: &str| {
        let item=provider_audio::queue_item(&json!({"id":id,"title":"same title","url":"https://wrong.example.invalid/ignored","filePath":file}),SRC,plugin,"standard").unwrap();
        QueueEntryView {
            entry_id: "chosen".into(),
            position: 1,
            original_position: 1,
            track_id: item.track_id,
            snapshot_json: item.snapshot_json,
            track: None,
        }
    };
    let resolved = CastTrack::from_entry(&rt, &entry("direct", ID))
        .await
        .unwrap();
    assert!(resolved.remote);
    assert_eq!(resolved.prepare(&rt).await.unwrap().source, URL);
    for id in ["private", "ticket", "local", "missing"] {
        assert!(
            CastTrack::from_entry(&rt, &entry(id, ID)).await.is_err(),
            "{id}"
        );
    }
    assert!(
        CastTrack::from_entry(&rt, &entry("direct", "com.example.foreign-owner"))
            .await
            .is_err()
    );
    let mut wrong = entry("direct", ID);
    wrong.track_id = "other".into();
    assert!(CastTrack::from_entry(&rt, &wrong).await.is_err());
    rt.shutdown_async().await.unwrap();
}
