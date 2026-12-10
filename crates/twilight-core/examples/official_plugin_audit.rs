//! Exercise only the pinned archives prepared for this run, with fresh storage and no outbound proxy.
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Duration};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    twilight_plugins::proxy::{ProxyConfig, ProxyMode},
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected prepared audit directory")?,
    )
    .canonicalize()?;
    let profile = tempfile::tempdir()?;
    let mut cfg = TwilightRuntimeConfig::isolated(profile.path(), None);
    cfg.plugins_dir = Some(root.join("installed"));
    cfg.proxy = Some(ProxyConfig {
        mode: ProxyMode::Custom,
        custom_url: Some("http://127.0.0.1:1".into()),
        auto_probe_local_ports: false,
        ..Default::default()
    });
    let rt = TwilightRuntime::new(cfg)?;
    rt.plugin_manager().discover_plugins().await?;
    let mut records = Vec::new();
    for p in rt.list_plugins().await {
        let id = p.manifest.id;
        let mut row = json!({"id":id,"version":p.manifest.version,"builtIn":p.built_in});
        if p.manifest.main.is_some() {
            let activated = tokio::time::timeout(Duration::from_secs(12), async {
                if !p.enabled {
                    rt.set_plugin_enabled(&id, true).await?;
                }
                rt.plugin_manager()
                    .ensure_plugin_active(&id)
                    .await
                    .map_err(twilight_core::error::CoreError::from)
            })
            .await;
            row["activation"] = match activated {
                Ok(Ok(())) => json!("ready"),
                Ok(Err(e)) => json!(e.to_string()),
                Err(_) => json!("timeout"),
            };
        } else {
            row["activation"] = json!("no-script");
        }
        let contributions = rt
            .plugin_manager()
            .list_ui_contributions()
            .await
            .into_iter()
            .filter(|x| x.plugin_id == id)
            .collect::<Vec<_>>();
        row["userEntrypoints"] = serde_json::to_value(&contributions)?;
        row["providers"] = serde_json::to_value(
            rt.list_providers()
                .await
                .into_iter()
                .filter(|x| x.plugin_id == id)
                .collect::<Vec<_>>(),
        )?;
        if id == "com.twilightecho.experience.rhine-lab" {
            row["nativeRoute"] = json!(rt.open_plugin_experience(&id).await?);
        }
        if let Some(provider) = row["providers"]
            .get(0)
            .and_then(|p| p["id"].as_str())
            .map(str::to_owned)
        {
            // Only query the account state of a fresh test profile. No server address or real credentials are provided.
            let login = rt
                .plugin_manager()
                .invoke_provider(&id, &provider, "checkLogin", &[], None)
                .await;
            row["emptyAccountState"] = login.map_or_else(|e| json!({"error":e.to_string()}), |v| v);
        }
        if id == "com.bad0rang3.dynamic-island" && row["activation"] == "ready" {
            let mut steps = Vec::new();
            for cmd in [
                "dynamic-island.toggle",
                "dynamic-island.toggle",
                "dynamic-island.settings.open",
            ] {
                let r = rt.invoke_plugin_command(&id, cmd, &[]).await;
                steps.push(json!({"command":cmd,"result":r.map_or_else(|e|Value::String(e.to_string()),|v|v),"overlay":rt.experience_host().overlay_state()}));
            }
            row["actionResults"] = json!(steps);
        }
        records.push(row);
        fs::write(
            root.join("activation.json"),
            serde_json::to_vec_pretty(&records)?,
        )?;
    }
    rt.shutdown_async().await?;
    Ok(())
}
