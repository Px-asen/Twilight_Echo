use serde_json::json;
use std::{fs, sync::{Arc, atomic::AtomicBool}};
use twilight_core::{
    PlaybackOrderMode, TwilightRuntime, TwilightRuntimeConfig,
    queue_playlist::{Provider, Target},
    twilight_db::queue::{QueueInsertItem, read_queue_page},
};

#[tokio::test]
async fn aliased_account_ids_keep_playlist_orders_separate_across_sign_ins() {
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("plugins");
    let plugin = "com.example.profile-aliases";
    let dir = plugins.join(plugin);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"), json!({"id":plugin,"version":"1.0.0","name":"Profile aliases","description":"Offline profile fixture","author":"Twilight QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read","library:write"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string()).unwrap();
    fs::write(dir.join("index.mjs"), r#"let who=null; export async function activate(ctx) {
      await ctx.twilight.providers.register({id:'profile-aliases',name:'Profile aliases',capabilities:['login','library','playlist'],
        async checkLogin(){return {loggedIn:who!==null,profile:who===null?null:{id:who,nickname:who,avatar:'https://example.test/'+who+'.png'}}},
        async loginWithServer(_url,name){who=name;return {loggedIn:true}},async logout(){who=null},
        async fetchUserLibrary(){return {playlists:[{id:'one',name:'First',owned:true},{id:'two',name:'Second',owned:true},{id:'three',name:'Third',owned:true}]}},
        async addTracksToPlaylist(){return true},
        async fetchPlaylistTracks(){return []}
      });
    }"#).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(temp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled(plugin, true).await.unwrap();
    let manager = rt.plugin_manager();
    let source = "profile-aliases";
    let track = QueueInsertItem {
        track_id: format!("{source}:song"),
        snapshot_json: Some(json!({"title":"Song","source":source}).to_string()),
    };
    let queue = rt.app().playback().load_tracks(&[track], 0, PlaybackOrderMode::Sequential, "test", false).unwrap().window.unwrap().queue;
    let entry = read_queue_page(rt.app().db(), &queue.id, 0, 1).unwrap().items.remove(0);
    let target = Target::capture(&rt, &queue.id, queue.revision, &entry.entry_id).unwrap();
    let mut earlier: Option<Provider> = None;
    for (account, from, expected) in [
        ("North", Some("two"), vec!["two","one","three"]),
        ("South", Some("three"), vec!["three","one","two"]),
        ("North", None, vec!["two","one","three"]),
        ("South", None, vec!["three","one","two"]),
    ] {
        manager.invoke_provider(plugin, source, "loginWithServer", &[json!("https://example.test"),json!(account)], None).await.unwrap();
        let mut library = rt.provider_library(Some(source.into()), false, Arc::new(AtomicBool::new(false))).await.unwrap();
        assert_eq!(twilight_core::provider_profile::account_id(&library.profile).as_deref(), Some(account));
        assert_eq!(twilight_core::provider_profile::avatar_url(&library.profile), Some(format!("https://example.test/{account}.png").as_str()));
        if let Some(from) = from {
            assert_eq!(library.playlists[0]["id"], "one", "a new account must not inherit another account's order");
            library.move_playlist(&rt, from, "one");
            assert!(library.order_error.is_none());
            library = rt.provider_library(Some(source.into()), false, Arc::new(AtomicBool::new(false))).await.unwrap();
        }
        assert_eq!(library.playlists.iter().map(|p|p["id"].as_str().unwrap()).collect::<Vec<_>>(), expected);
        // "Add to playlist" offers the same order, and never an earlier account's list.
        if let Some(earlier) = &earlier {
            assert!(!earlier.is_current(&rt).await);
        }
        let picker = Provider::load(&rt, &target).await.unwrap().unwrap();
        assert_eq!(picker.playlists.iter().map(|p|p["id"].as_str().unwrap()).collect::<Vec<_>>(), expected);
        assert!(picker.is_current(&rt).await);
        // The library page may show this again at once, until the account changes.
        assert!(rt.library_is_current(&library).await);
        earlier = Some(picker);
        manager.invoke_provider(plugin, source, "logout", &[], None).await.unwrap();
        assert!(!rt.library_is_current(&library).await);
    }
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("streaming-playlist-order.json")).unwrap()).unwrap();
    assert_eq!(saved["profile-aliases:North"], json!(["two","one","three"]));
    assert_eq!(saved["profile-aliases:South"], json!(["three","one","two"]));
    assert!(saved.get("profile-aliases:guest").is_none());
    rt.shutdown_async().await.unwrap();
}
