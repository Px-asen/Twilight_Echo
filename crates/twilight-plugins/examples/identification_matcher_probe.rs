//! Run the prepared matcher comparison without granting the fixture network or storage access.
use serde_json::Value;
use std::{fs, path::PathBuf, sync::Arc, time::Duration};
use twilight_plugins::{
    manifest::validate_plugin_manifest,
    package::PluginSettingsRepository,
    proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode},
    runtime::{
        host_api::async_trait_shim::NoopHostServices,
        manager::{SandboxLaunchConfig, SandboxedPluginInstance},
        qishui::QishuiAuthBridge,
    },
};
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: identification_matcher_probe <prepared fixture>")?,
    )
    .canonicalize()?;
    let file = root.join("quickjs-results.json");
    if file.exists() {
        return Err("probe results already exist".into());
    }
    let plugin = root.join("fixture");
    let raw: Value = serde_json::from_slice(&fs::read(plugin.join("plugin.json"))?)?;
    if raw["id"] != "com.example.matcherprobe" || raw["permissions"] != serde_json::json!([]) {
        return Err("expected the unprivileged matcher fixture".into());
    }
    let inst = SandboxedPluginInstance::start_and_activate(SandboxLaunchConfig {
        manifest: validate_plugin_manifest(&raw)?,
        plugin_root: plugin,
        data_dir: root.join("data"),
        settings_repo: PluginSettingsRepository::new(root.join("settings")),
        http: ProxyAwareHttpClient::new(ProxyConfig {
            mode: ProxyMode::Off,
            ..Default::default()
        })?,
        ncm_gateway: None,
        official_ncm_login_available: false,
        qishui_auth: QishuiAuthBridge::new(),
        host_services: Arc::new(NoopHostServices),
        allow_loopback_http: false,
        memory_limit_bytes: 64 * 1024 * 1024,
        max_stack_size_bytes: 1024 * 1024,
        activation_timeout: Duration::from_secs(5),
        rpc_timeout: Duration::from_secs(5),
    })
    .await?;
    let cases: Vec<Value> = serde_json::from_slice(&fs::read(root.join("cases.json"))?)?;
    let mut actual = Vec::new();
    for case in cases {
        actual.push(
            inst.invoke_provider_method("probe", "searchSongs", &[case], None)
                .await?,
        );
    }
    inst.shutdown().await;
    fs::write(file, serde_json::to_vec_pretty(&actual)?)?;
    let expected: Vec<Value> =
        serde_json::from_slice(&fs::read(root.join("original-results.json"))?)?;
    if actual != expected {
        return Err(
            "native matcher differs from original-results.json; compare with quickjs-results.json"
                .into(),
        );
    }
    Ok(())
}
