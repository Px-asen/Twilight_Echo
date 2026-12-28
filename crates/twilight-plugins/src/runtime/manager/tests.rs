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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_plugin_start_does_not_hold_back_other_providers() {
    let tmp = TempDir::new().unwrap();
    // Discovery order is by id, so the slow plugin comes first.
    for (id, provider, wait) in [("com.example.a-slow", "slow", 1500), ("com.example.b-fast", "fast", 0)] {
        let dir = tmp.path().join("plugins").join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("plugin.json"),
            json!({
                "id": id, "name": id, "version": "1.0.0", "description": "test", "author": "test",
                "license": "MIT", "type": ["provider"], "main": "index.js",
                "engines": { "twilightEcho": ">=0.1.0" }, "apiVersion": 4, "permissions": ["network"]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("index.js"),
            format!(
                "module.exports={{async activate(ctx){{await new Promise(r=>setTimeout(r,{wait}));\
                 await ctx.twilight.mediaProviders.register({{id:'{provider}',name:'{provider}',capabilities:['search'],async searchSongs(){{return []}}}})}}}}"
            ),
        )
        .unwrap();
    }
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let mgr = Arc::new(
        PluginManager::new(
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
            http.clone(),
            PureRustNcmGateway::new(http, NcmGatewayConfig::default()),
            None,
        )
        .with_isolation_mode(PluginIsolationMode::InProcess),
    );
    mgr.discover_plugins().await.unwrap();
    for id in ["com.example.a-slow", "com.example.b-fast"] {
        mgr.inner.installed.write().await.get_mut(id).unwrap().state.enabled = true;
    }
    mgr.inner.startup_order.write().await.clone_from(&vec![
        "com.example.a-slow".to_string(),
        "com.example.b-fast".to_string(),
    ]);

    let slow = tokio::spawn({
        let mgr = mgr.clone();
        async move { mgr.ensure_plugin_active("com.example.a-slow").await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    mgr.invoke_provider("com.example.b-fast", "fast", "searchSongs", &[json!("q")], None)
        .await
        .unwrap();
    // The idle sweep must not wait for it either.
    mgr.hibernate_idle_plugins(0).await;
    assert!(!slow.is_finished(), "the other provider waited for the slow start");

    slow.await.unwrap().unwrap();
    let order = |list: Vec<TwilightMediaProviderRegistration>| {
        list.into_iter().map(|p| p.id).collect::<Vec<_>>()
    };
    assert_eq!(
        order(mgr.list_providers_in_registration_order().await),
        ["slow", "fast"],
        "listings follow the startup plan, not who finished first"
    );
    mgr.deactivate_plugin("com.example.a-slow").await;
    mgr.ensure_plugin_active("com.example.a-slow").await.unwrap();
    assert_eq!(order(mgr.list_providers_in_registration_order().await), ["fast", "slow"]);
    mgr.shutdown_all().await;
}
