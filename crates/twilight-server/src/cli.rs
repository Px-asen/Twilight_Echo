//! Full headless Server CLI (`clap`) covering profile init, daemon, SCM service,
//! `service-plan`/`service-manage`, Named-Pipe admin (`status`/`health`/`stop`/`unlock`/`rpc`),
//! backup/restore, migration/export (`--options`, `--settings`, `--dsp`, `--impulse`, `--asset-root`),
//! transactional upgrade/rollback, remote control/pairing, DSP library, and plugin management.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::admin::{AdminRequest, request_server_admin};
use crate::dsp::infer_dsp_upload_kind;
use crate::error::{ServerError, ServerResult};
use crate::maintenance::{backup_server_profile, restore_server_profile};
use crate::migration::{
    MigrateOptions, MigrateRestoreOptions, export_desktop_migration, run_migrate,
};
use crate::profile::{
    initialize_server_profile, require_absolute_path, unlock_stopped_server_profile,
};
use crate::runtime::{CoreRequestEnvelope, ServerRuntimeOptions};
use crate::service::{
    DEFAULT_SERVICE_NAME, DEFAULT_START_TIMEOUT_MS, DEFAULT_STOP_TIMEOUT_MS, ServiceManageAction,
    ServiceTimeouts, run_console_host, run_service_manage, run_windows_scm_service,
};
use crate::upgrade::{
    UpgradeOptions, read_upgrade_receipt, recover_upgrade, rollback_server, unlock_upgrade,
    upgrade_server,
};

/// Top-level CLI entrypoint supporting all Twilight Echo Server management subcommands
/// plus M0 `--bind` compatibility.
#[derive(Debug, Parser)]
#[command(
    name = "twilight-server",
    version,
    about = "Twilight Echo Headless Media, Bridge, Remote & Windows SCM Server"
)]
pub struct ServerCli {
    /// Global M0 compatibility bind flag (when invoked without a subcommand).
    #[arg(long, default_value = "127.0.0.1:4533")]
    pub bind: String,

    #[command(flatten)]
    pub common: CommonArgs,

    #[command(subcommand)]
    pub command: Option<ServerCommand>,
}

