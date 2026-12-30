#![cfg(feature = "provider-fixtures")]

use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use twilight_plugins::runtime::host_api::async_trait_shim::BoxFuture;
use twilight_plugins::{
    HostServices, NcmGatewayConfig, PluginIsolationMode, PluginManager, PluginManagerConfig,
    PluginStatePersistence, ProxyAwareHttpClient, PureRustNcmGateway, QQMUSIC_PLUGIN_ID,
    TwilightPluginStatus, inspect_manifest_compatibility, is_adapted_plugin_version, mv_media::RecordingSource,
    runtime::official_bili_fixture::qq_test_device,
};

const BILI: &str = "com.twilightecho.provider.bilibili";
const KUGOU: &str = "com.twilightecho.provider.kugou";
const YTM: &str = "com.twilightecho.provider.ytmusic";
/// Reviewed and pinned, but not in the bundled index until it is published.
const NEXT_QQ: &str = "0.4.11";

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
    for (id, provider, package, unpublished) in [
        (BILI, "bili", "bilibili", None),
        (KUGOU, "kugou", "kugou", None),
        (YTM, "ytm", "ytmusic", None),
        (QQMUSIC_PLUGIN_ID, "qq", "qqmusic", None),
        (KUGOU, "kugou", "kugou", Some("0.4.3")),
        (YTM, "ytm", "ytmusic", Some("1.1.2")),
        (QQMUSIC_PLUGIN_ID, "qq", "qqmusic", Some("0.4.8")),
        (QQMUSIC_PLUGIN_ID, "qq", "qqmusic", Some(NEXT_QQ)),
    ] {
        let item = index["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap();
        let market_version = item["version"].as_str().unwrap();
        let version = unpublished.unwrap_or(market_version);
        let archive = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/{package}-{version}/provider.tep"));
        assert!(
            archive.is_file(),
            "review and pin the new market package: {package} {version}"
        );
        let preview = manager.preview_tep_install(&archive).await.unwrap();
        assert_eq!(preview.plugin_id, id);
        assert_eq!(preview.version, version);
        if version == market_version {
            assert_eq!(preview.sha256.as_deref(), item["checksumSha256"].as_str());
        }
        assert!(
            preview
                .compatibility_note
                .as_deref()
                .unwrap()
                .starts_with("原生")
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
        assert!(
            inspect_manifest_compatibility(&installed.manifest)
                .unwrap()
                .0
                .starts_with("原生")
        );
        assert!(is_adapted_plugin_version(id, version));
        assert!(!is_adapted_plugin_version(id, "99.0.0"));
        manifest.version = "99.0.0".into();
        assert_eq!(
            inspect_manifest_compatibility(&manifest).unwrap().0,
            "版本未适配"
        );
        let registered = manager
            .list_registered_providers()
            .await
            .into_iter()
            .find(|p| p.plugin_id == id && p.id == provider)
            .unwrap_or_else(|| panic!("missing provider {id} {version}"));
        if matches!(
            (id, version),
            (KUGOU, "0.4.3") | (YTM, "1.1.2") | (QQMUSIC_PLUGIN_ID, "0.4.8")
        ) {
            let supports = |method| registered.supported_methods.iter().any(|m| m == method);
            assert!(
                supports("fetchPlaylistTracksPage"),
                "{id} {version} did not register playlist pagination"
            );
            if id == QQMUSIC_PLUGIN_ID {
                assert!(supports("readPlaylistImportPage"));
            }
        }
        if id == KUGOU || id == YTM {
            // Search, playback and account flows for every pin are covered by the crate tests.
            continue;
        }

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
        let calls_before = manager.fixture_qq_calls().len();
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
                    .skip(calls_before)
                    .filter(|s| s.ends_with(" UrlGetVkey"))
                    .count(),
                2,
                "QQ Music {version}"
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
    assert_eq!(plan.ordered_ids.len(), 4);
    for id in plan.ordered_ids {
        manager.ensure_plugin_active(&id).await.unwrap();
        assert!(store.load().unwrap()[&id].last_error.is_none());
        if id == KUGOU || id == YTM {
            continue;
        }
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
