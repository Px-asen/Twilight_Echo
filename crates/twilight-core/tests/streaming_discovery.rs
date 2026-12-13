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
use twilight_core::{
    BrowseCommand, BrowseSelection, DiscoveryKind, TwilightRuntime, TwilightRuntimeConfig,
};
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn recommendation_snapshots_and_discovery_pages_match_the_installed_provider() {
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
    let (proxy, server) = audio::serve().await;
    let engine = Arc::new(twilight_core::tae::Engine::new().unwrap());
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("profile"), Some(engine.clone()));
    cfg.proxy = Some(proxy);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(tmp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let mut restart = cfg.clone();
    let rt = TwilightRuntime::new(cfg).unwrap();
    audio::bridge(&rt).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled("com.example.meridian", true)
        .await
        .unwrap();
    let f = Arc::new(AtomicBool::new(false));
    let ctx = rt
        .discovery_context(DiscoveryKind::Home, None, f.clone())
        .await
        .unwrap();
    assert_eq!(ctx.active.as_ref().unwrap().id, "meridian");
    assert!(ctx.logged_in);
    let first = rt.discovery_home(&ctx, false, f.clone()).await.unwrap();
    assert_eq!(
        first
            .sections
            .iter()
            .map(|s| s.tracks.len())
            .collect::<Vec<_>>(),
        [225, 8, 7]
    );
    assert_eq!(first.playlists.len(), 12);
    let dashboard = rt
        .online_dashboard_context(Some("meridian".into()), f.clone())
        .await
        .unwrap();
    assert!(!rt.online_dashboard_changed(&dashboard).await);
    assert!(!rt.online_dashboard_needs_login("local", &f).await.unwrap());
    assert!(
        rt.online_dashboard_needs_login("removed-provider", &f)
            .await
            .is_err()
    );
    let feed = rt.online_dashboard_feed(&dashboard, &f).await.unwrap();
    let (title, rows) = feed.songs.unwrap();
    assert_eq!(rows.len(), 12);
    assert_eq!(title, first.sections[0].definition.title);
    let (_, lists) = feed.playlists.unwrap();
    assert_eq!(lists.len(), 6);
    let home = rt
        .open_discovery_section(&dashboard, &rows, &f)
        .await
        .unwrap();
    assert_eq!(home.total, 12);
    assert_eq!(home.items[5]["id"], rows[5]["id"]);
    rt.close_provider_browse(&home.scope).await.unwrap();
    let second = rt.discovery_home(&ctx, true, f.clone()).await.unwrap();
    assert_ne!(
        first.sections[0].tracks[0]["id"],
        second.sections[0].tracks[0]["id"]
    );
    let s = rt
        .open_discovery_section(&ctx, &first.sections[0].tracks, &f)
        .await
        .unwrap();
    assert_eq!(s.total, 225);
    assert!(s.complete);
    let last = rt
        .provider_browse_window(&s.scope, 200, 25, &json!({}), &f)
        .await
        .unwrap();
    assert_eq!(last.items[24]["id"], first.sections[0].tracks[224]["id"]);
    assert_eq!(s.items[144]["id"], s.items[13]["id"]);
    let sel = BrowseSelection {
        row: 224,
        track_id: last.items[24]["id"].as_str().unwrap().into(),
        ranges: std::iter::once(224..225).collect(),
        order: json!({}),
    };
    rt.run_browse_command(s.scope.clone(), sel, BrowseCommand::PlayNext, f.clone())
        .await
        .unwrap();
    assert_eq!(
        rt.app()
            .playback()
            .snapshot()
            .window
            .unwrap()
            .current
            .unwrap()
            .track_id,
        last.items[24]["id"].as_str().unwrap()
    );
    let active = rt
        .play_browse_recording(
            s.scope.clone(),
            224,
            last.items[24]["id"].as_str().unwrap().into(),
            json!({}),
            false,
            f.clone(),
        )
        .await
        .unwrap()
        .window
        .unwrap();
    assert_eq!((active.queue.total, active.queue.index), (225, 224));
    assert!(
        engine
            .playback_info()
            .unwrap()
            .source
            .starts_with("twilight-provider://audio/")
    );
    rt.close_provider_browse(&s.scope).await.unwrap();
    let public = rt
        .discovery_context(DiscoveryKind::Discover, None, f.clone())
        .await
        .unwrap();
    let landing = rt.discovery_landing(&public, false, &f).await.unwrap();
    let reopened = rt.discovery_landing(&public, false, &f).await.unwrap();
    assert_eq!(reopened.items, landing.items, "returning to Discover refetched its page");
    let refreshed = rt.discovery_landing(&public, true, &f).await.unwrap();
    assert_ne!(refreshed.items[0]["discoveryLoad"], landing.items[0]["discoveryLoad"]);
    assert_eq!(
        rt.discovery_landing(&public, false, &f).await.unwrap().items,
        refreshed.items
    );
    let cat = rt.discovery_catalogue(&public, &f).await.unwrap();
    assert_eq!(cat["hotTags"], json!(["海岸", "夜航"]));
    let p = rt
        .discovery_page(&public, "海岸", true, false, 30, &f)
        .await
        .unwrap();
    assert_eq!(
        (p.offset, p.total, p.items.len(), p.has_more),
        (30, 64, 30, true)
    );
    assert_eq!(p.items[0]["id"], "海岸-new-30");
    let detail = rt
        .open_discovery_card(&public, &p.items[0], false, &f)
        .await
        .unwrap();
    assert_eq!((detail.items.len(), detail.total), (200, 211));
    assert_eq!(
        rt.provider_browse_window(&detail.scope, 200, 25, &json!({}), &f)
            .await
            .unwrap()
            .items
            .len(),
        11
    );
    rt.close_provider_browse(&detail.scope).await.unwrap();
    let mut hq = rt
        .discovery_page(&public, "海岸", false, true, 0, &f)
        .await
        .unwrap();
    assert_eq!((hq.before, hq.items.len(), hq.has_more), (5300, 2, true));
    hq.append(
        rt.discovery_page(&public, "海岸", false, true, hq.before as usize, &f)
            .await
            .unwrap(),
    );
    assert_eq!((hq.items.len(), hq.has_more), (3, false));
    assert_eq!(
        rt.discovery_page(&public, "静海", false, false, 0, &f)
            .await
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        rt.discovery_station_batch(&ctx, true, &f)
            .await
            .unwrap()
            .len(),
        7
    );
    // A station fetches a fresh batch, selects the tapped recording and appends another source
    // only when the radar repeats itself. Neither the queue id nor the current occurrence changes.
    let started = rt
        .start_discovery_station(
            Arc::new(ctx.clone()),
            true,
            Some("meridian:5-126".into()),
            f.clone(),
        )
        .await
        .unwrap()
        .window
        .unwrap();
    assert_eq!((started.queue.total, started.queue.index), (7, 6));
    let extended = tokio::time::timeout(std::time::Duration::from_secs(6), async {
        loop {
            let w = rt.app().playback().snapshot().window.unwrap();
            if w.queue.total > 7 {
                break w;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await
        }
    })
    .await
    .unwrap();
    assert_eq!(
        (
            extended.queue.id,
            extended.queue.total,
            extended.queue.index
        ),
        (started.queue.id, 15, 6)
    );
    assert_eq!(
        extended.current.unwrap().entry_id,
        started.current.unwrap().entry_id
    );
    f.store(true, Ordering::Release);
    assert!(
        rt.discovery_page(&public, "全部", false, false, 0, &f)
            .await
            .is_err()
    );
    assert!(rt.discovery_landing(&public, false, &f).await.is_err());
    f.store(false, Ordering::Release);
    rt.set_plugin_enabled("com.example.meridian", false)
        .await
        .unwrap();
    assert!(rt.discovery_landing(&public, false, &f).await.is_err());
    assert!(
        rt.open_discovery_card(&public, &p.items[0], false, &f)
            .await
            .is_err()
    );
    assert!(
        rt.open_discovery_section(&ctx, &first.sections[0].tracks, &f)
            .await
            .is_err()
    );
    rt.set_plugin_enabled("com.example.meridian", true)
        .await
        .unwrap();
    rt.app()
        .update_settings(|s| s.playback_resume_mode = twilight_core::PlaybackResumeMode::Track)
        .unwrap();
    rt.app().playback().pause().unwrap();
    rt.shutdown_async().await.unwrap();
    drop(rt);
    drop(engine);
    // Next launch receives genuinely new station recommendations after the user resumes playback.
    let fixture = include_str!("../../../scripts/fixtures/discovery-provider/index.mjs");
    fs::write(
        plugin.join("index.mjs"),
        fixture.replace("track(101 + i, 4)", "track(301 + i, 4)"),
    )
    .unwrap();
    restart.native_engine = Some(Arc::new(twilight_core::tae::Engine::new().unwrap()));
    let cold = TwilightRuntime::new(restart).unwrap();
    audio::bridge(&cold).unwrap();
    cold.initialize_async().await.unwrap();
    let paused = cold.app().playback().snapshot();
    assert_ne!(
        paused.clock.state,
        twilight_core::PlaybackTransportState::Playing
    );
    let old = paused.window.unwrap();
    assert_eq!(old.queue.total, 15);
    cold.app()
        .playback()
        .jump_to_queue_index(14, None, true)
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(6), async {
        loop {
            let w = cold.app().playback().snapshot().window.unwrap();
            if w.queue.total == 23 {
                assert_eq!(w.queue.id, old.queue.id);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await
        }
    })
    .await
    .unwrap();
    cold.shutdown_async().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn signed_out_dashboard_uses_public_collections_without_reading_personal_recommendations() {
    let tmp = tempfile::tempdir().unwrap();
    let plugins = tmp.path().join("plugins");
    let home = plugins.join("com.example.meridian");
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join("plugin.json"),
        include_str!("../../../scripts/fixtures/discovery-provider/plugin.json"),
    )
    .unwrap();
    let plugin = r#"export async function activate(ctx){await ctx.twilight.providers.register({
        id:'meridian',name:'Meridian Radio',capabilities:['login','library','playlist'],
        ui:{icon:'pi pi-compass',authType:'settings',streamingHome:{requiresLogin:true},streamingSections:[{id:'private',title:'Private',method:'fetchRecommendSongs'}]},
        async checkLogin(){return {loggedIn:false,profile:null}},
        async fetchRecommendSongs(){throw new Error('private songs called while signed out')},
        async fetchRecommendPlaylists(){throw new Error('private playlists called while signed out')},
        async fetchDiscoveryPlaylists(tag,order,count,index){
            if(tag!=='全部'||order!=='hot'||count!==6||index!==0)throw new Error('wrong public request');
            return {items:[{id:'public-1',name:'Public selection'}],total:1,hasMore:false}
        }
    })}"#;
    fs::write(home.join("index.mjs"), plugin).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("profile"), None);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(tmp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled("com.example.meridian", true)
        .await
        .unwrap();
    let f = Arc::new(AtomicBool::new(false));
    let ctx = rt.online_dashboard_context(None, f.clone()).await.unwrap();
    assert!(!ctx.logged_in);
    assert!(
        rt.online_dashboard_needs_login("meridian", &f)
            .await
            .unwrap()
    );
    let result = rt.online_dashboard_feed(&ctx, &f).await.unwrap();
    assert!(result.warning.is_none(), "{:?}", result.warning);
    assert!(result.songs.unwrap().1.is_empty());
    let (label, lists) = result.playlists.unwrap();
    assert_eq!(label, "发现歌单");
    assert_eq!(lists[0]["id"], "public-1");
    rt.set_plugin_enabled("com.example.meridian", false)
        .await
        .unwrap();
    assert!(rt.online_dashboard_changed(&ctx).await);
    assert!(
        rt.online_dashboard_feed(&ctx, &f)
            .await
            .unwrap()
            .playlists
            .is_err()
    );
    rt.shutdown_async().await.unwrap();
}
