//! Original-client plugin lifecycle and reviewed package transfers.
use super::*;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use twilight_plugins::{
    TwilightPluginInstallPreview, TwilightPluginManifest, TwilightPluginType,
    runtime::manager::PluginManager,
};

pub(super) const QUERIES: &[&str] = &["plugins.management.list"];
pub(super) const COMMANDS: &[&str] = &[
    "plugins.management.edit",
    "plugins.management.upload.begin",
    "plugins.management.upload.chunk",
    "plugins.management.upload.cancel",
    "plugins.management.preview",
    "plugins.management.install",
    "plugins.management.cancel",
];
const MAX_BYTES: u64 = 50 * 1024 * 1024;
struct Preview {
    owner: String,
    upload: transfers::Upload,
    receipt: TwilightPluginInstallPreview,
    token: String,
    enabled: bool,
    issues: Vec<String>,
    expires: Instant,
}
pub(crate) struct State {
    uploads: transfers::Uploads,
    pending: HashMap<String, Preview>,
    enabled: bool,
    headless: bool,
}
impl State {
    pub(crate) fn new(enabled: bool, headless: bool) -> Self {
        Self {
            uploads: Default::default(),
            pending: Default::default(),
            enabled,
            headless,
        }
    }
    pub(crate) fn clear(&mut self) {
        self.uploads.clear();
        self.pending.clear();
    }
    pub(crate) fn disconnect(&mut self, owner: &str) {
        self.uploads.disconnect(owner);
        self.pending.retain(|_, v| v.owner != owner);
    }
    pub(crate) fn expire(&mut self) {
        self.uploads.expire();
        self.pending.retain(|_, v| v.expires > Instant::now());
    }
    fn issues(&self, m: &TwilightPluginManifest) -> Vec<String> {
        let mut issues = Vec::new();
        if !twilight_plugins::is_compatible_version_range(
            &m.engines.twilight_echo,
            crate::hub::hub_plugins::PLUGIN_HOST_COMPAT_VERSION,
            false,
        ) {
            issues.push("需要其他版本的 Twilight Echo".into());
        }
        if self.headless
            && m.plugin_type.iter().any(|t| {
                matches!(
                    t,
                    TwilightPluginType::Ui | TwilightPluginType::Theme | TwilightPluginType::Dsp
                )
            })
        {
            issues.push("此扩展需要桌面界面或原生 DSP 工作台，请在桌面端管理".into());
        }
        issues
    }
}
impl From<twilight_plugins::PluginError> for Failure {
    fn from(e: twilight_plugins::PluginError) -> Self {
        use twilight_plugins::PluginError::*;
        match e {
            NotFound(_) => Self("NOT_FOUND"),
            InvalidInput(_) | Json(_) => Self("INVALID_REQUEST"),
            PermissionDenied(_) | Security(_) => Self("FORBIDDEN"),
            _ => Self("FAILED"),
        }
    }
}
fn string<'a>(p: &'a Value, k: &str, max: usize) -> Result<&'a str> {
    let s = text(&p[k], max)?;
    if s.trim().is_empty() || s.contains(['\r', '\n']) {
        Err(Failure("INVALID_REQUEST"))
    } else {
        Ok(s)
    }
}

