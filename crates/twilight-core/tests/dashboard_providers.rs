#![cfg(feature = "provider-fixtures")]

use serde_json::json;
use std::sync::{Arc, atomic::AtomicBool};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    twilight_plugins::runtime::official_bili_fixture::install_pinned,
};

const BILI: &str = "com.twilightecho.provider.bilibili";
const YTM: &str = "com.twilightecho.provider.ytmusic";

async fn runtime(root: &std::path::Path, id: &str, package: &str) -> Arc<TwilightRuntime> {
    let bundled = root.join("bundled");
    install_pinned(package, &bundled.join(id)).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.bundled_plugins_dir = Some(bundled);
    cfg.offline_bilibili_fixture = true;
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.plugin_manager().discover_plugins().await.unwrap();
    rt.plugin_manager().ensure_plugin_active(id).await.unwrap();
    rt
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bilibili_folders_and_parts_are_playable_without_duplicating_the_liked_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let rt = runtime(tmp.path(), BILI, "bilibili-0.1.18").await;
    let f = Arc::new(AtomicBool::new(false));
    let signed_out = rt
        .online_dashboard_context(Some("bili".into()), f.clone())
        .await
        .unwrap();
    assert!(!signed_out.logged_in);
    assert!(signed_out.dashboard_uses_favorites());
    assert!(!signed_out.dashboard_has_recommendations());
    let empty = rt.online_dashboard_feed(&signed_out, &f).await.unwrap();
    assert!(!empty.from_library);
    assert!(empty.playlists.unwrap().1.is_empty());
    rt.plugin_manager().settings_repository().set(BILI, "auth", json!({"cookie":"fixture=offline; buvid3=offline; bili_jct=favorite-qa; SESSDATA=offline-bili-qr"}), false).unwrap();
    let ctx = rt
        .online_dashboard_context(Some("bili".into()), f.clone())
        .await
        .unwrap();
    assert!(ctx.logged_in, "{:?}", ctx.warning);
    let feed = rt.online_dashboard_feed(&ctx, &f).await.unwrap();
    assert!(feed.from_library, "{feed:?}");
    let (title, folders) = feed.playlists.unwrap();
    assert_eq!(title, "我的收藏夹");
    assert_eq!(folders.len(), 2);
    assert_eq!(folders[0]["id"], "41001");
    let (_, tracks) = feed.songs.unwrap();
    assert_eq!(tracks.len(), 3);
    assert_eq!(tracks[1]["id"], "bili:BV1Qx411c7A1:8402");
    let queue = rt.open_discovery_section(&ctx, &tracks, &f).await.unwrap();
    assert_eq!(queue.items[1]["id"], tracks[1]["id"]);
    rt.close_provider_browse(&queue.scope).await.unwrap();
    let folder = rt
        .open_discovery_card(&ctx, &folders[0], false, &f)
        .await
        .unwrap();
    assert_eq!(folder.items.len(), 3);
    rt.close_provider_browse(&folder.scope).await.unwrap();
    rt.shutdown_async().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn youtube_home_uses_public_rails_then_signed_in_library_when_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let rt = runtime(tmp.path(), YTM, "ytmusic-1.0.5").await;
    let f = Arc::new(AtomicBool::new(false));
    let ctx = rt
        .online_dashboard_context(Some("ytm".into()), f.clone())
        .await
        .unwrap();
    assert!(!ctx.logged_in);
    assert!(ctx.dashboard_has_recommendations());
    assert!(!rt.online_dashboard_needs_login("ytm", &f).await.unwrap());
    let feed = rt.online_dashboard_feed(&ctx, &f).await.unwrap();
    assert!(!rt.online_dashboard_changed(&ctx).await);
    assert!(!feed.from_library);
    let (_, tracks) = feed.songs.unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["id"], "ytm:offline1234");
    assert_eq!(tracks[0]["artist"], "东岸录音组");
    assert_eq!(tracks[1]["id"], "ytm:offline5678");
    assert_eq!(feed.playlists.unwrap().1[0]["id"], "PL-demo");
    let queue = rt.open_discovery_section(&ctx, &tracks, &f).await.unwrap();
    assert_eq!(queue.items[0]["id"], tracks[0]["id"]);
    rt.close_provider_browse(&queue.scope).await.unwrap();
    rt.plugin_manager()
        .invoke_command(
            YTM,
            "ytmusic.accountSettings",
            &[json!({"cookie":"SAPISID=private-library-demo-only"})],
        )
        .await
        .unwrap();
    assert!(rt.online_dashboard_changed(&ctx).await);
    let stale = rt.online_dashboard_feed(&ctx, &f).await.unwrap();
    assert!(stale.songs.is_err() && stale.playlists.is_err());
    let ctx = rt
        .online_dashboard_context(Some("ytm".into()), f.clone())
        .await
        .unwrap();
    assert!(ctx.logged_in, "{:?}", ctx.warning);
    let feed = rt.online_dashboard_feed(&ctx, &f).await.unwrap();
    assert!(feed.from_library, "{feed:?}");
    assert!(feed.songs.unwrap().1.is_empty());
    let (title, cards) = feed.playlists.unwrap();
    assert_eq!(title, "我的歌单");
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[1]["id"], "PL-local-17");
    rt.shutdown_async().await.unwrap();
}
