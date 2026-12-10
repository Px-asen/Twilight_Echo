//! Real headless plugin management backed by `twilight_plugins::PluginManager`
//! with Electron `CorePluginManagement` compatibility policy, semver validation,
//! revision-bound CAS tokens, and `remotePluginManagement` authorization gating.
//!
//! Direct Rust parity with `src/core/plugins/management.ts` & `src/shared/pluginManagement.ts`.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde_json::{Value, json};
use twilight_core::TwilightRuntime;
use twilight_plugins::{
    TwilightPluginDescriptor, TwilightPluginManifest, TwilightPluginStatus, TwilightPluginType,
    extract_tep_package, hex_sha256, is_compatible_version_range,
};
use uuid::Uuid;

use crate::credentials::decode_b64;
use crate::error::{ServerError, ServerResult};

/// Canonical host semver evaluated against plugin `engines.twilightEcho` ranges (`hub_plugins.rs:34`).
pub const PLUGIN_HOST_COMPAT_VERSION: &str = "2.0.3";
/// Maximum `.tep` upload size (`50 MiB`, matching `PLUGIN_UPLOAD_BYTES`).
pub const PLUGIN_UPLOAD_MAX_BYTES: u64 = 50 * 1024 * 1024;
/// Chunk transfer size (`256 KiB` <= Electron `PLUGIN_TRANSFER_BYTES = 768 KiB`).
pub const PLUGIN_TRANSFER_CHUNK_BYTES: usize = 256 * 1024;
/// Staged preview expiration window (`10 minutes`, matching `CorePluginManagement:64`).
const PREVIEW_TTL_MS: u64 = 600_000;

#[derive(Debug)]
struct PluginUploadSession {
    file_name: String,
    byte_size: u64,
    buf: Vec<u8>,
}

#[derive(Debug)]
struct PendingPluginPreview {
    staged_dir: PathBuf,
    tep_path: PathBuf,
    manifest: TwilightPluginManifest,
    issues: Vec<String>,
    expires_at_ms: u64,
}

/// Server-side headless plugin manager wrapping `TwilightRuntime::plugin_manager()`.
pub struct ServerPluginManager {
    root: PathBuf,
    remote_enabled: bool,
    revision: AtomicU64,
    next_seq: AtomicU64,
    uploads: Mutex<HashMap<String, PluginUploadSession>>,
    previews: Mutex<HashMap<String, PendingPluginPreview>>,
}

impl ServerPluginManager {
    /// Creates a new headless plugin management coordinator bound to profile `root`.
    #[must_use]
    pub fn new(root: PathBuf, remote_enabled: bool) -> Self {
        Self {
            root,
            remote_enabled,
            revision: AtomicU64::new(1),
            next_seq: AtomicU64::new(1),
            uploads: Mutex::new(HashMap::new()),
            previews: Mutex::new(HashMap::new()),
        }
    }

    fn require_writable(&self, is_admin: bool) -> ServerResult<()> {
        if !is_admin && !self.remote_enabled {
            return Err(ServerError::Forbidden(
                "Server 尚未开启远程扩展管理".into(),
            ));
        }
        Ok(())
    }

    /// Evaluates headless compatibility policy matching `src/core/plugins/management.ts:34-40`.
    #[must_use]
    pub fn headless_issues(manifest: &TwilightPluginManifest) -> Vec<String> {
        let mut issues = Vec::new();
        if !is_compatible_version_range(
            &manifest.engines.twilight_echo,
            PLUGIN_HOST_COMPAT_VERSION,
            false,
        ) {
            issues.push(format!(
                "需要其他版本的 Twilight Echo（声明范围 {}，当前宿主 {}）",
                manifest.engines.twilight_echo, PLUGIN_HOST_COMPAT_VERSION
            ));
        }
        if manifest.plugin_type.iter().any(|t| {
            matches!(
                t,
                TwilightPluginType::Ui | TwilightPluginType::Theme | TwilightPluginType::Dsp
            )
        }) {
            issues.push("此扩展需要桌面界面或原生 DSP 工作台，请在桌面端管理".into());
        }
        issues
    }

    /// Computes a deterministic revision-bound CAS token (`shared/pluginManagement.ts:26-27`).
    #[must_use]
    pub fn cas_token(&self, desc: &TwilightPluginDescriptor) -> String {
        let rev = self.revision.load(Ordering::Acquire);
        let status_str = plugin_status_str(desc.status);
        json!([
            desc.manifest.id,
            desc.manifest.version,
            desc.enabled,
            desc.requested_enabled.unwrap_or(desc.enabled),
            status_str,
            desc.updated_at.as_deref().unwrap_or(""),
            rev,
        ])
        .to_string()
    }