impl TwilightRuntime {
    pub(super) async fn remote_protocol_plugins(
        &self,
        env: &Envelope,
        owner: &str,
    ) -> Result<Value> {
        let mut state = self.remote_plugins.lock().await;
        state.expire();
        let p = &env.payload;
        let manager = self.plugin_manager();
        let enabled = state.enabled || self.app.settings().snapshot().remote_plugin_management;
        if env.name == "plugins.management.list" {
            only(p, &["offset"])?;
            let offset = p.get("offset").map(uint).transpose()?.unwrap_or(0) as usize;
            let all = manager.list_descriptors().await;
            let items=all.iter().skip(offset).take(100).map(|d|json!({
                "id":d.manifest.id,"name":d.manifest.name,"version":d.manifest.version,"description":d.manifest.description,
                "author":d.manifest.author,"type":d.manifest.plugin_type,"permissions":d.manifest.permissions,
                "enabled":d.enabled,"status":d.status,"builtIn":d.built_in,"token":PluginManager::management_token(Some(d)),"issues":state.issues(&d.manifest)
            })).collect::<Vec<_>>();
            return Ok(
                json!({"canManage":enabled,"total":all.len(),"offset":offset,"items":items,"maxUploadBytes":MAX_BYTES}),
            );
        }
        // Cancellation remains available if the host withdraws management while a review is open.
        if !enabled
            && !matches!(
                env.name.as_str(),
                "plugins.management.cancel" | "plugins.management.upload.cancel"
            )
        {
            return Err(Failure("FORBIDDEN"));
        }
        match env.name.as_str() {
            "plugins.management.upload.begin" => {
                only(p, &["fileName", "byteSize"])?;
                let name = string(p, "fileName", 160)?;
                if !name.to_ascii_lowercase().ends_with(".tep") {
                    return Err(Failure("INVALID_REQUEST"));
                }
                state.uploads.begin(
                    owner,
                    "plugins",
                    "plugin",
                    name,
                    uint(&p["byteSize"])?,
                    MAX_BYTES,
                )
            }
            "plugins.management.upload.chunk" => {
                only(p, &["uploadId", "offset", "data"])?;
                state.uploads.chunk(
                    owner,
                    "plugins",
                    string(p, "uploadId", 160)?,
                    uint(&p["offset"])?,
                    p["data"].as_str().ok_or(Failure("INVALID_REQUEST"))?,
                )
            }
            "plugins.management.upload.cancel" => {
                only(p, &["uploadId"])?;
                state
                    .uploads
                    .cancel(owner, "plugins", string(p, "uploadId", 160)?)?;
                Ok(Value::Null)
            }
            "plugins.management.preview" => {
                only(p, &["uploadId"])?;
                if state.pending.len() >= 2 {
                    return Err(Failure("BUSY"));
                }
                let upload = state
                    .uploads
                    .take(owner, "plugins", string(p, "uploadId", 160)?)?;
                let (receipt, m) = manager.preview_tep_candidate(&upload.path).await?;
                let all = manager.list_descriptors().await;
                let previous = all.iter().find(|d| d.manifest.id == m.id);
                let token = PluginManager::management_token(previous);
                let enabled = previous.is_some_and(|d| d.enabled);
                let mut issues = state.issues(&m);
                if receipt.built_in_blocked {
                    issues.push("自带插件不能被覆盖安装".into());
                }
                let id = uuid::Uuid::new_v4().to_string();
                let view = json!({"previewId":id,"plugin":{"id":m.id,"name":m.name,"version":m.version,"description":m.description,"author":m.author,"type":m.plugin_type,"permissions":m.permissions,"dependencies":m.dependencies},
                    "previousVersion":previous.map(|d|&d.manifest.version),"previouslyEnabled":enabled,"issues":issues,"expiresAt":super::super::now_epoch_ms()+600_000});
                state.pending.insert(
                    id,
                    Preview {
                        owner: owner.into(),
                        upload,
                        receipt,
                        token,
                        enabled,
                        issues,
                        expires: Instant::now() + Duration::from_secs(600),
                    },
                );
                Ok(view)
            }
            "plugins.management.install" | "plugins.management.cancel" => {
                only(p, &["previewId"])?;
                let id = string(p, "previewId", 160)?;
                let preview = state
                    .pending
                    .get(id)
                    .filter(|v| v.owner == owner)
                    .ok_or(Failure("NOT_FOUND"))?;
                if env.name.ends_with(".cancel") {
                    state.pending.remove(id);
                    return Ok(Value::Null);
                }
                if !preview.issues.is_empty() {
                    return Err(Failure("UNSUPPORTED_CAPABILITY"));
                }
                let preview = state.pending.remove(id).unwrap();
                let _keep_uploaded_bytes = &preview.upload;
                let manifest = manager
                    .install_managed(&preview.receipt, &preview.token, preview.enabled)
                    .await?
                    .ok_or(Failure("STALE_REVISION"))?;
                if let Err(error) = self.refresh_automatic_metadata(false, None).await {
                    tracing::warn!(%error,"metadata refresh after managed install postponed");
                }
                Ok(json!({"id":manifest.id,"version":manifest.version,"enabled":preview.enabled}))
            }
            "plugins.management.edit" => {
                only(p, &["id", "token", "action", "removeData"])?;
                let id = string(p, "id", 160)?;
                let token = string(p, "token", 1024)?;
                let action = string(p, "action", 20)?;
                if !["enable", "disable", "uninstall"].contains(&action)
                    || p.get("removeData").is_some() && action != "uninstall"
                {
                    return Err(Failure("INVALID_REQUEST"));
                }
                let remove = p
                    .get("removeData")
                    .map(boolean)
                    .transpose()?
                    .unwrap_or(false);
                let all = manager.list_descriptors().await;
                let desc = all
                    .iter()
                    .find(|d| d.manifest.id == id)
                    .ok_or(Failure("NOT_FOUND"))?;
                if action == "enable" && !state.issues(&desc.manifest).is_empty() {
                    return Err(Failure("UNSUPPORTED_CAPABILITY"));
                }
                if !manager
                    .edit_managed(
                        id,
                        token,
                        (action != "uninstall").then_some(action == "enable"),
                        remove,
                    )
                    .await?
                {
                    return Err(Failure("STALE_REVISION"));
                }
                if action != "enable" {
                    self.experience_host.clear_ui_contributions(id);
                }
                *self
                    .metadata_provider_epochs
                    .lock()
                    .entry(id.into())
                    .or_default() += 1;
                if let Err(error) = self.refresh_automatic_metadata(false, None).await {
                    tracing::warn!(%error,"metadata refresh after managed edit postponed");
                }
                Ok(Value::Null)
            }
            _ => Err(Failure("UNSUPPORTED_CAPABILITY")),
        }
    }
}

#[cfg(test)]
#[path = "remote_protocol_plugins_tests.rs"]
mod tests;
