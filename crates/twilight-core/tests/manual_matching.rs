use serde_json::json;
use std::{
    fs,
    sync::{Arc, atomic::AtomicBool},
};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    external_import::ExternalImports,
    twilight_db::{
        library::{self, TrackInput, TrackPatch, metadata_match},
        personal::{self, PlaylistItemInput},
    },
};

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn manual_matching_uses_original_ranking_policy_and_version_fences() {
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("plugins");
    let plugin = plugins.join("fixture");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("plugin.json"),json!({"id":"com.example.manualmatch","name":"Manual match fixture","version":"1.0.0","description":"Test","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string()).unwrap();
    fs::write(plugin.join("index.js"),r#"module.exports={async activate(ctx){await ctx.twilight.mediaProviders.register({id:'fixture',name:'Fixture',capabilities:['search'],async searchSongs(query){
      if(query.startsWith('Slow'))await new Promise(resolve=>setTimeout(resolve,300));
      if(query.startsWith('Missing'))return {items:[],total:0};
      const title=query.startsWith('Slow')?'Slow':'Tide';
      return {items:[{id:'fixture:wrong',source:'fixture',title,artist:'Other',album:'Wrong',duration:180},{id:'fixture:best',source:'fixture',title,artist:'Artist',album:'Matched album',duration:180,genre:'Jazz',cover:'https://example.org/cover.jpg',coverSource:'https://example.org/cover.jpg',lyrics:'[00:00] provider',streamUrl:'https://example.org/transient'}],total:2};
    }});}}"#).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(temp.path().join("empty"));
    cfg.auto_activate_bundled_providers = false;
    let rt = Arc::new(TwilightRuntime::bootstrap(cfg).await.unwrap());
    rt.set_plugin_enabled("com.example.manualmatch", true)
        .await
        .unwrap();
    rt.plugin_manager()
        .ensure_plugin_active("com.example.manualmatch")
        .await
        .unwrap();
    let owner = ExternalImports::new(&rt);
    let d = rt.app().db();
    library::upsert_tracks(
        d,
        &[TrackInput {
            id: "local:a".into(),
            source: "local".into(),
            title: "Tide".into(),
            artist: "Artist".into(),
            album: "Unknown".into(),
            file_path: "D:/Music/a.flac".into(),
            duration: 180.,
            source_payload_json: Some(
                json!({"custom":"keep","lyrics":"embedded","lyricsSource":"embedded"}).to_string(),
            ),
            ..Default::default()
        }],
    )
    .unwrap();
    assert_eq!(
        owner
            .rematch_metadata("local:a".into(), 1, Arc::default())
            .await
            .unwrap(),
        Some("Tide".into())
    );
    let v = metadata_match::read(d, "local:a", 2).unwrap();
    assert_eq!(v["album"], "Matched album");
    assert_eq!(v["metadataMatch"]["trackId"], "fixture:best");
    assert_eq!(v["lyrics"], "embedded");
    assert_eq!(v["custom"], "keep");
    assert!(v["streamUrl"].is_null());
    owner
        .clear_metadata_match("local:a".into(), 2, Arc::default())
        .await
        .unwrap();
    assert!(metadata_match::read(d, "local:a", 3).unwrap()["metadataMatch"].is_null());
    library::patch_track(
        d,
        "local:a",
        &TrackPatch {
            title: Some("Slow".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let service = owner.clone();
    let work = tokio::spawn(async move {
        service
            .rematch_metadata("local:a".into(), 4, Arc::default())
            .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(90)).await;
    library::patch_track(
        d,
        "local:a",
        &TrackPatch {
            title: Some("Edited".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        work.await.unwrap().unwrap_err(),
        "曲目已变化，请重新打开元数据匹配"
    );
    assert!(
        owner
            .rematch_metadata("local:a".into(), 5, Arc::new(AtomicBool::new(true)))
            .await
            .is_err()
    );
    library::patch_track(
        d,
        "local:a",
        &TrackPatch {
            title: Some("Missing".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        owner
            .rematch_metadata("local:a".into(), 6, Arc::default())
            .await
            .unwrap()
            .is_none()
    );
    library::upsert_tracks(
        d,
        &[TrackInput {
            id: "local:b".into(),
            source: "local".into(),
            title: "Tide".into(),
            artist: "Artist".into(),
            album: "Unknown".into(),
            file_path: "D:/Music/b.flac".into(),
            duration: 180.,
            ..Default::default()
        }],
    )
    .unwrap();
    rt.app()
        .update_settings(|s| {
            s.cache_policy.cover = false;
            s.cache_policy.lyrics = false;
            s.cache_policy.metadata = false;
        })
        .unwrap();
    owner
        .rematch_metadata("local:b".into(), 1, Arc::default())
        .await
        .unwrap();
    let v = metadata_match::read(d, "local:b", 2).unwrap();
    assert_eq!(v["album"], "Unknown");
    assert!(v["cover"].is_null());
    assert!(v["lyrics"].is_null());
    assert!(v["metadataMatch"].is_object());
    let old = json!({"id":"old:1","source":"old","title":"Tide","artist":"Artist","album":"","duration":180,"filePath":""});
    let item = PlaylistItemInput {
        entry_id: Some("entry".into()),
        track_id: "old:1".into(),
        source: "old".into(),
        file_path: String::new(),
        snapshot_json: Some(old.to_string()),
        added_at: 1,
    };
    for id in ["one", "two"] {
        personal::upsert_playlist(
            d,
            id,
            id,
            "manual",
            "",
            None,
            false,
            None,
            None,
            std::slice::from_ref(&item),
        )
        .unwrap();
    }
    let revision = library::get_browse_revision(d, "playlists").unwrap();
    assert_eq!(
        owner
            .rematch_source(revision, old.clone(), Arc::default())
            .await
            .unwrap(),
        Some("Tide".into())
    );
    for id in ["one", "two"] {
        assert_eq!(
            personal::get_playlist_items(d, id).unwrap()[0].track_id,
            "fixture:best"
        );
    }
    assert!(
        owner
            .rematch_source(revision, old, Arc::default())
            .await
            .is_err()
    );
    rt.shutdown_async().await.unwrap();
}