    /// Lists all discovered plugins (`plugins.management.list`) with real Electron schema & CAS tokens.
    pub async fn list(
        &self,
        is_admin: bool,
        payload: &Value,
        core_rt: &TwilightRuntime,
    ) -> Value {
        let offset = payload.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let all = core_rt.plugin_manager().list_descriptors().await;
        let total = all.len();
        let entries: Vec<Value> = all
            .iter()
            .skip(offset)
            .take(100)
            .map(|d| {
                let issues = Self::headless_issues(&d.manifest);
                let token = self.cas_token(d);
                json!({
                    "id": d.manifest.id,
                    "name": d.manifest.name,
                    "version": d.manifest.version,
                    "description": d.manifest.description,
                    "author": d.manifest.author,
                    "enabled": d.enabled,
                    "status": plugin_status_str(d.status),
                    "builtIn": d.built_in,
                    "type": d.manifest.plugin_type,
                    "permissions": d.manifest.permissions,
                    "issues": issues,
                    "token": token,
                })
            })
            .collect();

        json!({
            "canManage": is_admin || self.remote_enabled,
            "maxUploadBytes": PLUGIN_UPLOAD_MAX_BYTES,
            "total": total,
            "offset": offset,
            "items": entries,
            "plugins": entries,
        })
    }

    /// Begins a chunked `.tep` package upload (`plugins.management.upload.begin`).
    pub fn upload_begin(&self, is_admin: bool, payload: &Value) -> ServerResult<Value> {
        self.require_writable(is_admin)?;
        let file_name = payload
            .get("fileName")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing fileName".into()))?
            .to_string();
        if !valid_plugin_upload_name(&file_name) {
            return Err(ServerError::InvalidArgument(
                "plugin upload fileName must be a safe .tep archive name".into(),
            ));
        }
        let byte_size = payload
            .get("byteSize")
            .and_then(Value::as_u64)
            .filter(|&s| s > 0 && s <= PLUGIN_UPLOAD_MAX_BYTES)
            .ok_or_else(|| {
                ServerError::InvalidArgument("invalid .tep byteSize (must be 1..=50 MiB)".into())
            })?;

        let upload_id = format!("plg-up-{}", self.next_seq.fetch_add(1, Ordering::Relaxed));
        self.uploads.lock().insert(
            upload_id.clone(),
            PluginUploadSession {
                file_name,
                byte_size,
                buf: Vec::with_capacity(byte_size.min(1024 * 1024) as usize),
            },
        );
        Ok(json!({
            "uploadId": upload_id,
            "chunkBytes": PLUGIN_TRANSFER_CHUNK_BYTES,
        }))
    }

    /// Appends a base64 chunk to a `.tep` upload (`plugins.management.upload.chunk`).
    pub fn upload_chunk(&self, is_admin: bool, payload: &Value) -> ServerResult<Value> {
        self.require_writable(is_admin)?;
        let upload_id = payload
            .get("uploadId")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let data_b64 = payload
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing base64 chunk".into()))?;
        let decoded = decode_b64(data_b64)?;
        let mut uploads = self.uploads.lock();
        let sess = uploads
            .get_mut(upload_id)
            .ok_or_else(|| ServerError::NotFound("unknown plugin uploadId".into()))?;
        if let Some(expected_offset) = payload.get("offset").and_then(Value::as_u64)
            && expected_offset as usize != sess.buf.len()
        {
            return Err(ServerError::Conflict(format!(
                "plugin chunk offset mismatch: expected {}, got {expected_offset}",
                sess.buf.len()
            )));
        }
        if sess.buf.len() as u64 + decoded.len() as u64 > sess.byte_size {
            return Err(ServerError::InvalidArgument(
                "plugin upload chunk exceeds declared byteSize".into(),
            ));
        }
        sess.buf.extend_from_slice(&decoded);
        Ok(json!({ "offset": sess.buf.len() }))
    }

    /// Cancels an in-flight `.tep` upload (`plugins.management.upload.cancel`).
    pub fn upload_cancel(&self, payload: &Value) -> Value {
        if let Some(id) = payload.get("uploadId").and_then(Value::as_str) {
            self.uploads.lock().remove(id);
        }
        json!({ "cancelled": true })
    }

