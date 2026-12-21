#![cfg(feature = "provider-fixtures")]

use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use twilight_plugins::runtime::host_api::async_trait_shim::BoxFuture;
use twilight_plugins::{
    HostServices, NcmGatewayConfig, PluginIsolationMode, PluginManager, PluginManagerConfig,
    PluginStatePersistence, ProxyAwareHttpClient, PureRustNcmGateway, QQMUSIC_PLUGIN_ID,
    TwilightPluginStatus, inspect_manifest_compatibility, mv_media::RecordingSource,
    runtime::official_bili_fixture::qq_test_device,
};

const BILI: &str = "com.twilightecho.provider.bilibili";

struct OfflineLogin;
impl HostServices for OfflineLogin {
    fn official_qqmusic_login_available(&self) -> bool {
        true
    }

    fn official_qqmusic_login(
        &self,
        _: tokio::sync::oneshot::Receiver<()>,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async { Ok(json!({"musicid":"41029", "musickey":"offline-qq-completed"})) })
    }
}

fn isolated_manager(root: &Path) -> PluginManager {
    let http = ProxyAwareHttpClient::new(Default::default())
        .unwrap()
        .with_offline_bili();
    PluginManager::new(
        PluginManagerConfig {
            plugins_dir: root.join("plugins"),
            bundled_plugins_dir: None,
            data_root: root.join("data"),
            state_file: root.join("states.json"),
            host_version: "2.0.3".into(),
            allow_loopback_http: false,
            idle_hibernate_ms: 300_000,
            official_ncm_login_available: false,
        },
        http.clone(),
        PureRustNcmGateway::new(http, NcmGatewayConfig::default()),
        Some(Arc::new(OfflineLogin)),
    )
    .with_isolation_mode(PluginIsolationMode::StrictWorker)
}

#[tokio::test]
async fn market_packages_activate_and_stream_in_isolated_workers() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let manager = isolated_manager(root);
    let index: Value =
        serde_json::from_str(include_str!("../../../resources/plugin-index/plugins.json")).unwrap();
    for (id, provider, package) in [
        (BILI, "bili", "bilibili"),
        (QQMUSIC_PLUGIN_ID, "qq", "qqmusic"),
    ] {
        let item = index["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap();
        let version = item["version"].as_str().unwrap();
        let archive = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/{package}-{version}/provider.tep"));
        assert!(
            archive.is_file(),
            "review and pin the new market package: {package} {version}"
        );
        let preview = manager.preview_tep_install(&archive).await.unwrap();
        assert_eq!(preview.plugin_id, id);
        assert_eq!(preview.version, version);
        assert_eq!(preview.sha256.as_deref(), item["checksumSha256"].as_str());
        assert!(
            preview
                .compatibility_note
                .as_deref()
                .unwrap()
                .starts_with("原生流媒体")
        );
        let mut manifest = manager.install_previewed_tep(&preview, true).await.unwrap();
        let installed = manager
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == id)
            .unwrap();
        assert_eq!(
            installed.status,
            TwilightPluginStatus::Enabled,
            "{id}: {:?}",
            installed.error
        );
        let diagnostics = manager.worker_diagnostics(Some(id)).await;
        assert_eq!(diagnostics[0].isolation_mode, "subprocess");
        assert!(diagnostics[0].alive && diagnostics[0].pid.is_some());
        assert_eq!(
            inspect_manifest_compatibility(&installed.manifest)
                .unwrap()
                .0,
            "原生流媒体"
        );
        manifest.version = "99.0.0".into();
        assert_eq!(
            inspect_manifest_compatibility(&manifest).unwrap().0,
            "版本未适配"
        );
        assert!(
            manager
                .list_registered_providers()
                .await
                .iter()
                .any(|p| p.plugin_id == id && p.id == provider)
        );

        let settings = manager.settings_repository();
        if id == BILI {
            let auth = json!({
                "cookie": "fixture=offline; buvid3=offline",
                "profile": {"userId": 7, "nickname": "离线听众"}
            });
            settings.set(id, "auth", auth, false).unwrap();
        } else {
            settings
                .set(
                    id,
                    "disclaimer",
                    json!({"disclaimerVersion":"qqmusic-v1"}),
                    false,
                )
                .unwrap();
            settings
                .set(id, "native-device", qq_test_device(), false)
                .unwrap();
            settings
                .set(
                    id,
                    "auth",
                    json!({"credential":{"musicid":"90000001","musickey":"offline-only"}}),
                    false,
                )
                .unwrap();
        }
        let page = manager
            .invoke_provider(
                id,
                provider,
                "searchSongs",
                &[json!("月光"), json!(20), json!(0)],
                None,
            )
            .await
            .unwrap();
        assert_eq!(page["total"], 1);
        let source = manager
            .resolve_recording(id, provider, &page["items"][0], "auto", false)
            .await
            .unwrap();
        let RecordingSource::Remote { media, .. } = source else {
            panic!("missing native audio grant: {id}")
        };
        let mut header = [0; 12];
        let reader = media.open().await.unwrap();
        assert_eq!(reader.read_at(0, &mut header).await.unwrap(), header.len());
        assert_eq!(&header[8..], b"WAVE");
        if id == QQMUSIC_PLUGIN_ID {
            // The fixture rejects the Hi-Res probe, then serves FLAC.
            assert_eq!(
                manager
                    .fixture_qq_calls()
                    .iter()
                    .filter(|s| s.ends_with(" UrlGetVkey"))
                    .count(),
                2
            );
            let login = manager
                .invoke_provider(id, provider, "openOfficialLogin", &[], None)
                .await
                .unwrap();
            assert_eq!(login["profile"]["userId"], "41029");
            assert_eq!(login["profile"]["nickname"], "海风收藏家");
        }
    }
    manager.shutdown_all().await;

    // A user upgrading with both switches still on should not have to reinstall.
    let store = PluginStatePersistence::new(root.join("states.json"));
    let mut states = store.load().unwrap();
    for (id, name) in [(BILI, "http"), (QQMUSIC_PLUGIN_ID, "node:http")] {
        let state = states.get_mut(id).unwrap();
        assert!(state.enabled);
        state.last_error = Some(format!(
            "module `{name}` is blocked by plugin sandbox policy"
        ));
    }
    store.save(&states).unwrap();
    let manager = isolated_manager(root);
    let plan = manager.discover_plugins().await.unwrap();
    assert_eq!(plan.ordered_ids.len(), 2);
    for id in plan.ordered_ids {
        manager.ensure_plugin_active(&id).await.unwrap();
        assert!(store.load().unwrap()[&id].last_error.is_none());
        assert!(
            manager
                .settings_repository()
                .get(&id, "auth")
                .unwrap()
                .is_some()
        );
    }
    manager.shutdown_all().await;
}
