//! Offline provider contracts through the actual plugin and portable browse runtimes.
use serde_json::json;
use std::{
    fs,
    sync::{Arc, atomic::AtomicBool},
};
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig};

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn every_playlist_uses_its_registered_capabilities() {
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("plugins");
    let plugin = plugins.join("com.example.windows");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(
        plugin.join("plugin.json"),
        json!({
            "id":"com.example.windows","version":"1.0.0","name":"Windows fixture",
            "description":"Playlist windows","author":"Twilight QA","license":"MIT",
            "main":"index.mjs","type":["provider"],"permissions":["network","library:read"],
            "engines":{"twilightEcho":">=0.20.0"},"apiVersion":4
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        plugin.join("index.mjs"),
        r#"
export async function activate(ctx) {
  for (const id of ['river', 'delta', 'legacy']) {
    const track = n => ({id:id+':'+n, source:id, title:'Row '+n, artist:'Fixture', duration:10})
    let reads = 0, user = 'North'
    const provider = {
      id, name:id, capabilities:['library','playlist'],
      async fetchUserLibrary(){return {playlists:[{id:123,name:'Spring'}]}},
      async fetchPlaylistTracks(){
        if (id !== 'legacy' || ++reads > 1) throw Error('unexpected full read')
        return Array.from({length:2005}, (_,n)=>track(n))
      }
    }
    if (id === 'river') {
      provider.capabilities.push('login')
      provider.checkLogin = async () => ({loggedIn:!!user,profile:user?{userId:user}:null})
      provider.logout = async () => {user = null}
      provider.loginWithServer = async (_, name) => {user = name;return {loggedIn:true}}
    }
    if (id !== 'legacy') provider.fetchPlaylistTracksPage = async (key,cursor,limit,force) => {
      if(key !== 123 || limit !== 200) throw Error('incorrect window')
      const first = cursor / 3
      const end = Math.min(2005,first+73)
      return {tracks:Array.from({length:end-first},(_,n)=>track(first+n)),
              total:id==='river'?2005:null, nextOffset:end*3, hasMore:end<2005}
    }
    await ctx.twilight.providers.register(provider)
  }
}
"#,
    )
    .unwrap();
    let mut config = TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
    config.plugins_dir = Some(plugins);
    config.bundled_plugins_dir = Some(temp.path().join("absent"));
    config.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(config).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled("com.example.windows", true)
        .await
        .unwrap();
    let f = Arc::new(AtomicBool::new(false));
    let mut held = Vec::new();
    for id in ["river", "delta", "legacy"] {
        let lib = rt
            .provider_library(Some(id.into()), false, f.clone())
            .await
            .unwrap();
        assert_eq!(lib.active.as_ref().unwrap().id, id);
        assert!(lib.playlist_cache_context().is_some());
        let first = rt
            .open_library_playlist(&lib, &lib.playlists[0], false, &f)
            .await
            .unwrap();
        assert_eq!(first.items[0]["id"], format!("{id}:0"));
        assert_eq!(first.total_known, id != "delta");
        assert_eq!(first.complete, id == "legacy");
        assert_eq!(first.loaded, if id == "legacy" { 2005 } else { 73 });
        assert!(rt.cached_browse_is_current(&first.scope, &f).await);
        let next = rt
            .provider_browse_window(&first.scope, 0, 200, &json!({}), &f)
            .await
            .unwrap();
        assert_eq!(next.items[199]["id"], format!("{id}:199"));
        let deep = rt
            .provider_browse_window(&first.scope, 400, 200, &json!({}), &f)
            .await
            .unwrap();
        assert_eq!(deep.items[99]["id"], format!("{id}:499"));
        let tail = rt
            .provider_browse_window(&first.scope, 2000, 200, &json!({}), &f)
            .await
            .unwrap();
        assert!(tail.complete && tail.total_known);
        assert_eq!((tail.items.len(), tail.total, tail.loaded), (5, 2005, 2005));
        assert_eq!(tail.duration, 20050.);
        let filtered = rt
            .provider_browse_window(
                &first.scope,
                0,
                200,
                &json!({"query":"Row 2004","sort":"title"}),
                &f,
            )
            .await
            .unwrap();
        assert_eq!(filtered.total, 1);
        assert_eq!(filtered.items[0]["id"], format!("{id}:2004"));
        held.push(first.scope);
    }
    let closed = held.pop().unwrap();
    rt.close_provider_browse(&closed).await.unwrap();
    assert!(!rt.cached_browse_is_current(&closed, &f).await);
    let read = || rt.provider_library(Some("river".into()), false, f.clone());
    let before = read().await.unwrap();
    let pm = rt.plugin_manager();
    pm.invoke_provider("com.example.windows", "river", "logout", &[], None)
        .await
        .unwrap();
    assert!(!rt.cached_browse_is_current(&held[0], &f).await);
    assert!(read().await.unwrap().playlist_cache_context().is_none());
    pm.invoke_provider(
        "com.example.windows",
        "river",
        "loginWithServer",
        &[json!("https://river.example"), json!("South"), json!("")],
        None,
    )
    .await
    .unwrap();
    let after = read().await.unwrap();
    assert_ne!(
        before.playlist_cache_context(),
        after.playlist_cache_context()
    );
    assert_eq!(before.playlists[0]["id"], after.playlists[0]["id"]);
    assert!(
        rt.open_library_playlist(&before, &before.playlists[0], false, &f)
            .await
            .is_err()
    );
    assert!(!rt.cached_browse_is_current(&held[0], &f).await);
    assert!(rt.cached_browse_is_current(&held[1], &f).await);
    rt.set_plugin_enabled("com.example.windows", false)
        .await
        .unwrap();
    for scope in held {
        assert!(!rt.cached_browse_is_current(&scope, &f).await);
        rt.close_provider_browse(&scope).await.unwrap();
    }
    rt.shutdown_async().await.unwrap();
}
