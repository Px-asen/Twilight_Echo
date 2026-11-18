//! Server transactional package/profile upgrade, rollback, recovery, and receipt lock state machine.
//!
//! Direct Rust parity with `src/main/server/upgrade.ts`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{ServerError, ServerResult};
use crate::maintenance::{new_destination, restore_server_profile, snapshot_locked_server_profile};
use crate::profile::{is_process_alive, lock_server_profile, require_absolute_path};

/// Upgrade transaction lifecycle phases (`upgrade.ts:39`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpgradePhase {
    Preparing,
    Prepared,
    Active,
    Failed,
    RecoveryRequired,
    RolledBack,
}

/// Application + Profile tuple stored in `upgrade.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInstanceRef {
    pub application: PathBuf,
    pub data: PathBuf,
    pub application_version: String,
}

/// Receipt persisted atomically to `<work>/upgrade.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeReceipt {
    pub format: String,
    pub version: u32,
    pub id: String,
    pub created_at: String,
    pub phase: UpgradePhase,
    pub owner_pid: u32,
    pub source: ServerInstanceRef,
    pub target: ServerInstanceRef,
    pub active: ServerInstanceRef,
    pub snapshot: PathBuf,
    pub rollback_data: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Parameters for `twilight-server upgrade`.
pub struct UpgradeOptions {
    pub source_application: PathBuf,
    pub target_application: PathBuf,
    pub data: PathBuf,
    pub work: PathBuf,
    pub service_name: Option<String>,
    pub apply: bool,
}

fn iso8601_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{secs}Z")
}

/// Validates and reads `<work>/upgrade.json`.
pub fn read_upgrade_receipt(work: &Path) -> ServerResult<UpgradeReceipt> {
    require_absolute_path(work, "--work")?;
    let path = work.join("upgrade.json");
    if !path.exists() {
        return Err(ServerError::NotFound(format!(
            "upgrade receipt missing at {}",
            path.display()
        )));
    }
    let raw = fs::read_to_string(&path)?;
    let receipt: UpgradeReceipt = serde_json::from_str(&raw)?;
    if receipt.format != "twilight-server-upgrade" || receipt.version != 1 {
        return Err(ServerError::InvalidArgument(
            "invalid upgrade.json receipt".into(),
        ));
    }
    Ok(receipt)
}

fn write_receipt_atomic(work: &Path, receipt: &UpgradeReceipt) -> ServerResult<()> {
    let path = work.join("upgrade.json");
    let tmp = work.join("upgrade.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(receipt)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Acquires `<work>/upgrade.lock` exclusively.
fn lock_upgrade_work(work: &Path) -> ServerResult<PathBuf> {
    fs::create_dir_all(work)?;
    let lock_path = work.join("upgrade.lock");
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                ServerError::Locked(format!("upgrade lock active at {}", lock_path.display()))
            } else {
                ServerError::Io(e)
            }
        })?;
    f.write_all(format!("{}", std::process::id()).as_bytes())?;
    Ok(lock_path)
}

/// Unlocks `<work>/upgrade.lock` only if its owning PID is no longer active.
pub fn unlock_upgrade(work: &Path) -> ServerResult<()> {
    require_absolute_path(work, "--work")?;
    let lock_path = work.join("upgrade.lock");
    if !lock_path.exists() {
        return Ok(());
    }
    let text = fs::read_to_string(&lock_path)?;
    if let Ok(pid) = text.trim().parse::<u32>() {
        if pid > 0 && is_process_alive(pid) {
            return Err(ServerError::Locked(format!(
                "upgrade owner process {pid} still alive"
            )));
        }
    }
    fs::remove_file(lock_path)?;
    Ok(())
}

fn read_pkg_version(app_dir: &Path) -> String {
    let pkg = app_dir.join("package.json");
    if let Ok(raw) = fs::read_to_string(pkg) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(ver) = v.get("version").and_then(serde_json::Value::as_str) {
                return ver.to_string();
            }
        }
    }
    env!("CARGO_PKG_VERSION").to_string()
}

/// Executes transactional server upgrade preview or apply (`upgrade`).
pub fn upgrade_server(opts: &UpgradeOptions) -> ServerResult<UpgradeReceipt> {
    require_absolute_path(&opts.source_application, "--from")?;
    require_absolute_path(&opts.target_application, "--to")?;
    require_absolute_path(&opts.data, "--data")?;
    require_absolute_path(&opts.work, "--work")?;

    let src_ver = read_pkg_version(&opts.source_application);
    let tgt_ver = read_pkg_version(&opts.target_application);
    let snapshot_dir = opts.work.join("snapshot");
    let target_data = opts.work.join("target-data");
    let rollback_data = opts.work.join("rollback-data");

    let mut receipt = UpgradeReceipt {
        format: "twilight-server-upgrade".into(),
        version: 1,
        id: Uuid::new_v4().to_string(),
        created_at: iso8601_now(),
        phase: UpgradePhase::Preparing,
        owner_pid: std::process::id(),
        source: ServerInstanceRef {
            application: opts.source_application.clone(),
            data: opts.data.clone(),
            application_version: src_ver.clone(),
        },
        target: ServerInstanceRef {
            application: opts.target_application.clone(),
            data: target_data.clone(),
            application_version: tgt_ver,
        },
        active: ServerInstanceRef {
            application: opts.source_application.clone(),
            data: opts.data.clone(),
            application_version: src_ver.clone(),
        },
        snapshot: snapshot_dir.clone(),
        rollback_data,
        service_name: opts.service_name.clone(),
        error: None,
    };

    if !opts.apply {
        receipt.phase = UpgradePhase::Prepared;
        return Ok(receipt);
    }

    let lock_path = lock_upgrade_work(&opts.work)?;
    let res = (|| -> ServerResult<UpgradeReceipt> {
        write_receipt_atomic(&opts.work, &receipt)?;
        let _profile_lock = lock_server_profile(&opts.data)?;
        let dest_snap = new_destination(&opts.data, &snapshot_dir)?;
        let _manifest = snapshot_locked_server_profile(&opts.data, &dest_snap, &src_ver)?;
        restore_server_profile(&dest_snap, &target_data, &src_ver)?;
        rebase_upgraded_settings(&opts.data, &target_data)?;
        receipt.phase = UpgradePhase::Active;
        receipt.active = receipt.target.clone();
        write_receipt_atomic(&opts.work, &receipt)?;
        Ok(receipt)
    })();

    let _ = fs::remove_file(lock_path);
    res
}