    /// Extracts and inspects a staged `.tep` package (`plugins.management.preview`),
    /// enforcing headless type policy, `engines.twilightEcho` semver check, SHA-256 & signature status.
    pub async fn preview(
        &self,
        is_admin: bool,
        payload: &Value,
        core_rt: &TwilightRuntime,
    ) -> ServerResult<Value> {
        self.require_writable(is_admin)?;
        let upload_id = payload
            .get("uploadId")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let sess = self
            .uploads
            .lock()
            .remove(upload_id)
            .ok_or_else(|| ServerError::NotFound("unknown plugin uploadId".into()))?;
        if sess.buf.len() as u64 != sess.byte_size {
            return Err(ServerError::InvalidArgument(
                "incomplete .tep upload".into(),
            ));
        }

        let stage_dir = self
            .root
            .join("plugin-data")
            .join("staging")
            .join(format!("srv-{}", Uuid::new_v4()));
        fs::create_dir_all(&stage_dir)?;
        let tep_path = stage_dir.join(&sess.file_name);
        fs::write(&tep_path, &sess.buf)?;

        let sha256 = hex_sha256(&sess.buf);
        let extract_dir = stage_dir.join("inspect");
        let extracted = match extract_tep_package(&tep_path, &extract_dir) {
            Ok(ext) => ext,
            Err(err) => {
                let _ = fs::remove_dir_all(&stage_dir);
                return Err(ServerError::Plugins(err));
            }
        };
        let _ = fs::remove_dir_all(&extract_dir);

        // Also run PluginManager's native preview to collect signature/trust evidence & built-in check.
        let pm_preview = match core_rt.preview_tep_install(&tep_path).await {
            Ok(p) => p,
            Err(err) => {
                let _ = fs::remove_dir_all(&stage_dir);
                return Err(ServerError::Core(err));
            }
        };

        let mut issues = Self::headless_issues(&extracted.manifest);
        if pm_preview.built_in_blocked {
            issues.push("自带插件不能被覆盖安装".into());
        }

        let existing = core_rt
            .plugin_manager()
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == extracted.manifest.id);

        let preview_id = format!("plg-prev-{}", Uuid::new_v4());
        let expires_at = now_epoch_ms().saturating_add(PREVIEW_TTL_MS);

        let response = json!({
            "previewId": preview_id,
            "plugin": {
                "id": extracted.manifest.id,
                "name": extracted.manifest.name,
                "version": extracted.manifest.version,
                "description": extracted.manifest.description,
                "author": extracted.manifest.author,
                "type": extracted.manifest.plugin_type,
                "permissions": extracted.manifest.permissions,
                "dependencies": extracted.manifest.dependencies,
                "engines": extracted.manifest.engines,
            },
            "sha256": pm_preview.sha256.unwrap_or(sha256),
            "signatureStatus": pm_preview.signature_status,
            "publisher": pm_preview.publisher,
            "keyFingerprintSha256": pm_preview.key_fingerprint_sha256,
            "official": pm_preview.official,
            "previousVersion": existing.as_ref().map(|d| d.manifest.version.clone()),
            "previouslyEnabled": existing.as_ref().is_some_and(|d| d.enabled),
            "canInstall": issues.is_empty(),
            "issues": issues,
            "expiresAt": expires_at,
        });