/// Global flags accepted across Server subcommands (`entry.ts:27-49` & `service_host.cpp:270-291` parity).
#[derive(Debug, Clone, Args, Default)]
pub struct CommonArgs {
    #[arg(long, global = true)]
    pub data: Option<PathBuf>,
    #[arg(long = "library", global = true)]
    pub library: Vec<PathBuf>,
    #[arg(long, global = true)]
    pub request: Option<PathBuf>,
    #[arg(long, global = true)]
    pub id: Option<String>,
    #[arg(long, global = true)]
    pub code: Option<String>,
    #[arg(long, global = true)]
    pub force: bool,
    #[arg(long, global = true)]
    pub to: Option<PathBuf>,
    #[arg(long, global = true)]
    pub from: Option<PathBuf>,
    /// Inline JSON string or JSON file path containing `migrate` restore options (`entry.ts:37`).
    #[arg(long, global = true)]
    pub options: Option<String>,
    #[arg(long, global = true)]
    pub apply: bool,
    #[arg(long = "remove-data", global = true)]
    pub remove_data: bool,
    #[arg(long, global = true)]
    pub settings: Option<PathBuf>,
    #[arg(long, global = true)]
    pub dsp: Option<PathBuf>,
    #[arg(long, global = true)]
    pub impulse: Option<PathBuf>,
    #[arg(long, global = true)]
    pub stopped: bool,
    #[arg(long = "bridge-only", global = true)]
    pub bridge_only: bool,
    #[arg(long = "asset-root", global = true)]
    pub asset_root: Vec<PathBuf>,
    #[arg(long, global = true)]
    pub work: Option<PathBuf>,
    #[arg(long, global = true)]
    pub service: Option<String>,
    #[arg(long, global = true)]
    pub zone: Option<String>,
    #[arg(long, global = true)]
    pub kind: Option<String>,
    #[arg(long = "asset-offset", global = true)]
    pub asset_offset: Option<u64>,
    #[arg(long = "plugin-offset", global = true)]
    pub plugin_offset: Option<u64>,
    #[arg(long, global = true)]
    pub scene: Option<String>,
    #[arg(long, global = true)]
    pub node: Option<String>,
    #[arg(long, global = true)]
    pub offset: Option<u64>,
    #[arg(long, global = true)]
    pub name: Option<String>,
    #[arg(long, global = true)]
    pub console: bool,
    /// Service startup readiness deadline in milliseconds (`service_host.cpp:281`).
    #[arg(long = "start-timeout-ms", global = true)]
    pub start_timeout_ms: Option<u64>,
    /// Service graceful shutdown deadline in milliseconds (`service_host.cpp:282`).
    #[arg(long = "stop-timeout-ms", global = true)]
    pub stop_timeout_ms: Option<u64>,
    /// Action for `service-plan` / `service-manage` (`plan|status|install|start|stop|remove`).
    #[arg(long, global = true)]
    pub action: Option<String>,
    /// Include `NT AUTHORITY\LocalService` profile ACL grant step in `service-plan` / `service-manage`.
    #[arg(long = "grant-profile-access", global = true)]
    pub grant_profile_access: bool,
    /// Optional explicit LAN Remote listen port (0 = ephemeral).
    #[arg(long = "remote-port", global = true)]
    pub remote_port: Option<u16>,
    /// Optional deterministic 6-digit PIN override (primarily for automated verification).
    #[arg(long = "remote-pin", global = true)]
    pub remote_pin: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum ServerCommand {
    /// Initialize a fresh empty `--data` server profile (`server.json`).
    Init,
    /// Start headless daemon hosting admin pipe + remote/bridge services.
    Start,
    /// Run as embedded Windows SCM Service (`TwilightEchoServer`) or `--console`.
    Service,
    /// Generate Windows SCM + `LocalService` ACL plan or query/manage service (`--action plan|status|install|start|stop|remove`).
    #[command(name = "service-plan", alias = "service-manage")]
    ServicePlan,
    /// Query status from the running daemon via NDJSON Named Pipe IPC.
    Status,
    /// Query health and exit non-zero unless phase is `ready`.
    Health,
    /// Gracefully (or `--force`) stop the running daemon.
    Stop,
    /// Remove a stale `server.lock` after verifying owner PID has exited.
    Unlock,
    /// Create a verified snapshot backup of a stopped profile (`--to`).
    Backup,
    /// Verify and restore a snapshot (`--from`) into a new directory (`--to` / `--data`).
    Restore,
    /// Preview or `--apply` migration from personal backup JSON or bundle into new `--data`.
    Migrate,
    /// Export an offline desktop directory (`--from --stopped`) into a migration bundle (`--to`).
    #[command(name = "export-migration")]
    ExportMigration,
    /// Preview or `--apply` transactional Server upgrade across `--work`.
    Upgrade,
    /// Roll back an active or failed upgrade (`--work [--apply]`).
    Rollback,
    /// Read current upgrade receipt (`--work`).
    #[command(name = "upgrade-status")]
    UpgradeStatus,
    /// Recover an interrupted upgrade (`--work [--apply]`).
    #[command(name = "upgrade-recover")]
    UpgradeRecover,
    /// Unlock stale `upgrade.lock` and stale profile `server.lock` files (`--work`).
    #[command(name = "upgrade-unlock")]
    UpgradeUnlock,
    /// Enable full LAN Remote Control surface.
    #[command(name = "remote-on", alias = "remote-enable")]
    RemoteOn,
    /// Demote LAN Remote Control to `mediaOnly`.
    #[command(name = "remote-off", alias = "remote-disable")]
    RemoteOff,
    /// Query LAN Remote Control status and pending pairing tickets.
    #[command(name = "remote-status")]
    RemoteStatus,
    /// Approve a TLS `approval-v2` mobile pairing request (`--id --code`).
    #[command(name = "allow-pairing")]
    AllowPairing,
    /// List DSP assets, scenes, and VST3 catalog (`dsp-library`).
    #[command(name = "dsp-library")]
    DspLibrary,
    /// Chunk-upload a DSP impulse/EQ/preset asset (`--from`).
    #[command(name = "dsp-import")]
    DspImport,
    /// Remove a DSP asset by `--id`.
    #[command(name = "dsp-remove")]
    DspRemove,
    /// Edit DSP library via `--request` JSON.
    #[command(name = "dsp-edit")]
    DspEdit,
    /// Trigger native VST3 catalog scan.
    #[command(name = "vst3-scan")]
    Vst3Scan,
    /// Preview or `--apply` importing a `.tedsp` DSP profile (`--from`).
    #[command(name = "dsp-profile-import")]
    DspProfileImport,
    /// Export DSP profile `.tedsp` (`--to`).
    #[command(name = "dsp-profile-export")]
    DspProfileExport,
    /// List DSP node parameters (`--scene --node`).
    #[command(name = "dsp-parameters")]
    DspParameters,
    /// List installed plugins (`--offset`).
    Plugins,
    /// Preview or `--apply` installing a `.tep` plugin package (`--from`).
    #[command(name = "plugin-install")]
    PluginInstall,
    /// Enable installed plugin (`--id`).
    #[command(name = "plugin-enable")]
    PluginEnable,
    /// Disable installed plugin (`--id`).
    #[command(name = "plugin-disable")]
    PluginDisable,
    /// Preview or `--apply` uninstalling plugin (`--id [--remove-data]`).
    #[command(name = "plugin-uninstall")]
    PluginUninstall,
    /// Execute a raw Core JSON-RPC envelope from `--request`.
    Rpc,
}

/// Runs the CLI command cleanly, printing structured JSON outputs and returning non-zero on error.
pub async fn run_cli(cli: ServerCli) -> ServerResult<()> {
    let Some(cmd) = cli.command else {
        let runtime = twilight_core::CoreRuntimeInfo::default();
        tracing::info!(
            bind = %cli.bind,
            app_version = runtime.app_version,
            tae_version = runtime.audio_engine_version,
            "Twilight Server initialized"
        );
        return Ok(());
    };

    let c = cli.common;
    let app_ver = env!("CARGO_PKG_VERSION");

    match cmd {
        ServerCommand::Upgrade => {
            let receipt = upgrade_server(&UpgradeOptions {
                source_application: require_path(c.from, "--from")?,
                target_application: require_path(c.to, "--to")?,
                data: require_path(c.data, "--data")?,
                work: require_path(c.work, "--work")?,
                service_name: c.service,
                apply: c.apply,
            })?;
            println!("{}", serde_json::to_string_pretty(&receipt)?);
            Ok(())
        }
        ServerCommand::Rollback => {
            let work = require_path(c.work, "--work")?;
            println!(
                "{}",
                serde_json::to_string_pretty(&rollback_server(&work, c.apply)?)?
            );
            Ok(())
        }
        ServerCommand::UpgradeStatus => {
            let work = require_path(c.work, "--work")?;
            println!(
                "{}",
                serde_json::to_string_pretty(&read_upgrade_receipt(&work)?)?
            );
            Ok(())
        }
        ServerCommand::UpgradeRecover => {
            let work = require_path(c.work, "--work")?;
            println!(
                "{}",
                serde_json::to_string_pretty(&recover_upgrade(&work, c.apply)?)?
            );
            Ok(())
        }
        ServerCommand::UpgradeUnlock => {
            let work = require_path(c.work, "--work")?;
            unlock_upgrade(&work)?;
            println!("{}", serde_json::to_string(&json!({ "unlocked": true }))?);
            Ok(())
        }
        ServerCommand::ExportMigration => {
            let bundle = export_desktop_migration(
                &require_path(c.from, "--from")?,
                &require_path(c.to, "--to")?,
                c.stopped,
                &c.asset_root,
            )?;
            println!("{}", serde_json::to_string_pretty(&bundle)?);
            Ok(())
        }
        ServerCommand::Init => {
            let data = require_path(c.data, "--data")?;
            let profile = initialize_server_profile(&data, &c.library)?;
            println!("{}", serde_json::to_string_pretty(&profile)?);
            Ok(())
        }
        ServerCommand::Migrate => {
            let restore_options = match c.options.as_deref() {
                Some(raw) => Some(MigrateRestoreOptions::parse_json_or_file(raw)?),
                None => None,
            };
            let report = run_migrate(&MigrateOptions {
                from: require_path(c.from, "--from")?,
                destination: require_path(c.data, "--data")?,
                library_roots: c.library,
                settings_file: c.settings,
                dsp_profile: c.dsp,
                impulse_file: c.impulse,
                restore_options,
                asset_roots: c.asset_root,
                apply: c.apply,
            })?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        ServerCommand::Backup => {
            let data = require_path(c.data, "--data")?;
            let to = require_path(c.to, "--to")?;
            println!(
                "{}",
                serde_json::to_string_pretty(&backup_server_profile(&data, &to, app_ver)?)?
            );
            Ok(())
        }
        ServerCommand::Restore => {
            let from = require_path(c.from, "--from")?;
            let dest = c.to.or(c.data).ok_or_else(|| {
                ServerError::InvalidArgument("restore requires --data or --to destination".into())
            })?;
            require_absolute_path(&dest, "--data")?;
            println!(
                "{}",
                serde_json::to_string_pretty(&restore_server_profile(&from, &dest, app_ver)?)?
            );
            Ok(())
        }
        ServerCommand::Unlock => {
            let data = require_path(c.data, "--data")?;
            let pid = unlock_stopped_server_profile(&data)?;
            println!(
                "{}",
                serde_json::to_string(&json!({ "unlocked": true, "stalePid": pid }))?
            );
            Ok(())
        }
        ServerCommand::Start => {
            let data = require_path(c.data, "--data")?;
            let mut opts = ServerRuntimeOptions::for_profile(data, c.bridge_only);
            if let Some(p) = c.remote_port {
                opts.remote_port = p;
            }
            if let Some(pin) = c.remote_pin {
                opts.initial_pin = Some(pin);
            }
            let timeouts = ServiceTimeouts {
                start_timeout_ms: c.start_timeout_ms.unwrap_or(DEFAULT_START_TIMEOUT_MS),
                stop_timeout_ms: c.stop_timeout_ms.unwrap_or(DEFAULT_STOP_TIMEOUT_MS),
            };
            run_console_host(opts, false, timeouts).await
        }
        ServerCommand::Service => {
            let data = require_path(c.data, "--data")?;
            let mut opts = ServerRuntimeOptions::for_profile(data, c.bridge_only);
            if let Some(p) = c.remote_port {
                opts.remote_port = p;
            }
            if let Some(pin) = c.remote_pin {
                opts.initial_pin = Some(pin);
            }
            let timeouts = ServiceTimeouts {
                start_timeout_ms: c.start_timeout_ms.unwrap_or(DEFAULT_START_TIMEOUT_MS),
                stop_timeout_ms: c.stop_timeout_ms.unwrap_or(DEFAULT_STOP_TIMEOUT_MS),
            };
            if c.console {
                run_console_host(opts, true, timeouts).await
            } else {
                let svc_name = c
                    .service
                    .unwrap_or_else(|| DEFAULT_SERVICE_NAME.to_string());
                run_windows_scm_service(&svc_name, opts, timeouts)
            }
        }
        ServerCommand::ServicePlan => {
            let data = require_path(c.data, "--data")?;
            let svc_name = c
                .service
                .unwrap_or_else(|| DEFAULT_SERVICE_NAME.to_string());
            let action = ServiceManageAction::parse(c.action.as_deref().unwrap_or("plan"))?;
            let out = run_service_manage(
                action,
                &data,
                &svc_name,
                c.apply,
                c.grant_profile_access,
            )?;
            println!("{}", serde_json::to_string_pretty(&out)?);
            Ok(())
        }
        ServerCommand::Status => {
            let data = require_path(c.data, "--data")?;
            let status = request_server_admin(&data, AdminRequest::Status).await?;
            println!("{}", serde_json::to_string_pretty(&status)?);
            Ok(())
        }
        ServerCommand::Health => {
            let data = require_path(c.data, "--data")?;
            let status = request_server_admin(&data, AdminRequest::Status).await?;
            println!("{}", serde_json::to_string_pretty(&status)?);
            if status.get("phase").and_then(Value::as_str) != Some("ready") {
                return Err(ServerError::Runtime("server is not ready".into()));
            }
            Ok(())
        }
        ServerCommand::Stop => {
            let data = require_path(c.data, "--data")?;
            let res = request_server_admin(&data, AdminRequest::Stop { force: c.force }).await?;
            println!("{}", serde_json::to_string_pretty(&res)?);
            Ok(())
        }
        ServerCommand::Rpc => {
            let data = require_path(c.data, "--data")?;
            let req_path = require_path(c.request, "--request")?;
            let req: CoreRequestEnvelope = serde_json::from_str(&fs::read_to_string(req_path)?)?;
            let res = request_server_admin(&data, AdminRequest::Rpc { request: req }).await?;
            println!("{}", serde_json::to_string_pretty(&res)?);
            Ok(())
        }
        other => run_admin_rpc_command(other, c).await,
    }
}

async fn run_admin_rpc_command(cmd: ServerCommand, c: CommonArgs) -> ServerResult<()> {
    let data = require_path(c.data.clone(), "--data")?;
    let health = request_server_admin(&data, AdminRequest::Status).await?;
    let epoch = health
        .get("epoch")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let call = |kind: &'static str, name: &'static str, payload: Value| {
        let data = data.clone();
        let epoch = epoch.clone();
        async move {
            request_server_admin(
                &data,
                AdminRequest::Rpc {
                    request: CoreRequestEnvelope {
                        kind: kind.into(),
                        name: name.into(),
                        payload,
                        epoch,
                        request_id: Uuid::new_v4().to_string(),
                    },
                },
            )
            .await
        }
    };

    let zone_id = c.zone.unwrap_or_else(|| "local".into());
    let output = match cmd {
        ServerCommand::RemoteOn => {
            call("command", "remote.setEnabled", json!({ "enabled": true })).await?
        }
        ServerCommand::RemoteOff => {
            call("command", "remote.setEnabled", json!({ "enabled": false })).await?
        }
        ServerCommand::RemoteStatus => call("query", "remote.status", json!({})).await?,
        ServerCommand::AllowPairing => {
            let id =
                c.id.ok_or_else(|| ServerError::InvalidArgument("--id is required".into()))?;
            let code = c
                .code
                .ok_or_else(|| ServerError::InvalidArgument("--code is required".into()))?;
            let status = call("query", "remote.status", json!({})).await?;
            let matched = status
                .get("pairingRequests")
                .and_then(Value::as_array)
                .and_then(|arr| arr.iter().find(|r| r["id"].as_str() == Some(&id)))
                .filter(|r| r["verificationCode"].as_str() == Some(&code))
                .is_some();
            if !matched {
                return Err(ServerError::Unauthorized(
                    "pairing request expired or verification code mismatch".into(),
                ));
            }
            call(
                "command",
                "remote.decidePairing",
                json!({ "requestId": id, "allow": true }),
            )
            .await?
        }
        ServerCommand::DspLibrary => {
            call(
                "query",
                "zones.dsp.library",
                json!({
                    "zoneId": zone_id,
                    "assetOffset": c.asset_offset.unwrap_or(0),
                    "pluginOffset": c.plugin_offset.unwrap_or(0)
                }),
            )
            .await?
        }
        ServerCommand::DspParameters => {
            let mut payload = json!({
                "zoneId": zone_id,
                "sceneId": c.scene.unwrap_or_else(|| "default".into()),
                "offset": c.offset.unwrap_or(0)
            });
            if let Some(node) = c.node {
                payload["nodeId"] = json!(node);
            }
            call("query", "zones.dsp.parameters", payload).await?
        }
        ServerCommand::DspRemove => {
            let id =
                c.id.ok_or_else(|| ServerError::InvalidArgument("--id is required".into()))?;
            call(
                "command",
                "zones.dsp.library.edit",
                json!({ "zoneId": zone_id, "edit": { "kind": "removeAsset", "id": id } }),
            )
            .await?
        }
        ServerCommand::Vst3Scan => {
            let mut edit = json!({ "kind": "scan" });
            if !c.asset_root.is_empty() {
                edit["roots"] = json!(c.asset_root);
            }
            call(
                "command",
                "zones.dsp.library.edit",
                json!({ "zoneId": zone_id, "edit": edit }),
            )
            .await?
        }
        ServerCommand::DspEdit => {
            let path = require_path(c.request, "--request")?;
            let edit: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
            call(
                "command",
                "zones.dsp.library.edit",
                json!({ "zoneId": zone_id, "edit": edit }),
            )
            .await?
        }
        ServerCommand::DspImport | ServerCommand::DspProfileImport => {
            let from = require_path(c.from, "--from")?;
            let file_name = from
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let mut file = fs::File::open(&from)?;
            let size = file.metadata()?.len();
            let is_profile = matches!(cmd, ServerCommand::DspProfileImport);
            let kind = if is_profile {
                "profile".to_string()
            } else {
                c.kind
                    .or_else(|| infer_dsp_upload_kind(&file_name).map(str::to_string))
                    .unwrap_or_else(|| "impulseResponse".to_string())
            };
            let begin = call(
                "command",
                "zones.dsp.upload.begin",
                json!({ "zoneId": zone_id, "kind": kind, "fileName": file_name, "byteSize": size }),
            )
            .await?;
            let upload_id = begin["uploadId"].as_str().unwrap_or("").to_string();
            let chunk_size = begin["chunkBytes"]
                .as_u64()
                .unwrap_or(256 * 1024)
                .clamp(4096, 768 * 1024) as usize;
            let mut buf = vec![0u8; chunk_size];
            let mut offset = 0usize;
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                let encoded = encode_b64(&buf[..n]);
                call(
                    "command",
                    "zones.dsp.upload.chunk",
                    json!({ "zoneId": zone_id, "uploadId": upload_id, "offset": offset, "data": encoded }),
                )
                .await?;
                offset += n;
            }
            if is_profile {
                let preview = call(
                    "command",
                    "zones.dsp.profile.preview",
                    json!({ "zoneId": zone_id, "uploadId": upload_id }),
                )
                .await?;
                let has_issues = preview
                    .get("issues")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty());
                if !c.apply || has_issues {
                    let _ = call(
                        "command",
                        "zones.dsp.upload.cancel",
                        json!({ "zoneId": zone_id, "uploadId": upload_id }),
                    )
                    .await;
                    json!({ "applied": false, "preview": preview })
                } else {
                    let res = call(
                        "command",
                        "zones.dsp.profile.import",
                        json!({
                            "zoneId": zone_id,
                            "uploadId": upload_id,
                            "previewId": preview["previewId"],
                            "revision": preview["revision"]
                        }),
                    )
                    .await?;
                    json!({ "applied": true, "preview": preview, "result": res })
                }
            } else {
                call(
                    "command",
                    "zones.dsp.upload.commit",
                    json!({ "zoneId": zone_id, "uploadId": upload_id }),
                )
                .await?
            }
        }
        ServerCommand::DspProfileExport => {
            let to = require_path(c.to, "--to")?;
            let exp = call(
                "command",
                "zones.dsp.profile.export",
                json!({ "zoneId": zone_id, "name": c.name.unwrap_or_else(|| "Twilight Echo DSP".into()) }),
            )
            .await?;
            let dl_id = exp["downloadId"].as_str().unwrap_or("").to_string();
            let total = exp["byteSize"].as_u64().unwrap_or(0);
            let mut out = OpenOptions::new().write(true).create_new(true).open(&to)?;
            let mut offset = 0u64;
            while offset < total {
                let ch = call(
                    "query",
                    "zones.dsp.profile.chunk",
                    json!({ "zoneId": zone_id, "downloadId": dl_id, "offset": offset }),
                )
                .await?;
                let data_b64 = ch["data"].as_str().unwrap_or("");
                let bytes = decode_b64(data_b64)?;
                out.write_all(&bytes)?;
                offset = ch["nextOffset"].as_u64().unwrap_or(total);
            }
            let _ = call(
                "command",
                "zones.dsp.profile.release",
                json!({ "zoneId": zone_id, "downloadId": dl_id }),
            )
            .await;
            json!({ "file": to, "byteSize": total })
        }
        ServerCommand::Plugins => {
            call(
                "query",
                "plugins.management.list",
                json!({ "offset": c.offset.unwrap_or(0) }),
            )
            .await?
        }
        ServerCommand::PluginInstall => {
            let from = require_path(c.from, "--from")?;
            let file_name = from
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let mut file = fs::File::open(&from)?;
            let size = file.metadata()?.len();
            let begin = call(
                "command",
                "plugins.management.upload.begin",
                json!({ "fileName": file_name, "byteSize": size }),
            )
            .await?;
            let upload_id = begin["uploadId"].as_str().unwrap_or("").to_string();
            let chunk_size = begin["chunkBytes"]
                .as_u64()
                .unwrap_or(256 * 1024)
                .clamp(4096, 768 * 1024) as usize;
            let mut buf = vec![0u8; chunk_size];
            let mut offset = 0usize;
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                call(
                    "command",
                    "plugins.management.upload.chunk",
                    json!({ "uploadId": upload_id, "offset": offset, "data": encode_b64(&buf[..n]) }),
                )
                .await?;
                offset += n;
            }
            let preview = call(
                "command",
                "plugins.management.preview",
                json!({ "uploadId": upload_id }),
            )
            .await?;
            let has_issues = preview
                .get("issues")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            if !c.apply || has_issues {
                let _ = call(
                    "command",
                    "plugins.management.cancel",
                    json!({ "previewId": preview["previewId"] }),
                )
                .await;
                json!({ "applied": false, "preview": preview })
            } else {
                let res = call(
                    "command",
                    "plugins.management.install",
                    json!({ "previewId": preview["previewId"] }),
                )
                .await?;
                json!({ "applied": true, "preview": preview, "result": res })
            }
        }
        ServerCommand::PluginEnable
        | ServerCommand::PluginDisable
        | ServerCommand::PluginUninstall => {
            let id =
                c.id.ok_or_else(|| ServerError::InvalidArgument("--id is required".into()))?;
            let action = match cmd {
                ServerCommand::PluginEnable => "enable",
                ServerCommand::PluginDisable => "disable",
                ServerCommand::PluginUninstall => "uninstall",
                _ => unreachable!(),
            };
            // Fetch current revision-bound CAS token from `plugins.management.list` (`pluginManagement.ts:56-68`).
            let mut offset = 0u64;
            let mut found_plugin: Option<Value> = None;
            loop {
                let page = call(
                    "query",
                    "plugins.management.list",
                    json!({ "offset": offset }),
                )
                .await?;
                let items = page
                    .get("items")
                    .or_else(|| page.get("plugins"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let total = page.get("total").and_then(Value::as_u64).unwrap_or(0);
                if let Some(p) = items.iter().find(|item| item["id"].as_str() == Some(&id)) {
                    found_plugin = Some(p.clone());
                    break;
                }
                offset += items.len() as u64;
                if items.is_empty() || offset >= total {
                    break;
                }
            }
            let plugin = found_plugin
                .ok_or_else(|| ServerError::NotFound(format!("plugin `{id}` not found")))?;
            if action == "uninstall" && !c.apply {
                json!({ "applied": false, "plugin": plugin, "removeData": c.remove_data })
            } else {
                let token = plugin["token"].as_str().unwrap_or("");
                call(
                    "command",
                    "plugins.management.edit",
                    json!({
                        "id": id,
                        "token": token,
                        "action": action,
                        "removeData": c.remove_data
                    }),
                )
                .await?
            }
        }
        _ => unreachable!(),
    };

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

fn require_path(opt: Option<PathBuf>, flag: &str) -> ServerResult<PathBuf> {
    let p = opt.ok_or_else(|| ServerError::InvalidArgument(format!("missing required {flag}")))?;
    require_absolute_path(&p, flag)?;
    Ok(p)
}

fn encode_b64(bytes: &[u8]) -> String {
    crate::credentials::encode_b64(bytes)
}

fn decode_b64(input: &str) -> ServerResult<Vec<u8>> {
    crate::credentials::decode_b64(input)
}