/// Rolls back an active or failed upgrade back onto `rollbackData` from the immutable snapshot.
pub fn rollback_server(work: &Path, apply: bool) -> ServerResult<UpgradeReceipt> {
    let mut receipt = read_upgrade_receipt(work)?;
    if !apply {
        return Ok(receipt);
    }
    let lock_path = lock_upgrade_work(work)?;
    let res = (|| -> ServerResult<UpgradeReceipt> {
        if !receipt.rollback_data.exists() {
            restore_server_profile(
                &receipt.snapshot,
                &receipt.rollback_data,
                &receipt.source.application_version,
            )?;
        }
        receipt.phase = UpgradePhase::RolledBack;
        receipt.active = receipt.source.clone();
        receipt.active.data = receipt.rollback_data.clone();
        write_receipt_atomic(work, &receipt)?;
        Ok(receipt)
    })();
    let _ = fs::remove_file(lock_path);
    res
}

/// Completes or cleans up an interrupted upgrade transaction (`upgrade-recover`).
pub fn recover_upgrade(work: &Path, apply: bool) -> ServerResult<UpgradeReceipt> {
    let mut receipt = read_upgrade_receipt(work)?;
    if !apply {
        return Ok(receipt);
    }
    unlock_upgrade(work)?;
    if matches!(
        receipt.phase,
        UpgradePhase::Preparing | UpgradePhase::Prepared
    ) {
        receipt.phase = UpgradePhase::Failed;
        receipt.error = Some("interrupted prior to cutover; source remains active".into());
        write_receipt_atomic(work, &receipt)?;
    }
    Ok(receipt)
}

/// Rebinds owned cache and `dsp-assets` paths inside `settings.json` + `.bak` when moving profile paths (`upgradeConfiguration.ts`).
pub fn rebase_upgraded_settings(source: &Path, destination: &Path) -> ServerResult<()> {
    fn rebase_path(raw: &str, from_root: &Path, to_root: &Path) -> Option<String> {
        let candidate = Path::new(raw);
        if !candidate.is_absolute() {
            return None;
        }
        let rel = candidate.strip_prefix(from_root).ok()?;
        Some(to_root.join(rel).to_string_lossy().into_owned())
    }

    for suffix in ["", ".bak"] {
        let file = destination.join(format!("settings.json{suffix}"));
        if !file.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&file) else {
            continue;
        };
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let Some(obj) = value.as_object_mut() else {
            continue;
        };
        for key in ["cachePath", "musicCachePath"] {
            if let Some(s) = obj.get(key).and_then(serde_json::Value::as_str) {
                if let Some(next) = rebase_path(s, source, destination) {
                    obj.insert(key.into(), serde_json::Value::String(next));
                }
            }
        }
        let old_assets = source.join("dsp-assets");
        let new_assets = destination.join("dsp-assets");
        if let Some(ir) = obj
            .get("audioProcessing")
            .and_then(|v| v.get("convolverIrPath"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
        {
            if let Some(next) = rebase_path(&ir, &old_assets, &new_assets) {
                if let Some(ap) = obj
                    .get_mut("audioProcessing")
                    .and_then(serde_json::Value::as_object_mut)
                {
                    ap.insert("convolverIrPath".into(), serde_json::Value::String(next));
                }
            }
        }
        if let Some(scenes) = obj
            .get_mut("dspScenes")
            .and_then(serde_json::Value::as_array_mut)
        {
            for scene in scenes {
                if let Some(nodes) = scene
                    .pointer_mut("/graph/nodes")
                    .and_then(serde_json::Value::as_array_mut)
                {
                    for node in nodes {
                        if let Some(ir) = node
                            .pointer("/params/impulseResponsePath")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_string)
                        {
                            if let Some(next) = rebase_path(&ir, &old_assets, &new_assets) {
                                if let Some(params) = node
                                    .get_mut("params")
                                    .and_then(serde_json::Value::as_object_mut)
                                {
                                    params.insert(
                                        "impulseResponsePath".into(),
                                        serde_json::Value::String(next),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        fs::write(&file, serde_json::to_vec(&value)?)?;
    }
    Ok(())
}