        self.previews.lock().insert(
            preview_id,
            PendingPluginPreview {
                staged_dir: stage_dir,
                tep_path,
                manifest: extracted.manifest,
                issues,
                expires_at_ms: expires_at,
            },
        );
        Ok(response)
    }

    /// Installs a previously previewed & headless-compatible `.tep` package via real `PluginManager`
    /// (`plugins.management.install`).
    pub async fn install(
        &self,
        is_admin: bool,
        payload: &Value,
        core_rt: &TwilightRuntime,
    ) -> ServerResult<Value> {
        self.require_writable(is_admin)?;
        let preview_id = payload
            .get("previewId")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing previewId".into()))?;
        let pending = self
            .previews
            .lock()
            .remove(preview_id)
            .ok_or_else(|| ServerError::NotFound("扩展预览不存在或已失效".into()))?;

        let cleanup = || {
            let _ = fs::remove_dir_all(&pending.staged_dir);
        };

        if now_epoch_ms() > pending.expires_at_ms {
            cleanup();
            return Err(ServerError::NotFound("扩展预览已过期".into()));
        }
        if !pending.issues.is_empty() {
            cleanup();
            return Err(ServerError::Forbidden(format!(
                "此扩展不适用于当前无头宿主: {}",
                pending.issues.join("; ")
            )));
        }

        let installed = match core_rt
            .install_tep_package_confirmed(&pending.tep_path, true)
            .await
        {
            Ok(m) => m,
            Err(err) => {
                cleanup();
                return Err(ServerError::Core(err));
            }
        };
        cleanup();
        self.revision.fetch_add(1, Ordering::AcqRel);

        let desc = core_rt
            .plugin_manager()
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == installed.id);
        let token = desc.as_ref().map(|d| self.cas_token(d));

        Ok(json!({
            "id": installed.id,
            "name": installed.name,
            "version": installed.version,
            "enabled": desc.as_ref().is_some_and(|d| d.enabled),
            "token": token,
            "installed": {
                "id": pending.manifest.id,
                "name": pending.manifest.name,
                "version": pending.manifest.version,
                "enabled": desc.as_ref().is_some_and(|d| d.enabled),
            }
        }))
    }

    /// Cancels a staged plugin preview and cleans up temporary extracted files (`plugins.management.cancel`).
    pub fn cancel_preview(&self, payload: &Value) -> Value {
        if let Some(id) = payload.get("previewId").and_then(Value::as_str)
            && let Some(pending) = self.previews.lock().remove(id)
        {
            let _ = fs::remove_dir_all(&pending.staged_dir);
        }
        json!({ "cancelled": true })
    }

    /// Performs CAS-checked `enable`, `disable`, or `uninstall` via real `PluginManager`
    /// (`plugins.management.edit`).
    pub async fn edit(
        &self,
        is_admin: bool,
        payload: &Value,
        core_rt: &TwilightRuntime,
    ) -> ServerResult<Value> {
        self.require_writable(is_admin)?;
        let id = payload
            .get("id")
            .or_else(|| payload.get("pluginId"))
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing plugin id".into()))?;
        let action = payload
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing plugin action".into()))?;
        let supplied_token = payload
            .get("token")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ServerError::Conflict("missing CAS token; refresh plugin list first".into())
            })?;
        let remove_data = payload
            .get("removeData")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let desc = core_rt
            .plugin_manager()
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == id)
            .ok_or_else(|| ServerError::NotFound(format!("plugin `{id}` not found")))?;

        let expected_token = self.cas_token(&desc);
        if supplied_token != expected_token {
            return Err(ServerError::Conflict(
                "扩展状态已发生变化，请刷新列表后重试（CAS token 不匹配）".into(),
            ));
        }

        match action {
            "enable" => {
                let issues = Self::headless_issues(&desc.manifest);
                if !issues.is_empty() {
                    return Err(ServerError::Forbidden(format!(
                        "此扩展不适用于当前无头宿主: {}",
                        issues.join("; ")
                    )));
                }
                let updated = core_rt.set_plugin_enabled_and_sync(id, true).await?;
                self.revision.fetch_add(1, Ordering::AcqRel);
                let new_token = self.cas_token(&updated);
                Ok(json!({
                    "ok": true,
                    "id": id,
                    "action": action,
                    "enabled": updated.enabled,
                    "status": plugin_status_str(updated.status),
                    "token": new_token,
                }))
            }
            "disable" => {
                let updated = core_rt.set_plugin_enabled_and_sync(id, false).await?;
                self.revision.fetch_add(1, Ordering::AcqRel);
                let new_token = self.cas_token(&updated);
                Ok(json!({
                    "ok": true,
                    "id": id,
                    "action": action,
                    "enabled": updated.enabled,
                    "status": plugin_status_str(updated.status),
                    "token": new_token,
                }))
            }
            "uninstall" => {
                if desc.built_in {
                    return Err(ServerError::Forbidden(
                        "自带内置扩展不允许卸载".into(),
                    ));
                }
                core_rt.uninstall_plugin(id, remove_data).await?;
                self.revision.fetch_add(1, Ordering::AcqRel);
                Ok(json!({
                    "ok": true,
                    "id": id,
                    "action": action,
                    "uninstalled": true,
                    "removeData": remove_data,
                }))
            }
            other => Err(ServerError::InvalidArgument(format!(
                "unknown plugin action `{other}`"
            ))),
        }
    }

    /// Cleans up all staged uploads and previews during shutdown.
    pub fn shutdown(&self) {
        self.uploads.lock().clear();
        let previews: Vec<PendingPluginPreview> =
            self.previews.lock().drain().map(|(_, p)| p).collect();
        for p in previews {
            let _ = fs::remove_dir_all(&p.staged_dir);
        }
    }
}

fn plugin_status_str(status: TwilightPluginStatus) -> &'static str {
    match status {
        TwilightPluginStatus::Installed => "installed",
        TwilightPluginStatus::Enabled => "enabled",
        TwilightPluginStatus::Disabled => "disabled",
        TwilightPluginStatus::Invalid => "invalid",
        TwilightPluginStatus::Failed => "failed",
    }
}

fn valid_plugin_upload_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 160
        && !trimmed.starts_with('.')
        && !trimmed.contains(['\\', '/', ':', '\0', '\r', '\n'])
        && trimmed.to_ascii_lowercase().ends_with(".tep")
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
