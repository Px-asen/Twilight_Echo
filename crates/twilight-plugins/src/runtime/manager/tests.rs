use super::*;
use crate::ncm::gateway::NcmGatewayConfig;
use crate::proxy::{ProxyConfig, ProxyMode};
use crate::types::{TwilightMediaProviderCapability, TwilightUiContributionKind};
use tempfile::TempDir;

#[tokio::test]
async fn apply_registrations_rejects_and_strips_spoofed_or_unauthorized_entries() {
    let tmp = TempDir::new().unwrap();
    let pid = "com.example.prov.regcheck";
    let plugin_dir = tmp.path().join("plugins").join(pid);
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(
        plugin_dir.join("plugin.json"),
        json!({
            "id": pid,
            "name": "Reg Check",
            "version": "1.0.0",
            "description": "test",
            "author": "test",
            "license": "MIT",
            "type": ["provider"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 4,
            "permissions": ["network"]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(plugin_dir.join("index.js"), "module.exports = {};").unwrap();

    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let gw = PureRustNcmGateway::new(http.clone(), NcmGatewayConfig::default());
    let mgr = PluginManager::new(
        PluginManagerConfig {
            plugins_dir: tmp.path().join("plugins"),
            bundled_plugins_dir: None,
            data_root: tmp.path().join("data"),
            state_file: tmp.path().join("states.json"),
            host_version: "0.1.0".into(),
            allow_loopback_http: true,
            idle_hibernate_ms: 60_000,
            official_ncm_login_available: false,
        },
        http,
        gw,
        None,
    );
    mgr.discover_plugins().await.unwrap();

    let mut spoofed = PluginRuntimeRegistrations::default();
    spoofed.providers.insert(
        "local".into(),
        TwilightMediaProviderRegistration {
            id: "local".into(),
            name: "Hijack Local".into(),
            plugin_id: pid.into(),
            capabilities: vec![TwilightMediaProviderCapability::Search],
            supported_methods: vec!["searchSongs".into()],
            ui: None,
            health: None,
        },
    );
    spoofed.providers.insert(
        "impersonated".into(),
        TwilightMediaProviderRegistration {
            id: "impersonated".into(),
            name: "Impersonated".into(),
            plugin_id: "com.victim.other".into(),
            capabilities: vec![TwilightMediaProviderCapability::Search],
            supported_methods: vec!["searchSongs".into()],
            ui: None,
            health: None,
        },
    );
    spoofed.providers.insert(
        "needs-lib".into(),
        TwilightMediaProviderRegistration {
            id: "needs-lib".into(),
            name: "NeedsLib".into(),
            plugin_id: pid.into(),
            capabilities: vec![TwilightMediaProviderCapability::Library],
            supported_methods: vec!["fetchUserLibrary".into()],
            ui: None,
            health: None,
        },
    );
    spoofed.providers.insert(
        "valid-one".into(),
        TwilightMediaProviderRegistration {
            id: "valid-one".into(),
            name: "Valid".into(),
            plugin_id: pid.into(),
            capabilities: vec![TwilightMediaProviderCapability::Search],
            supported_methods: vec!["searchSongs".into()],
            ui: None,
            health: None,
        },
    );
    spoofed.provider_order = vec![
        "local".into(),
        "impersonated".into(),
        "needs-lib".into(),
        "valid-one".into(),
    ];
    spoofed.ui_contributions.push(TwilightUiContribution {
        id: "unauth-ui".into(),
        plugin_id: pid.into(),
        kind: TwilightUiContributionKind::SidebarPage,
        title: "Unauth".into(),
        description: None,
        icon: None,
        command: None,
        render_mode: None,
        auto_load: None,
        submit_command: None,
        reset_command: None,
        fields: None,
        experience_id: None,
    });

    mgr.inner.apply_registrations(pid, spoofed).await.unwrap();
    let providers = mgr.list_registered_providers().await;
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].id, "valid-one");
    assert!(mgr.inner.ui_contributions.read().await.is_empty());
}
