use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde_json::{Map, Value, json};
use twilight_core::hub::hub_plugins::{
    OpenedPluginExperience, PluginDetailedInfo, PluginMarketSnapshot, RhineMetadataQueryKind,
    RhineMetadataQueryResult,
};
use twilight_core::twilight_db::library::{
    LibraryPagedReader, LibraryQuery, SortDirection, get_track_by_id, query_window_snapshot,
};
use twilight_core::twilight_plugins::package::is_sensitive_storage_key;
use twilight_core::twilight_plugins::types::{
    TwilightPluginIndexInstallState, TwilightPluginIndexLoadedFrom, TwilightPluginIndexSourceKind,
};
use twilight_core::twilight_plugins::{
    ExperienceActionEvent, PluginSettingField, PluginSettingFieldType, PluginWorkerDiagnostics,
    PluginWorkerHealthState, TwilightPluginIndexEntry, TwilightPluginIndexStatus,
    TwilightPluginInstallPreview, TwilightPluginSignatureStatus, TwilightPluginStatus,
    TwilightPluginType, TwilightPluginVerificationLevel, TwilightUiContribution,
    TwilightUiContributionKind, redact_sensitive_text,
};
use twilight_shell::hub_pages::{
    ActivePluginExperienceState, DEFAULT_VISIBLE_MARKET_PLUGINS, ExperienceConsoleEntry,
    ExperienceConsoleState, InstalledPluginItem, MarketPluginItem, PluginCardExtras,
    PluginIndexStatusBanner, PluginInstallConfirmState, PluginLogsModalState, PluginModalState,
    PluginOverlayState, PluginPathPromptState, PluginSettingFieldItem, PluginSettingOptionItem,
    PluginSettingsModalState, PluginSettingsPanelCommand, PluginTrustTone,
    PluginUninstallModalState, RhineArchiveTrack, RhineCreditPerson, RhineMatchStatus,
    RhineMediaKind,
};
use twilight_shell::view_model::PluginTitleButton;
use twilight_core::navigation::NavigationCatalog;

use super::*;

pub(super) static PLUGIN_OVERLAY_STORE: LazyLock<parking_lot::RwLock<PluginOverlayState>> =
    LazyLock::new(|| parking_lot::RwLock::new(PluginOverlayState::default()));
static RHINE_CONSOLE_STORE: LazyLock<parking_lot::RwLock<ExperienceConsoleState>> =
    LazyLock::new(|| parking_lot::RwLock::new(ExperienceConsoleState::default()));

#[derive(Debug, Clone)]
pub enum Event {
    PlayerExtensionError(String),
    HydratePlugins,
    PluginsHydrated {
        detailed: Vec<PluginDetailedInfo>,
        market: Result<PluginMarketSnapshot, String>,
        dev_mode: bool,
        ui_contribs: Vec<TwilightUiContribution>,
        navigation_catalog:NavigationCatalog,
        isolation_diagnostics: Vec<PluginWorkerDiagnostics>,
    },
    RestartPlugin(String),
    RestartFinished {
        plugin_id: String,
        result: Result<PluginWorkerDiagnostics, String>,
    },
    RefreshIsolationDiagnostics(Vec<PluginWorkerDiagnostics>),
    ToggleFinished {
        plugin_id: String,
        result: Result<bool, String>,
    },
    MarketRefreshed(Result<PluginMarketSnapshot, String>),
    InstallPreviewReady {
        plugin_id_hint: Option<String>,
        result: Result<TwilightPluginInstallPreview, String>,
    },
    InstallCommitted {
        result: Result<String, String>,
    },
    UpdateAllFinished(Result<usize, String>),
    SettingsLoaded {
        plugin_id: String,
        plugin_name: String,
        panel_commands: Vec<PluginSettingsPanelCommand>,
        command: Option<String>,
        result: Result<(Vec<PluginSettingField>, Map<String, Value>), String>,
    },
    SettingsSaved {
        plugin_id: String,
        result: Result<Map<String, Value>, String>,
    },
    SettingsCommandFinished {
        plugin_id: String,
        command: String,
        result: Result<Value, String>,
    },
    LogsLoaded {
        plugin_id: String,
        plugin_name: String,
        result: Result<(PathBuf, String), String>,
    },
    LogsCleared {
        plugin_id: String,
        result: Result<(), String>,
    },
    UninstallFinished {
        plugin_id: String,
        result: Result<(), String>,
    },
    ExperienceOpened {
        plugin_id: String,
        plugin_name: String,
        result: Result<OpenedPluginExperience, String>,
    },
    StartupExperienceOpened {
        generation:u64,
        plugin_id:String,
        result:Result<OpenedPluginExperience,String>,
    },
    ExperienceActionFinished {
        plugin_id: String,
        experience_id: String,
        result: Result<(Value, Option<Value>), String>,
    },
    ExtensionPageRefreshed {
        plugin_id: String,
        result: Result<Value, String>,
    },
    ConsoleCommandFinished {
        plugin_id: String,
        command: String,
        result: Result<Value, String>,
    },
    BrowsePathSelected {
        kind: String,
        path: Option<String>,
    },
    OpenSidebarPluginPage {
        plugin_id: String,
        contribution_id:String,
        restore_page: String,
    },
    InvokeTitleBarPluginButton {
        plugin_id: String,
        button_id: String,
        restore_page: String,
    },
    TitleBarCommandFinished {
        plugin_id: String,
        button_id: String,
        command: String,
        result: Result<Value, String>,
        open_experience: bool,
    },
    SyncRhineArchive,
    RhineMetadataFinished {
        kind: RhineMetadataQueryKind,
        result: Result<RhineMetadataQueryResult, String>,
    },
}

#[derive(Default)]
pub(crate) struct DomainState {
    command_entries:BTreeMap<String,TwilightUiContribution>,
    pub(super) startup:Option<twilight_core::settings::StartupExperienceSelection>,
    pub(super) navigation_generation:u64,
    pub(super) wallpaper:Option<super::wallpaper_movie::Player>,
    hydrated: bool,
    hydrating: bool,
    rhine_synced_track_id: Option<String>,
    rhine_synced_once: bool,
    rhine_last_playing: Option<bool>,
    pending_install_preview: Option<TwilightPluginInstallPreview>,
    last_sidebar_plugin_page: Option<String>,
    last_non_plugin_page: Option<String>,
    last_runtime_revision: u64,
    last_revision_poll: Option<std::time::Instant>,
    isolation_diagnostics: Vec<PluginWorkerDiagnostics>,
    surfaced_crash_counts: BTreeMap<String, u32>,
}

fn now_hms() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

fn push_console_entry(console: &mut ExperienceConsoleState, level: &str, source: &str, msg: String) {
    console.entries.push(ExperienceConsoleEntry {
        timestamp: now_hms(),
        level: level.to_string(),
        source: source.to_string(),
        message: redact_sensitive_text(&msg),
    });
    if console.entries.len() > 200 {
        let drop_n = console.entries.len() - 200;
        console.entries.drain(0..drop_n);
    }
}

pub(super) fn record_command_route_error(owner:&str,command:&str,detail:String){
    let mut overlays=PLUGIN_OVERLAY_STORE.write();
    push_console_entry(&mut overlays.console,"error",owner,format!("{command}: {detail}"));
}
fn format_plugin_status(status: TwilightPluginStatus) -> String {
    match status {
        TwilightPluginStatus::Enabled => "active".into(),
        TwilightPluginStatus::Installed => "loaded".into(),
        TwilightPluginStatus::Disabled => "disabled".into(),
        TwilightPluginStatus::Invalid => "incompatible".into(),
        TwilightPluginStatus::Failed => "failed".into(),
    }
}

fn plugin_type_label(t: TwilightPluginType) -> &'static str {
    match t {
        TwilightPluginType::Provider => "provider",
        TwilightPluginType::Tool => "tool",
        TwilightPluginType::Ui => "ui",
        TwilightPluginType::Theme => "theme",
        TwilightPluginType::Dsp => "dsp",
        TwilightPluginType::Decoder => "decoder",
    }
}

fn format_install_state(state: Option<TwilightPluginIndexInstallState>) -> String {
    match state {
        Some(TwilightPluginIndexInstallState::Installed) => "installed".into(),
        Some(TwilightPluginIndexInstallState::UpdateAvailable) => "update-available".into(),
        Some(TwilightPluginIndexInstallState::Incompatible) => "incompatible".into(),
        Some(TwilightPluginIndexInstallState::BuiltInBlocked) => "built-in-blocked".into(),
        _ => "not-installed".into(),
    }
}

fn format_signature_status(status: TwilightPluginSignatureStatus) -> String {
    match status {
        TwilightPluginSignatureStatus::Valid => "valid".into(),
        TwilightPluginSignatureStatus::Missing => "missing".into(),
        TwilightPluginSignatureStatus::Malformed => "malformed".into(),
        TwilightPluginSignatureStatus::Unsupported => "unsupported".into(),
        TwilightPluginSignatureStatus::UnknownKey => "unknown-key".into(),
        TwilightPluginSignatureStatus::RevokedKey => "revoked-key".into(),
        TwilightPluginSignatureStatus::KeyNotYetValid => "key-not-yet-valid".into(),
        TwilightPluginSignatureStatus::KeyExpired => "key-expired".into(),
        TwilightPluginSignatureStatus::InvalidKey => "invalid-key".into(),
        TwilightPluginSignatureStatus::Invalid => "invalid".into(),
        TwilightPluginSignatureStatus::TrustStoreError => "trust-store-error".into(),
    }
}

fn map_trust_tone(entry: &TwilightPluginIndexEntry) -> PluginTrustTone {
    match entry.verification.level {
        TwilightPluginVerificationLevel::Official => PluginTrustTone::Verified,
        TwilightPluginVerificationLevel::PublisherSigned => PluginTrustTone::Pinned,
        TwilightPluginVerificationLevel::IndexDeclared => PluginTrustTone::Community,
        TwilightPluginVerificationLevel::Unverified => PluginTrustTone::Unverified,
    }
}

fn build_installed_item(info: &PluginDetailedInfo) -> (InstalledPluginItem, PluginCardExtras) {
    let d = &info.descriptor;
    let m = &d.manifest;
    let has_ui_pages = info.ui_contributions.iter().any(|c| {
        matches!(
            c.kind,
            TwilightUiContributionKind::SidebarPage
                | TwilightUiContributionKind::LocalSidebarItem
                | TwilightUiContributionKind::TitleBarButton
        )
    });
    let has_settings_panels = info
        .ui_contributions
        .iter()
        .any(|c| c.kind == TwilightUiContributionKind::SettingsPanel);
    let has_experiences = !info.experiences.is_empty()
        || m.id == "com.twilightecho.experience.rhine-lab"
        || m.id == "rhine-archive-ui";

    let item = InstalledPluginItem {
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        author: if m.author.trim().is_empty() {
            "Twilight Echo".into()
        } else {
            m.author.clone()
        },
        description: m.description.clone(),
        types: m
            .plugin_type
            .iter()
            .map(|&t| plugin_type_label(t).to_string())
            .collect(),
        built_in: d.built_in,
        enabled: d.enabled,
        status: format_plugin_status(d.status),
        has_settings: !info.settings_schema.is_empty() || has_settings_panels,
        has_experiences,
        error: d.error.clone(),
    };
    let extras = PluginCardExtras {
        compatibility_badge: info.compatibility_badge.clone(),
        compatibility_note: info.compatibility_note.clone(),
        has_ui_pages,
        experience_names: info.experiences.iter().map(|e| e.name.clone()).collect(),
        log_path: Some(d.paths.log_path.to_string_lossy().into_owned()),
    };
    (item, extras)
}

fn build_market_item(entry: &TwilightPluginIndexEntry) -> MarketPluginItem {
    let m = &entry.manifest;
    MarketPluginItem {
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        author: if m.author.trim().is_empty() {
            "Community".into()
        } else {
            m.author.clone()
        },
        description: m.description.clone(),
        types: m
            .plugin_type
            .iter()
            .map(|&t| plugin_type_label(t).to_string())
            .collect(),
        tags: entry.tags.clone().unwrap_or_default(),
        repository: m.repository.clone(),
        install_state: format_install_state(entry.install_state),
        signature_status: format_signature_status(entry.verification.signature_status),
        key_fingerprint_sha256: entry.verification.key_fingerprint_sha256.clone(),
        trust_tone: map_trust_tone(entry),
        permissions: m
            .permissions
            .iter()
            .map(|p| p.as_str().to_string())
            .collect(),
    }
}

fn build_index_banner(status: &TwilightPluginIndexStatus) -> PluginIndexStatusBanner {
    let source_label = match (status.source_kind, status.loaded_from) {
        (_, TwilightPluginIndexLoadedFrom::Bundled) => "内置官方索引".to_string(),
        (TwilightPluginIndexSourceKind::Official, TwilightPluginIndexLoadedFrom::Remote) => {
            "官方在线市场".to_string()
        }
        (TwilightPluginIndexSourceKind::Official, TwilightPluginIndexLoadedFrom::Cache) => {
            "官方市场缓存".to_string()
        }
        (TwilightPluginIndexSourceKind::Github, _) => "GitHub 镜像市场".to_string(),
        (TwilightPluginIndexSourceKind::Custom, TwilightPluginIndexLoadedFrom::Remote) => {
            "自定义在线市场".to_string()
        }
        _ => "插件市场缓存".to_string(),
    };
    PluginIndexStatusBanner {
        source_label,
        source_url: status.source_url.clone(),
        last_fetched_at: status.last_fetched_at.clone(),
        expires_at: status.expires_at.clone(),
        stale: status.stale,
        expired: status.expired,
        origin_verified: status.origin_verified,
        error: status.error.clone().or_else(|| status.trust_store_error.clone()),
    }
}

fn parse_command_form(raw:&Value)->Option<twilight_shell::hub_pages::PluginCommandForm> {
    let submit=raw["submitCommand"].as_str()?.to_owned();if submit.is_empty(){return None}
    let mut groups=BTreeMap::new();let mut required=Vec::new();
    let mut fields=Vec::new();let mut values=BTreeMap::new();let mut actions=BTreeMap::new();
    for row in raw["fields"].as_array()?.iter().take(100){
        let key=row["key"].as_str()?.to_owned();let kind=match row["type"].as_str()?{"button"=>"button","select"=>"select","toggle"|"boolean"=>"boolean","range"|"number"=>"number","text"|"string"|"textarea"|"color"|"url"=>"string","password"|"secret"=>"secret",_=>return None};
        let v=row.get("value").cloned().unwrap_or(Value::Null);
        let v=match kind{"boolean"=>Value::Bool(v.as_bool().unwrap_or(v.as_str()==Some("true"))),"number"=>v.as_f64().or_else(||v.as_str()?.parse().ok()).map_or(Value::Null,|n|json!(n)),_=>v};
        if let Some(group)=row["group"].as_str().map(str::trim).filter(|s|!s.is_empty()){groups.insert(key.clone(),group.to_owned());}
        if row["required"].as_bool()==Some(true){required.push(key.clone());}
        if kind=="button" {actions.insert(key.clone(),row["command"].as_str().filter(|s|!s.is_empty()).unwrap_or(&submit).to_owned());}
        else {values.insert(key.clone(),v);}
        let options=row["options"].as_array().into_iter().flatten().filter_map(|o|Some(PluginSettingOptionItem{label:o["label"].as_str()?.into(),value:o["value"].as_str()?.into()})).collect();
        fields.push(PluginSettingFieldItem{key,field_type:kind.into(),title:row["label"].as_str()?.into(),description:row["description"].as_str().map(str::to_owned),placeholder:row["placeholder"].as_str().map(str::to_owned),default_value:None,options,min:row["min"].as_f64(),max:row["max"].as_f64(),step:row["step"].as_f64()});
    }
    Some(twilight_shell::hub_pages::PluginCommandForm{submit,clear:raw["resetCommand"].as_str().map(str::to_owned),notice:raw["notice"].as_str().map(str::to_owned),fields,values,actions,groups,required})
}

fn map_setting_field(field: &PluginSettingField) -> PluginSettingFieldItem {
    let field_type = match field.field_type {
        PluginSettingFieldType::Boolean => "boolean",
        PluginSettingFieldType::Number => "number",
        PluginSettingFieldType::String => "string",
        PluginSettingFieldType::Select => "select",
        PluginSettingFieldType::Secret => "secret",
    };
    PluginSettingFieldItem {
        key: field.key.clone(),
        field_type: field_type.to_string(),
        title: field.title.clone(),
        description: field.description.clone(),
        placeholder: field.placeholder.clone(),
        default_value: field.default_value.clone(),
        options: field
            .options
            .iter()
            .map(|o| PluginSettingOptionItem {
                label: o.label.clone(),
                value: o.value.clone(),
            })
            .collect(),
        min: field.min,
        max: field.max,
        step: field.step,
    }
}

fn map_install_preview_state(p: &TwilightPluginInstallPreview) -> PluginInstallConfirmState {
    PluginInstallConfirmState {
        source_kind: p.source_kind.clone(),
        source_location: p.source_location.clone(),
        plugin_id: p.plugin_id.clone(),
        name: p.name.clone(),
        version: p.version.clone(),
        author: p.author.clone(),
        description: p.description.clone(),
        sha256: p.sha256.clone(),
        signature_status: p.signature_status.clone(),
        publisher: p.publisher.clone(),
        key_fingerprint_sha256: p.key_fingerprint_sha256.clone(),
        official: p.official,
        permissions: p.permissions.clone(),
        risk_warnings: p.risk_warnings.clone(),
        already_installed_version: p.already_installed_version.clone(),
        built_in_blocked: p.built_in_blocked,
        compatibility_note: p.compatibility_note.clone(),
        staged_path: p
            .staged_path
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        busy: false,
        error: None,
    }
}

fn is_non_empty_json_value(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

pub(super) fn redact_json_sensitive_values(val: &Value) -> Value {
    match val {
        Value::String(s) => Value::String(redact_sensitive_text(s)),
        Value::Array(items) => Value::Array(items.iter().map(redact_json_sensitive_values).collect()),
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                if is_sensitive_storage_key(k) && is_non_empty_json_value(v) {
                    out.insert(k.clone(), Value::String("[REDACTED]".into()));
                } else {
                    out.insert(k.clone(), redact_json_sensitive_values(v));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn collect_secret_experience_bind_keys(node: &Value, out: &mut BTreeSet<String>) {
    let Some(obj) = node.as_object() else {
        return;
    };
    let kind = obj.get("kind").and_then(Value::as_str).unwrap_or("");
    let is_secret_input = (kind == "textInput" || kind == "text_input")
        && obj.get("secret").and_then(Value::as_bool).unwrap_or(false);
    if is_secret_input
        && let Some(bk) = obj
            .get("bindKey")
            .or_else(|| obj.get("bind_key"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        out.insert(bk.to_string());
    }
    if let Some(children) = obj.get("children").and_then(Value::as_array) {
        for c in children {
            collect_secret_experience_bind_keys(c, out);
        }
    }
    if let Some(child) = obj.get("child") {
        collect_secret_experience_bind_keys(child, out);
    }
    if let Some(tmpl) = obj.get("itemTemplate").or_else(|| obj.get("item_template")) {
        collect_secret_experience_bind_keys(tmpl, out);
    }
    if let Some(tabs) = obj.get("tabs").and_then(Value::as_array) {
        for tab in tabs {
            if let Some(content) = tab.get("content") {
                collect_secret_experience_bind_keys(content, out);
            }
        }
    }
}

fn redact_state_path(state_obj: &mut Map<String, Value>, path: &str) {
    if let Some(v) = state_obj.get_mut(path)
        && is_non_empty_json_value(v)
    {
        *v = Value::String("[REDACTED]".into());
        return;
    }
    let parts: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 1 {
        return;
    }
    let mut current: Option<&mut Value> = state_obj.get_mut(parts[0]);
    for seg in &parts[1..parts.len() - 1] {
        current = current.and_then(|v| v.as_object_mut()?.get_mut(*seg));
    }
    if let Some(target_obj) = current.and_then(Value::as_object_mut)
        && let Some(leaf) = target_obj.get_mut(*parts.last().unwrap())
        && is_non_empty_json_value(leaf)
    {
        *leaf = Value::String("[REDACTED]".into());
    }
}

fn sanitize_experience_schema_for_audit(schema_json: &mut Value) {
    let mut secret_keys = BTreeSet::new();
    if let Some(root) = schema_json.get("root") {
        collect_secret_experience_bind_keys(root, &mut secret_keys);
    }
    if let Some(state_val) = schema_json.get_mut("state") {
        *state_val = redact_json_sensitive_values(state_val);
        if let Some(state_obj) = state_val.as_object_mut() {
            for bk in &secret_keys {
                redact_state_path(state_obj, bk);
            }
        }
    }
}

fn sanitize_modal_for_audit(modal: &PluginModalState) -> PluginModalState {
    match modal.clone() {
        PluginModalState::Settings(mut st) => {
            let sanitize_fields=|fields:&[PluginSettingFieldItem], values:&mut BTreeMap<String,Value>|{
            let secret_fields: BTreeSet<String> = fields
                .iter()
                .filter(|f| f.field_type == "secret")
                .map(|f| f.key.clone())
                .collect();
            for (k, v) in values.iter_mut() {
                if (secret_fields.contains(k) || is_sensitive_storage_key(k))
                    && is_non_empty_json_value(v)
                {
                    *v = Value::String("[REDACTED]".into());
                } else {
                    *v = redact_json_sensitive_values(v);
                }
            }
            };
            sanitize_fields(&st.fields,&mut st.values);
            if let Some(form)=&mut st.form{
                sanitize_fields(&form.fields,&mut form.values);
                form.notice=form.notice.as_deref().map(redact_sensitive_text);
            }
            st.notice = st.notice.as_deref().map(redact_sensitive_text);
            st.error = st.error.as_deref().map(redact_sensitive_text);
            PluginModalState::Settings(st)
        }
        PluginModalState::Logs(mut st) => {
            st.content = redact_sensitive_text(&st.content);
            st.notice = st.notice.as_deref().map(redact_sensitive_text);
            st.error = st.error.as_deref().map(redact_sensitive_text);
            PluginModalState::Logs(st)
        }
        PluginModalState::InstallConfirm(mut st) => {
            st.error = st.error.as_deref().map(redact_sensitive_text);
            PluginModalState::InstallConfirm(st)
        }
        PluginModalState::Uninstall(mut st) => {
            st.error = st.error.as_deref().map(redact_sensitive_text);
            PluginModalState::Uninstall(st)
        }
        PluginModalState::PathPrompt(mut st) => {
            st.error = st.error.as_deref().map(redact_sensitive_text);
            PluginModalState::PathPrompt(st)
        }
    }
}

fn sanitize_experience_for_audit(exp: &ActivePluginExperienceState) -> ActivePluginExperienceState {
    match exp.clone() {
        ActivePluginExperienceState::Declarative {
            plugin_id,
            plugin_name,
            experience_id,
            title,
            mut schema_json,
            last_result,
            error,
        } => {
            sanitize_experience_schema_for_audit(&mut schema_json);
            ActivePluginExperienceState::Declarative {
                plugin_id,
                plugin_name,
                experience_id,
                title,
                schema_json,
                last_result: last_result.as_deref().map(redact_sensitive_text),
                error: error.as_deref().map(redact_sensitive_text),
            }
        }
        ActivePluginExperienceState::ExtensionPage {
            plugin_id,
            plugin_name,
            contribution_id,
            title,
            description,
            command,
            output_text,
            error,
        } => {
            let safe_output = serde_json::from_str::<Value>(&output_text)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&redact_json_sensitive_values(&v)).ok())
                .unwrap_or_else(|| redact_sensitive_text(&output_text));
            ActivePluginExperienceState::ExtensionPage {
                plugin_id,
                plugin_name,
                contribution_id,
                title,
                description,
                command,
                output_text: safe_output,
                error: error.as_deref().map(redact_sensitive_text),
            }
        }
        other @ ActivePluginExperienceState::HtmlBridge { .. } => other,
    }
}

fn sanitize_console_for_audit(console: &ExperienceConsoleState) -> ExperienceConsoleState {
    let mut cloned = console.clone();
    cloned.command_input = redact_sensitive_text(&cloned.command_input);
    for entry in &mut cloned.entries {
        entry.message = redact_sensitive_text(&entry.message);
    }
    cloned
}

fn sanitize_isolation_diagnostics(diags: &[PluginWorkerDiagnostics]) -> Vec<Value> {
    diags
        .iter()
        .map(|d| {
            json!({
                "pluginId": d.plugin_id,
                "isolationMode": d.isolation_mode,
                "healthState": d.health_state,
                "pid": d.pid,
                "alive": d.alive,
                "crashCount": d.crash_count,
                "restartCount": d.restart_count,
                "lastExitCode": d.last_exit_code,
                "lastError": d.last_error.as_deref().map(redact_sensitive_text),
                "lastCrashedAt": d.last_crashed_at,
                "peakMemoryBytes": d.peak_memory_bytes,
                "memoryLimitBytes": d.memory_limit_bytes,
                "circuitOpen": d.circuit_open,
                "circuitRemainingMs": d.circuit_remaining_ms,
                "inFlightRpcs": d.in_flight_rpcs,
                "queuedRpcs": d.queued_rpcs,
                "crashLoopTripped": d.crash_loop_tripped,
            })
        })
        .collect()
}

fn format_worker_diag_summary(d: &PluginWorkerDiagnostics) -> String {
    let mem_mb = d
        .peak_memory_bytes
        .map(|b| format!("{:.1} MiB", (b as f64) / (1024.0 * 1024.0)))
        .unwrap_or_else(|| "—".into());
    let pid_str = d
        .pid
        .map(|p| p.to_string())
        .unwrap_or_else(|| "—".into());
    let err_part = d
        .last_error
        .as_deref()
        .map(|e| format!(" | err={}", redact_sensitive_text(e)))
        .unwrap_or_default();
    format!(
        "[{}] mode={} state={:?} pid={} alive={} crashes={} restarts={} peakMem={} circuitOpen={}{}",
        d.plugin_id,
        d.isolation_mode,
        d.health_state,
        pid_str,
        d.alive,
        d.crash_count,
        d.restart_count,
        mem_mb,
        d.circuit_open,
        err_part
    )
}

fn enrich_installed_with_diagnostics(
    item: &mut InstalledPluginItem,
    extras: &mut PluginCardExtras,
    diag: &PluginWorkerDiagnostics,
) {
    if item.error.is_none()
        && let Some(ref err) = diag.last_error
    {
        item.error = Some(redact_sensitive_text(err));
    }
    if diag.crash_loop_tripped {
        item.status = "failed".into();
        let note = "多次崩溃已触发熔断，可在扩展控制台执行 `restart` 恢复";
        extras.compatibility_note = Some(match extras.compatibility_note.take() {
            Some(prev) if !prev.contains(note) => format!("{prev} · {note}"),
            Some(prev) => prev,
            None => note.to_string(),
        });
    } else if diag.health_state == PluginWorkerHealthState::InProcessFallback {
        let note = "独立工作进程未就绪，当前回退至进程内沙箱";
        extras.compatibility_note = Some(match extras.compatibility_note.take() {
            Some(prev) if !prev.contains(note) => format!("{prev} · {note}"),
            Some(prev) => prev,
            None => note.to_string(),
        });
    }
}

fn build_plugins_audit_payload_with_diagnostics(
    plugins: &PluginPageModel,
    overlay: &PluginOverlayState,
    rhine: &RhineLabArchiveModel,
    rhine_console: &ExperienceConsoleState,
    hydrated: bool,
    isolation_diagnostics: &[PluginWorkerDiagnostics],
) -> Value {
    let safe_modal = overlay.active_modal.as_ref().map(sanitize_modal_for_audit);
    let safe_experience = overlay
        .active_experience
        .as_ref()
        .map(sanitize_experience_for_audit);
    let safe_console = sanitize_console_for_audit(&overlay.console);
    let safe_rhine_console = sanitize_console_for_audit(rhine_console);
    let safe_diags = sanitize_isolation_diagnostics(isolation_diagnostics);

    json!({
        "hydrated": hydrated,
        "activeTab": format!("{:?}", plugins.active_tab),
        "devMode": plugins.dev_mode,
        "searchQuery": plugins.search_query,
        "loading": plugins.loading,
        "error": plugins.error.as_deref().map(redact_sensitive_text),
        "warning": plugins.warning.as_deref().map(redact_sensitive_text),
        "notice": overlay.notice.as_deref().map(redact_sensitive_text),
        "busyIds": plugins.busy_ids,
        "installedCount": plugins.installed.len(),
        "installed": plugins.installed,
        "isolationDiagnostics": safe_diags,
        "marketCount": plugins.market.len(),
        "market": plugins.market,
        "visibleMarketLimit": overlay.visible_market_limit,
        "indexStatus": plugins.index_status,
        "activeModalKind": safe_modal.as_ref().map(PluginModalState::modal_kind_label),
        "activeModal": safe_modal,
        "activeExperience": safe_experience,
        "experienceConsole": safe_console,
        "rhineArchive": {
            "albumTitle": rhine.album_title,
            "artist": rhine.artist,
            "tone": rhine.tone,
            "mediaKind": rhine.media_kind,
            "playing": rhine.playing,
            "yawDeg": rhine.yaw_deg,
            "tiltDeg": rhine.tilt_deg,
            "activeTrackId": rhine.active_track_id,
            "trackCount": rhine.tracks.len(),
            "creditCount": rhine.credits.len(),
            "mbStatus": rhine.mb_status,
            "mbReleaseId": rhine.mb_release_id,
            "wikipediaTitle": rhine.wikipedia_title,
            "qqStatus": rhine.qq_status,
            "checkedAt": rhine.checked_at,
            "loading": rhine.loading,
            "notice": rhine.notice.as_deref().map(redact_sensitive_text),
            "error": rhine.error.as_deref().map(redact_sensitive_text),
            "console": safe_rhine_console,
        }
    })
}

#[cfg(test)]
fn build_plugins_audit_payload(
    plugins: &PluginPageModel,
    overlay: &PluginOverlayState,
    rhine: &RhineLabArchiveModel,
    rhine_console: &ExperienceConsoleState,
    hydrated: bool,
) -> Value {
    build_plugins_audit_payload_with_diagnostics(
        plugins,
        overlay,
        rhine,
        rhine_console,
        hydrated,
        &[],
    )
}

fn write_plugins_audit_snapshot_to_path_with_diagnostics(
    base: &Path,
    plugins: &PluginPageModel,
    overlay: &PluginOverlayState,
    rhine: &RhineLabArchiveModel,
    rhine_console: &ExperienceConsoleState,
    hydrated: bool,
    isolation_diagnostics: &[PluginWorkerDiagnostics],
) {
    let out = base.with_extension("plugins.json");
    let tmp = base.with_extension("plugins.tmp");
    let payload = build_plugins_audit_payload_with_diagnostics(
        plugins,
        overlay,
        rhine,
        rhine_console,
        hydrated,
        isolation_diagnostics,
    );
    if let Ok(text) = serde_json::to_string_pretty(&payload) {
        let _ = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &out));
    }
}

#[cfg(test)]
fn write_plugins_audit_snapshot_to_path(
    base: &Path,
    plugins: &PluginPageModel,
    overlay: &PluginOverlayState,
    rhine: &RhineLabArchiveModel,
    rhine_console: &ExperienceConsoleState,
    hydrated: bool,
) {
    let _ = build_plugins_audit_payload(plugins, overlay, rhine, rhine_console, hydrated);
    write_plugins_audit_snapshot_to_path_with_diagnostics(
        base,
        plugins,
        overlay,
        rhine,
        rhine_console,
        hydrated,
        &[],
    );
}

fn write_plugins_audit_snapshot(
    plugins: &PluginPageModel,
    overlay: &PluginOverlayState,
    rhine: &RhineLabArchiveModel,
    rhine_console: &ExperienceConsoleState,
    hydrated: bool,
    isolation_diagnostics: &[PluginWorkerDiagnostics],
) {
    let Some(base) = std::env::var_os("TWILIGHT_GPUI_AUDIT_STATE")
        .filter(|_| std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some())
        .map(PathBuf::from)
    else {
        return;
    };
    write_plugins_audit_snapshot_to_path_with_diagnostics(
        &base,
        plugins,
        overlay,
        rhine,
        rhine_console,
        hydrated,
        isolation_diagnostics,
    );
}

fn execute_rhine_console_command(
    raw: &str,
    model: &mut RhineLabArchiveModel,
    console: &mut ExperienceConsoleState,
) {
    let cmd = raw.trim();
    if cmd.is_empty() {
        return;
    }
    push_console_entry(console, "info", "user", format!("> {cmd}"));
    let lower = cmd.to_ascii_lowercase();
    if lower == "help" {
        push_console_entry(
            console,
            "info",
            "rhine-lab",
            "可用命令: status | tracks | metadata | tone | media vinyl|cd|reel | reset-camera"
                .into(),
        );
    } else if lower == "status" {
        push_console_entry(
            console,
            "info",
            "rhine-lab",
            format!(
                "专辑《{}》- {} | 介质: {} | 模式: {:?} | 播放: {} | Yaw {:.0}° / Tilt {:.0}°",
                model.album_title,
                model.artist,
                model.media_kind.label(),
                model.tone,
                if model.playing { "播放中" } else { "已暂停" },
                model.yaw_deg,
                model.tilt_deg
            ),
        );
    } else if lower == "tracks" {
        let summary = if model.tracks.is_empty() {
            "当前档案室暂无本地曲目".to_string()
        } else {
            model
                .tracks
                .iter()
                .take(8)
                .map(|t| format!("{:02}. {}", t.track_number, t.title))
                .collect::<Vec<_>>()
                .join(" | ")
        };
        push_console_entry(console, "info", "rhine-lab", summary);
    } else if lower == "metadata" {
        push_console_entry(
            console,
            "info",
            "rhine-lab",
            format!(
                "MB: {} ({}) | Wiki: {} | Credits: {}",
                model.mb_status.label(),
                model.mb_release_id.as_deref().unwrap_or("—"),
                model.wikipedia_title.as_deref().unwrap_or("—"),
                model.credits.len()
            ),
        );
    } else if lower == "tone" {
        model.tone = match model.tone {
            RhineTone::Day => RhineTone::Night,
            RhineTone::Night => RhineTone::Day,
        };
        push_console_entry(
            console,
            "info",
            "rhine-lab",
            format!("已切换终端主题为 {:?}", model.tone),
        );
    } else if lower == "reset-camera" {
        model.yaw_deg = -14.0;
        model.tilt_deg = 28.0;
        push_console_entry(console, "info", "rhine-lab", "视角已重置为 (-14°, 28°)".into());
    } else if let Some(arg) = lower.strip_prefix("media ") {
        match arg.trim() {
            "vinyl" | "lp" => {
                model.media_kind = RhineMediaKind::VinylLp;
                push_console_entry(console, "info", "rhine-lab", "介质已切换为 12\" 黑胶 LP".into());
            }
            "cd" | "optical" => {
                model.media_kind = RhineMediaKind::OpticalCd;
                push_console_entry(console, "info", "rhine-lab", "介质已切换为 12cm 激光 CD".into());
            }
            "reel" | "tape" => {
                model.media_kind = RhineMediaKind::MagneticReel;
                push_console_entry(console, "info", "rhine-lab", "介质已切换为开盘母带 Reel".into());
            }
            other => {
                push_console_entry(
                    console,
                    "warn",
                    "rhine-lab",
                    format!("未知介质 `{other}`，支持 vinyl / cd / reel"),
                );
            }
        }
    } else {
        push_console_entry(
            console,
            "warn",
            "rhine-lab",
            format!("未识别命令 `{cmd}`，输入 `help` 查看帮助"),
        );
    }
}

impl TwilightDesktopApp {
    fn sync_plugins_audit(&self) {
        if let Ok(g) = self.shared.lock() {
            let overlay = PLUGIN_OVERLAY_STORE.read();
            let rhine_console = RHINE_CONSOLE_STORE.read();
            write_plugins_audit_snapshot(
                &g.plugins,
                &overlay,
                &g.rhine_archive,
                &rhine_console,
                self.plugins_domain.hydrated,
                &self.plugins_domain.isolation_diagnostics,
            );
        }
    }

    fn spawn_hydrate_plugins(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let eq = self.event_queue.clone();
        self.plugins_domain.hydrating = true;
        self.plugins_domain.last_runtime_revision = rt.plugin_manager().runtime_revision();
        gpui_tokio::Tokio::spawn(cx, async move {
            let detailed = rt.list_installed_plugins_detailed().await;
            let market = rt
                .load_plugin_market_cached_or_bundled()
                .await
                .map_err(|e| e.to_string());
            let dev_mode = rt.app().settings().snapshot().developer_mode;
            let ui_contribs = rt.list_plugin_ui_contributions().await;
            let navigation_catalog=NavigationCatalog::from_registry(&ui_contribs,&rt.plugin_manager().list_registered_providers().await);
            let isolation_diagnostics = rt.plugin_manager().worker_diagnostics(None).await;
            push_event(
                &eq,
                AppEvent::PluginsDomainEvent(Event::PluginsHydrated {
                    detailed,
                    market,
                    dev_mode,
                    ui_contribs,
                    navigation_catalog,
                    isolation_diagnostics,
                }),
            );
        })
        .detach();
    }

    pub(super) fn restart_plugin(&mut self, plugin_id: String, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if let Ok(mut g) = self.shared.lock() {
            g.plugins.busy_ids.insert(plugin_id.clone());
            g.plugins.error = None;
        }
        let eq = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = match rt.plugin_manager().restart_plugin(&plugin_id).await {
                Ok(_) => {
                    let diag = rt
                        .plugin_manager()
                        .worker_diagnostics(Some(&plugin_id))
                        .await
                        .into_iter()
                        .next()
                        .ok_or_else(|| "missing worker diagnostics after restart".to_string());
                    diag
                }
                Err(e) => Err(redact_sensitive_text(&e.to_string())),
            };
            push_event(
                &eq,
                AppEvent::PluginsDomainEvent(Event::RestartFinished { plugin_id, result }),
            );
        })
        .detach();
        self.sync_plugins_audit();
        cx.notify();
    }

    pub(super) fn run_player_extension(&self, plugin_id:String, contribution_id:String, cx:&mut Context<Self>) {
        let Some(rt)=self.runtime.clone() else{return};
        let eq=self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx,async move{
            let result=rt.execute_player_extension(&plugin_id,&contribution_id).await;
            if let Err(error)=result {
                push_event(&eq, AppEvent::PluginsDomainEvent(Event::PlayerExtensionError(error.to_string())));
            }
        }).detach();
    }
    pub(super) fn mount_command_page(&mut self, id:&str, cx:&mut Context<Self>) {
        let desired=self.plugins_domain.command_entries.get(id).cloned();
        let current=self.shared.lock().ok().and_then(|g|g.command_page.clone());
        if current.as_ref().zip(desired.as_ref()).is_some_and(|((key,p),e)|key==id&&p.read(cx).entry==*e) {return}
        if current.is_none() && desired.is_none(){return}
        let sh=&self.shell.read(cx).model;let custom=sh.custom_layout.is_some();let motion=sh.bar_motion_ms;
        let page=desired.zip(self.runtime.clone()).map(|(entry,rt)|(id.to_owned(),cx.new(|ctx|super::plugin_route::Page::new(entry,rt,custom,motion,ctx))));
        if let Ok(mut g)=self.shared.lock(){g.command_page=page;}
    }
    fn sync_shell_plugin_contributions(
        &mut self,
        ui_contribs: &[TwilightUiContribution],
        catalog:NavigationCatalog,
        cx: &mut Context<Self>,
    ) {
        let current=self.shell.read(cx).model.active_page_id.clone();
        let was_command=self.plugins_domain.command_entries.contains_key(&current);
        self.plugins_domain.command_entries=ui_contribs.iter().filter(|c|super::plugin_route::ordinary(c)).cloned().map(|e|(super::plugin_route::route_key(&e),e)).collect();
        if was_command && !self.plugins_domain.command_entries.contains_key(&current) { self.navigate_to_page("local-home",cx); }
        else { self.mount_command_page(&current,cx); }
        let title_buttons: Vec<PluginTitleButton> = ui_contribs
            .iter()
            .filter(|c| c.kind == TwilightUiContributionKind::TitleBarButton)
            .map(|c| PluginTitleButton {
                plugin_id: c.plugin_id.clone(),
                button_id: c.id.clone(),
                title: c.title.clone(),
                active: false,
            })
            .collect();

        let player_buttons = ui_contribs.iter()
            .filter(|c| c.kind == TwilightUiContributionKind::PlayerBarButton)
            .map(|c| twilight_shell::view_model::PlayerExtensionButton {
                plugin_id:c.plugin_id.clone(), contribution_id:c.id.clone(), title:c.title.clone(),
                description:c.description.clone().filter(|s| !s.is_empty()).unwrap_or_else(||"插件操作".into()),
            }).collect();
        let prefs=self.runtime.as_ref().map(|rt|rt.app().settings().snapshot().navigation_pages).unwrap_or_default();
        let pages=crate::navigation_projection::project_catalog(&prefs,&catalog,self.shell.read(cx).model.locale);
        self.dialogs_host.update(cx,|host,cx|{
            let editor=&mut host.model.navigation_editor;
            if editor.catalog!=catalog {
                editor.catalog=catalog;
                cx.notify();
            }
        });
        self.shell.update(cx, |sh, cx| {
            sh.model.plugin_title_buttons = title_buttons;
            sh.model.player_extension_buttons = player_buttons;
            sh.model.pages=pages;
            cx.notify();
        });
    }

    fn sync_rhine_archive_from_runtime(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let playback = rt.app().playback().snapshot();
        let current = playback.window.as_ref().and_then(|w| w.current.as_ref());
        let is_playing = playback.clock.state == PlaybackTransportState::Playing;
        let duration = current
            .and_then(|e| e.track.as_ref())
            .map(|t| t.duration)
            .unwrap_or(0.0);
        let progress_ratio = if duration > 0.1 {
            (playback.clock.position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.25
        };

        let db = rt.app().db();
        let covers = CoverResolver::new(&rt);

        let mut focus_track = current.and_then(|e| e.track.clone());
        if focus_track.is_none()
            && let Some(tid) = current.map(|e| e.track_id.as_str())
        {
            focus_track = get_track_by_id(db, tid).ok().flatten();
        }
        if focus_track.is_none() {
            let q = LibraryQuery {
                direction: SortDirection::Asc,
                ..Default::default()
            };
            if let Ok(snap) = query_window_snapshot(db, &q)
                && let Ok(page) = LibraryPagedReader::default().hydrate_window(db, &snap, 0, 1)
            {
                focus_track = page.items.into_iter().next();
            }
        }

        let Some(trk) = focus_track else {
            if let Ok(mut g) = self.shared.lock() {
                g.rhine_archive.playing = is_playing;
                g.rhine_archive.progress_ratio = progress_ratio;
            }
            self.plugins_domain.rhine_synced_once = true;
            self.plugins_domain.rhine_last_playing = Some(is_playing);
            self.sync_plugins_audit();
            return;
        };

        let album_name = if trk.album.trim().is_empty() {
            trk.title.clone()
        } else {
            trk.album.clone()
        };
        let mut album_tracks = Vec::new();
        let q = LibraryQuery {
            search: Some(album_name.clone()),
            direction: SortDirection::Asc,
            ..Default::default()
        };
        if let Ok(snap) = query_window_snapshot(db, &q)
            && let Ok(page) = LibraryPagedReader::default().hydrate_window(db, &snap, 0, 32)
        {
            album_tracks = page
                .items
                .into_iter()
                .filter(|item| {
                    item.album.eq_ignore_ascii_case(&trk.album)
                        || item.id == trk.id
                })
                .collect();
        }
        if album_tracks.is_empty() {
            album_tracks.push(trk.clone());
        }

        let cover_url = covers.playback_cover(Some(&trk), None, twilight_core::ArtworkSize::Full);
        let rhine_tracks: Vec<RhineArchiveTrack> = album_tracks
            .iter()
            .enumerate()
            .map(|(idx, t)| {
                let fmt = if !t.codec.trim().is_empty() {
                    let sr = t.sample_rate.unwrap_or(44_100) / 1000;
                    let bits = t.bits_per_sample.unwrap_or(16);
                    format!("{} · {sr}k/{bits}b", t.codec.to_ascii_uppercase())
                } else {
                    "PCM".to_string()
                };
                RhineArchiveTrack {
                    id: t.id.clone(),
                    track_number: u32::try_from(t.track_number.unwrap_or((idx + 1) as i64).max(1))
                        .unwrap_or((idx + 1) as u32),
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    duration_sec: t.duration.max(0.0),
                    format_badge: fmt,
                    edition_tags: if t.genre.trim().is_empty() {
                        Vec::new()
                    } else {
                        vec![t.genre.clone()]
                    },
                }
            })
            .collect();

        let exp = twilight_core::exploration::ExplorationService::new(db.clone());
        let mut credits = Vec::new();
        if let Ok(list) = exp.list_track_credits(&trk.id) {
            for c in list {
                credits.push(RhineCreditPerson {
                    name: c.person_name,
                    role: c.role,
                    source: if c.provider.trim().is_empty() {
                        "本地档案".into()
                    } else {
                        c.provider
                    },
                    track_title: Some(trk.title.clone()),
                    url: None,
                });
            }
        }
        if credits.is_empty() && !trk.artist.trim().is_empty() {
            credits.push(RhineCreditPerson {
                name: trk.artist.clone(),
                role: "Primary Artist".into(),
                source: "本地曲库".into(),
                track_title: Some(trk.title.clone()),
                url: None,
            });
        }

        let active_id = current
            .map(|e| e.track_id.clone())
            .unwrap_or_else(|| trk.id.clone());

        if let Ok(mut g) = self.shared.lock() {
            let r = &mut g.rhine_archive;
            let track_changed = r.active_track_id.as_deref() != Some(active_id.as_str());
            r.album_title = album_name;
            r.artist = if trk.artist.trim().is_empty() {
                "未知艺术家".into()
            } else {
                trk.artist.clone()
            };
            r.year = trk.year.and_then(|y| u32::try_from(y).ok()).filter(|&y| y > 0);
            r.cover_url = cover_url;
            r.playing = is_playing;
            r.progress_ratio = progress_ratio;
            r.tracks = rhine_tracks;
            r.active_track_id = Some(active_id.clone());
            if track_changed || r.credits.is_empty() {
                r.credits = credits;
            }
            if !trk.genre.trim().is_empty() && !r.genres.contains(&trk.genre) {
                r.genres.push(trk.genre.clone());
            }
        }

        self.plugins_domain.rhine_synced_track_id = Some(active_id);
        self.plugins_domain.rhine_synced_once = true;
        self.plugins_domain.rhine_last_playing = Some(is_playing);
        self.sync_plugins_audit();
        cx.notify();
    }

    pub(super) fn tick_plugins_domain(&mut self, cx:&App) {
        if self.is_tour_mode || self.runtime.is_none() || !crate::desktop_session::provider_registry_ready(cx) {
            return;
        }
        if !self.plugins_domain.hydrated && !self.plugins_domain.hydrating {
            self.plugins_domain.hydrating = true;
            push_event(
                &self.event_queue,
                AppEvent::PluginsDomainEvent(Event::HydratePlugins),
            );
        } else if self.plugins_domain.hydrated && !self.plugins_domain.hydrating {
            let now = std::time::Instant::now();
            let poll_due = self
                .plugins_domain
                .last_revision_poll
                .is_none_or(|prev| now.duration_since(prev) >= std::time::Duration::from_millis(250));
            if poll_due {
                self.plugins_domain.last_revision_poll = Some(now);
                if let Some(rt) = self.runtime.as_ref() {
                    let rev = rt.plugin_manager().runtime_revision();
                    if rev != self.plugins_domain.last_runtime_revision {
                        self.plugins_domain.last_runtime_revision = rev;
                        self.plugins_domain.hydrating = true;
                        push_event(
                            &self.event_queue,
                            AppEvent::PluginsDomainEvent(Event::HydratePlugins),
                        );
                    }
                }
            }
        }

        let (active_page, active_tool, rhine_playing) = self
            .shared
            .lock()
            .map(|mut g| {
                if g.active_page_id == "rhine-archive"
                    && g.active_tool.is_none()
                    && g.rhine_archive.playing
                {
                    g.rhine_archive.spin_angle_rad =
                        (g.rhine_archive.spin_angle_rad + 0.045) % std::f32::consts::TAU;
                }
                (
                    g.active_page_id.clone(),
                    g.active_tool,
                    g.rhine_archive.playing,
                )
            })
            .unwrap_or_default();

        if active_page.starts_with("plugin-page:") && !self.plugins_domain.hydrated {
            // Do not redirect a restored page before the first contribution list arrives.
        } else if self.plugins_domain.command_entries.contains_key(&active_page) {
            self.plugins_domain.last_non_plugin_page=Some(active_page.clone());
        } else if active_page.starts_with("plugin-page:") || active_page.starts_with("plugin-title-btn:") {
            let restore_page = self
                .plugins_domain
                .last_non_plugin_page
                .clone()
                .unwrap_or_else(|| "local-home".to_string());
            if let Ok(mut g) = self.shared.lock() {
                g.active_page_id = restore_page.clone();
            }
            self.plugins_domain.last_sidebar_plugin_page = None;
            if let Some(rest) = active_page.strip_prefix("plugin-page:")
                && let Some((plugin_id, contrib_id)) = rest.split_once(':')
            {
                push_event(
                    &self.event_queue,
                    AppEvent::PluginsDomainEvent(Event::OpenSidebarPluginPage {
                        contribution_id:contrib_id.to_string(),
                        plugin_id: plugin_id.to_string(),
                        restore_page,
                    }),
                );
            } else if let Some(rest) = active_page.strip_prefix("plugin-title-btn:")
                && let Some((plugin_id, button_id)) = rest.split_once(':')
            {
                push_event(
                    &self.event_queue,
                    AppEvent::PluginsDomainEvent(Event::InvokeTitleBarPluginButton {
                        plugin_id: plugin_id.to_string(),
                        button_id: button_id.to_string(),
                        restore_page,
                    }),
                );
            }
        } else {
            self.plugins_domain.last_non_plugin_page = Some(active_page.clone());
            self.plugins_domain.last_sidebar_plugin_page = None;
        }

        if active_page == "rhine-archive" && active_tool.is_none() {
            let live_state = self.runtime.as_ref().and_then(|rt| {
                let st = rt.app().playback().try_snapshot()?;
                let tid = st
                    .window
                    .as_ref()
                    .and_then(|w| w.current.as_ref())
                    .map(|e| e.track_id.clone());
                let playing = st.clock.state == PlaybackTransportState::Playing;
                Some((tid, playing))
            });
            let needs_sync = !self.plugins_domain.rhine_synced_once
                || live_state.as_ref().is_some_and(|(tid, playing)| {
                    self.plugins_domain.rhine_synced_track_id != *tid
                        || self.plugins_domain.rhine_last_playing != Some(*playing)
                        || rhine_playing != *playing
                });
            if needs_sync {
                self.plugins_domain.rhine_synced_once = true;
                push_event(
                    &self.event_queue,
                    AppEvent::PluginsDomainEvent(Event::SyncRhineArchive),
                );
            }
        }
    }

    pub(super) fn handle_plugins_domain_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::PlayerExtensionError(error) => {
                self.report_error(error, cx);
            }
            Event::HydratePlugins => {
                self.spawn_hydrate_plugins(cx);
            }
            Event::PluginsHydrated {
                detailed,
                market,
                dev_mode,
                ui_contribs,
                navigation_catalog,
                isolation_diagnostics,
            } => {
                self.plugins_domain.hydrating = false;
                self.plugins_domain.hydrated = true;
                self.plugins_domain.isolation_diagnostics = isolation_diagnostics.clone();
                // HTML sessions share the enabled lifecycle with the native adapters.
                for mount in twilight_shell::html_experience::mounted() {
                    if !detailed.iter().any(|p|p.descriptor.enabled && p.descriptor.manifest.id==mount.plugin_id) {
                        mount.exited.set(true);
                    }
                }
                let inactive_html=matches!(&PLUGIN_OVERLAY_STORE.read().active_experience,
                    Some(ActivePluginExperienceState::HtmlBridge{plugin_id,..}) if !detailed.iter().any(|p|p.descriptor.enabled&&p.descriptor.manifest.id==*plugin_id));
                if inactive_html {PLUGIN_OVERLAY_STORE.write().active_experience=None;}

                let diag_map: BTreeMap<&str, &PluginWorkerDiagnostics> = isolation_diagnostics
                    .iter()
                    .map(|d| (d.plugin_id.as_str(), d))
                    .collect();

                // A disabled/uninstalled extension must not leave cached, private chat
                // content on screen. A paint-only shell refresh must preserve the panel.
                if self.dialogs_host.read(cx).model.experience_flyout_open
                    && self.dialogs_host.read(cx).model.experience_flyout.plugin_id == echo_panel::ID
                    && !detailed.iter().any(|p| p.descriptor.enabled && p.descriptor.manifest.id == echo_panel::ID) {
                    self.close_experience_flyout(cx);
                }

                if self.sdk_collection.is_some() && !detailed.iter().any(|p|p.descriptor.manifest.id==sdk_collection::ID&&p.descriptor.enabled&&p.descriptor.manifest.version=="1.0.0"){
                    push_event(&self.event_queue,AppEvent::SdkCollection(sdk_collection::Command::Exit));
                }
                let mut installed_items = Vec::with_capacity(detailed.len());
                let mut meta_map = BTreeMap::new();
                for info in &detailed {
                    let (mut item, mut extras) = build_installed_item(info);
                    if let Some(diag) = diag_map.get(item.id.as_str()) {
                        enrich_installed_with_diagnostics(&mut item, &mut extras, diag);
                    }
                    meta_map.insert(item.id.clone(), extras);
                    installed_items.push(item);
                }

                let mut newly_crashed_notices = Vec::new();
                for diag in &isolation_diagnostics {
                    if diag.crash_count > 0 {
                        let prev = self
                            .plugins_domain
                            .surfaced_crash_counts
                            .get(&diag.plugin_id)
                            .copied()
                            .unwrap_or(0);
                        if diag.crash_count > prev {
                            self.plugins_domain
                                .surfaced_crash_counts
                                .insert(diag.plugin_id.clone(), diag.crash_count);
                            newly_crashed_notices.push(diag.clone());
                        }
                    }
                }

                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.installed = installed_items;
                    g.plugins.dev_mode = dev_mode;
                    g.plugins.loading = false;
                    match market {
                        Ok(snap) => {
                            g.plugins.market = snap.entries.iter().map(build_market_item).collect();
                            g.plugins.index_status = Some(build_index_banner(&snap.status));
                            if let Some(err) = snap.status.error {
                                g.plugins.warning = Some(err);
                            }
                        }
                        Err(err) => {
                            g.plugins.warning = Some(format!("插件市场索引加载回退：{err}"));
                        }
                    }
                }
                {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    ov.plugin_meta = meta_map;
                    for diag in newly_crashed_notices {
                        let safe_err = diag
                            .last_error
                            .as_deref()
                            .map(redact_sensitive_text)
                            .unwrap_or_else(|| "未知工作进程异常".into());
                        let notice = if diag.crash_loop_tripped {
                            format!(
                                "扩展 `{}` 连续崩溃（{} 次）已触发保护性熔断：{safe_err}",
                                diag.plugin_id, diag.crash_count
                            )
                        } else {
                            format!(
                                "扩展 `{}` 沙箱工作进程异常退出（第 {} 次）：{safe_err}",
                                diag.plugin_id, diag.crash_count
                            )
                        };
                        ov.notice = Some(notice.clone());
                        push_console_entry(&mut ov.console, "error", &diag.plugin_id, notice);
                    }
                }
                self.sync_shell_plugin_contributions(&ui_contribs, navigation_catalog, cx);
                if let Some(selection)=self.plugins_domain.startup.take() {
                    let generation=self.plugins_domain.navigation_generation;
                    if let Some(rt)=self.runtime.clone() {
                        let q=self.event_queue.clone();
                        gpui_tokio::Tokio::spawn(cx,async move {
                            let result=rt.open_plugin_experience_selected(&selection.plugin_id,Some(&selection.experience_id)).await.map_err(|e|e.to_string());
                            push_event(&q,AppEvent::PluginsDomainEvent(Event::StartupExperienceOpened{generation,plugin_id:selection.plugin_id,result}));
                        }).detach();
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::RestartPlugin(plugin_id) => {
                self.restart_plugin(plugin_id, cx);
            }
            Event::RestartFinished { plugin_id, result } => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.busy_ids.remove(&plugin_id);
                    match &result {
                        Ok(_) => g.plugins.error = None,
                        Err(err) => {
                            g.plugins.error = Some(redact_sensitive_text(&format!(
                                "重启扩展 `{plugin_id}` 失败：{err}"
                            )));
                        }
                    }
                }
                {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    match result {
                        Ok(diag) => {
                            let summary = format_worker_diag_summary(&diag);
                            ov.notice = Some(format!("已重启扩展 `{plugin_id}` 隔离工作进程"));
                            push_console_entry(&mut ov.console, "info", &plugin_id, summary);
                        }
                        Err(err) => {
                            let safe_err = redact_sensitive_text(&err);
                            ov.notice = None;
                            push_console_entry(
                                &mut ov.console,
                                "error",
                                &plugin_id,
                                format!("重启失败：{safe_err}"),
                            );
                        }
                    }
                }
                self.spawn_hydrate_plugins(cx);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::RefreshIsolationDiagnostics(diags) => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                if diags.is_empty() {
                    push_console_entry(
                        &mut ov.console,
                        "info",
                        "host",
                        "暂无已记录的插件隔离诊断信息。".into(),
                    );
                } else {
                    for d in &diags {
                        push_console_entry(
                            &mut ov.console,
                            "info",
                            "isolation",
                            format_worker_diag_summary(d),
                        );
                    }
                }
                drop(ov);
                self.plugins_domain.isolation_diagnostics = diags;
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::ToggleFinished { plugin_id, result } => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.busy_ids.remove(&plugin_id);
                    match result {
                        Ok(enabled) => {
                            g.plugins.error = None;
                            PLUGIN_OVERLAY_STORE.write().notice = Some(if enabled {
                                format!("已启用扩展 `{plugin_id}`")
                            } else {
                                format!("已停用扩展 `{plugin_id}`（已执行 deactivate 并保存状态）")
                            });
                        }
                        Err(err) => {
                            PLUGIN_OVERLAY_STORE.write().notice = None;
                            g.plugins.error = Some(redact_sensitive_text(&format!(
                                "切换扩展 `{plugin_id}` 失败：{err}"
                            )));
                        }
                    }
                }
                self.spawn_hydrate_plugins(cx);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::MarketRefreshed(result) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.loading = false;
                    match result {
                        Ok(snap) => {
                            g.plugins.error = None;
                            g.plugins.warning = snap.status.error.clone();
                            g.plugins.market = snap.entries.iter().map(build_market_item).collect();
                            g.plugins.index_status = Some(build_index_banner(&snap.status));
                            PLUGIN_OVERLAY_STORE.write().notice = Some(format!(
                                "已刷新插件市场（共 {} 项）",
                                g.plugins.market.len()
                            ));
                        }
                        Err(err) => {
                            PLUGIN_OVERLAY_STORE.write().notice = None;
                            g.plugins.error = Some(redact_sensitive_text(&format!(
                                "刷新插件市场失败：{err}"
                            )));
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::InstallPreviewReady {
                plugin_id_hint,
                result,
            } => {
                if let Some(pid) = plugin_id_hint
                    && let Ok(mut g) = self.shared.lock()
                {
                    g.plugins.busy_ids.remove(&pid);
                }
                match result {
                    Ok(preview) => {
                        let modal_state = map_install_preview_state(&preview);
                        self.plugins_domain.pending_install_preview = Some(preview);
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = None;
                        }
                        PLUGIN_OVERLAY_STORE.write().active_modal =
                            Some(PluginModalState::InstallConfirm(modal_state));
                    }
                    Err(err) => {
                        let safe_err = redact_sensitive_text(&err);
                        let mut ov = PLUGIN_OVERLAY_STORE.write();
                        ov.notice = None;
                        if let Some(PluginModalState::PathPrompt(ref mut p)) = ov.active_modal {
                            p.busy = false;
                            p.error = Some(safe_err.clone());
                        }
                        drop(ov);
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = Some(format!("安装包校验失败：{safe_err}"));
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::InstallCommitted { result } => {
                self.plugins_domain.pending_install_preview = None;
                match result {
                    Ok(msg) => {
                        let mut ov = PLUGIN_OVERLAY_STORE.write();
                        ov.active_modal = None;
                        ov.notice = Some(msg);
                        drop(ov);
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = None;
                        }
                        self.spawn_hydrate_plugins(cx);
                    }
                    Err(err) => {
                        let safe_err = redact_sensitive_text(&err);
                        let mut ov = PLUGIN_OVERLAY_STORE.write();
                        ov.notice = None;
                        if let Some(PluginModalState::InstallConfirm(ref mut m)) = ov.active_modal {
                            m.busy = false;
                            m.error = Some(safe_err.clone());
                        }
                        drop(ov);
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = Some(format!("安装扩展失败：{safe_err}"));
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::UpdateAllFinished(result) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.loading = false;
                    match result {
                        Ok(count) => {
                            g.plugins.error = None;
                            PLUGIN_OVERLAY_STORE.write().notice =
                                Some(format!("已完成批量更新（更新 {count} 个扩展）"));
                        }
                        Err(err) => {
                            PLUGIN_OVERLAY_STORE.write().notice = None;
                            g.plugins.error = Some(redact_sensitive_text(&format!(
                                "全部更新失败：{err}"
                            )));
                        }
                    }
                }
                self.spawn_hydrate_plugins(cx);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::SettingsLoaded {
                plugin_id,
                plugin_name,
                panel_commands,command,
                result,
            } => {
                match result {
                    Ok((schema, values_map)) => {
                        let fields = schema.iter().map(map_setting_field).collect();
                        let values: BTreeMap<String, Value> = values_map.into_iter().collect();
                        PLUGIN_OVERLAY_STORE.write().active_modal =
                            Some(PluginModalState::Settings(PluginSettingsModalState {
                                form:None,
                                plugin_id:plugin_id.clone(),
                                plugin_name,
                                fields,
                                values,
                                panel_commands,
                                saving: false,
                                notice: None,
                                error: None,
                            }));
                        if let Some(command)=command{self.handle_plugin_action(PluginAction::RunSettingsPanelCommand{plugin_id,command},cx);}
                    }
                    Err(err) => {
                        PLUGIN_OVERLAY_STORE.write().notice = None;
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = Some(redact_sensitive_text(&format!(
                                "加载扩展设置失败：{err}"
                            )));
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::SettingsSaved { plugin_id, result } => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                if let Some(PluginModalState::Settings(ref mut m)) = ov.active_modal
                    && m.plugin_id == plugin_id
                {
                    m.saving = false;
                    match result {
                        Ok(saved) => {
                            m.values = saved.into_iter().collect();
                            m.error = None;
                            m.notice = Some("设置已保存并加密存储敏感字段".into());
                        }
                        Err(err) => {
                            m.error = Some(format!("保存设置失败：{err}"));
                        }
                    }
                }
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::SettingsCommandFinished {
                plugin_id,
                command,
                result,
            } => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                if let Some(PluginModalState::Settings(ref mut m)) = ov.active_modal
                    && m.plugin_id == plugin_id
                {
                    m.saving = false;
                    match result {
                        Ok(val) => {
                            m.error=None;
                            let form=val.get("form").unwrap_or(&val);
                            if form["kind"]=="settings-form" {
                                match parse_command_form(form){
                                    Some(f)=>{m.form=Some(f);m.notice=val["message"].as_str().map(str::to_owned);}
                                    None=>m.error=Some("插件返回了不支持的表单".into()),
                                }
                            }else {m.notice=val.as_str().or_else(||val["message"].as_str()).map(redact_sensitive_text).or_else(||Some("操作已完成".into()));}

                        }
                        Err(err) => {
                            m.notice = None;
                            m.error = Some(redact_sensitive_text(&format!(
                                "命令 `{command}` 执行失败：{err}"
                            )));
                        }
                    }
                }
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::LogsLoaded {
                plugin_id,
                plugin_name,
                result,
            } => {
                match result {
                    Ok((path, content)) => {
                        PLUGIN_OVERLAY_STORE.write().active_modal =
                            Some(PluginModalState::Logs(PluginLogsModalState {
                                plugin_id,
                                plugin_name,
                                log_path: path.to_string_lossy().into_owned(),
                                content,
                                loading: false,
                                notice: None,
                                error: None,
                            }));
                    }
                    Err(err) => {
                        PLUGIN_OVERLAY_STORE.write().notice = None;
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = Some(redact_sensitive_text(&format!(
                                "读取扩展日志失败：{err}"
                            )));
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::LogsCleared { plugin_id, result } => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                if let Some(PluginModalState::Logs(ref mut m)) = ov.active_modal
                    && m.plugin_id == plugin_id
                {
                    m.loading = false;
                    match result {
                        Ok(()) => {
                            m.content.clear();
                            m.error = None;
                            m.notice = Some("日志文件已清空".into());
                        }
                        Err(err) => {
                            m.error = Some(format!("清空日志失败：{err}"));
                        }
                    }
                }
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::UninstallFinished { plugin_id, result } => {
                match result {
                    Ok(()) => {
                        let mut ov = PLUGIN_OVERLAY_STORE.write();
                        ov.active_modal = None;
                        ov.notice = Some(format!("已卸载扩展 `{plugin_id}`"));
                        drop(ov);
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = None;
                        }
                        self.spawn_hydrate_plugins(cx);
                    }
                    Err(err) => {
                        let safe_err = redact_sensitive_text(&err);
                        let mut ov = PLUGIN_OVERLAY_STORE.write();
                        ov.notice = None;
                        if let Some(PluginModalState::Uninstall(ref mut m)) = ov.active_modal {
                            m.busy = false;
                            m.error = Some(safe_err.clone());
                        }
                        drop(ov);
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = Some(format!("卸载扩展失败：{safe_err}"));
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::StartupExperienceOpened {generation,plugin_id,result} => {
                if generation!=self.plugins_domain.navigation_generation{return}
                match result {
                    Ok(result)=>self.handle_plugins_domain_event(Event::ExperienceOpened{plugin_name:plugin_id.clone(),plugin_id,result:Ok(result)},cx),
                    Err(_)=>self.report_error("所选完整界面未启用或已移除，已使用 Twilight Echo 默认界面。".into(),cx),
                }
            }
            Event::ExperienceOpened {
                plugin_id,
                plugin_name,
                result,
            } => {
                if result.is_ok() {PLUGIN_OVERLAY_STORE.write().active_experience=None;}
                match result {
                    Ok(OpenedPluginExperience::RhineLab { .. }) => {
                        self.open_native_rhine(cx);
                        return;
                    }
                    Ok(OpenedPluginExperience::Declarative {
                        plugin_id,
                        experience_id,
                        title,
                        schema,
                    }) => {
                        if echo_panel::accepts(&plugin_id,&experience_id,schema.state.get("nativePanel").unwrap_or(&serde_json::Value::Null)) {
                            self.toggle_or_open_experience_flyout(plugin_id,None,Some(experience_id),Some(title),cx);return;
                        }
                        let schema_json = serde_json::to_value(&schema).unwrap_or_default();
                        let mut ov = PLUGIN_OVERLAY_STORE.write();
                        ov.active_experience = Some(ActivePluginExperienceState::Declarative {
                            plugin_id: plugin_id.clone(),
                            plugin_name: plugin_name.clone(),
                            experience_id,
                            title: title.clone(),
                            schema_json,
                            last_result: None,
                            error: None,
                        });
                        ov.console.target_plugin_id = Some(plugin_id);
                        ov.console.target_label = title;
                    }
                    Ok(OpenedPluginExperience::ExtensionPage {
                        plugin_id,
                        contribution,
                        command_output,
                    }) => {
                        let safe_output = redact_json_sensitive_values(&command_output);
                        let output_text = serde_json::to_string_pretty(&safe_output)
                            .unwrap_or_else(|_| redact_sensitive_text(&safe_output.to_string()));
                        let mut ov = PLUGIN_OVERLAY_STORE.write();
                        ov.active_experience = Some(ActivePluginExperienceState::ExtensionPage {
                            plugin_id: plugin_id.clone(),
                            plugin_name,
                            contribution_id: contribution.id,
                            title: contribution.title.clone(),
                            description: contribution.description,
                            command: contribution.command,
                            output_text,
                            error: None,
                        });
                        ov.console.target_plugin_id = Some(plugin_id);
                        ov.console.target_label = contribution.title;
                    }
                    Ok(OpenedPluginExperience::HtmlBridge{native_powerpulse:true,experience_id,name,..})=>{
                        self.set_active_tool(None,cx);self.toggle_or_open_experience_flyout(plugin_id,None,Some(experience_id),Some(name),cx);return;
                    }
                    Ok(OpenedPluginExperience::HtmlBridge { native_sdk_collection:true,data_dir,permissions,.. })=>{
                        if let Some(rt)=self.runtime.clone(){self.close_native_rhine(cx);self.set_active_tool(None,cx);let eq=self.event_queue.clone();self.sdk_collection=Some(cx.new(|cx|sdk_collection::View::new(rt,data_dir,permissions,eq,cx)));self.sdk_focus_pending=true;cx.notify();}
                        return;
                    }
                    Ok(OpenedPluginExperience::HtmlBridge { name, experience_id, entry_path, bridge_version, permissions, launch, .. }) => {
                        if launch != twilight_core::twilight_plugins::experience::ExperienceLaunch::Page {
                            self.toggle_or_open_experience_flyout(plugin_id,None,Some(experience_id),Some(name),cx);
                            return;
                        }
                        self.close_native_rhine(cx);
                        self.sdk_collection=None;
                        self.set_active_tool(None,cx);
                        let mut ov = PLUGIN_OVERLAY_STORE.write();
                        ov.notice = None;
                        ov.active_experience = Some(ActivePluginExperienceState::HtmlBridge {
                            plugin_id,plugin_name,experience_id,title:name,entry_path:entry_path.display().to_string(),bridge_version,permissions,
                        });
                    }
                    Err(err) => {
                        PLUGIN_OVERLAY_STORE.write().notice = None;
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = Some(redact_sensitive_text(&format!(
                                "打开扩展 `{plugin_id}` 体验失败：{err}"
                            )));
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::ExperienceActionFinished {
                plugin_id,
                experience_id,
                result,
            } => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                if let Some(ActivePluginExperienceState::Declarative {
                    plugin_id: ref pid,
                    experience_id: ref eid,
                    ref mut schema_json,
                    ref mut last_result,
                    ref mut error,
                    ..
                }) = ov.active_experience
                    && pid == &plugin_id
                    && eid == &experience_id
                {
                    match result {
                        Ok((val, updated_schema)) => {
                            if let Some(next_schema) = updated_schema {
                                *schema_json = next_schema;
                            }
                            let safe_val = redact_json_sensitive_values(&val);
                            *error = None;
                            *last_result = Some(if safe_val.is_null() {
                                "交互已同步".into()
                            } else {
                                redact_sensitive_text(&safe_val.to_string())
                            });
                            let msg = format!("action result: {safe_val}");
                            push_console_entry(&mut ov.console, "info", &plugin_id, msg);
                        }
                        Err(err) => {
                            let safe_err = redact_sensitive_text(&err);
                            *error = Some(safe_err.clone());
                            push_console_entry(&mut ov.console, "error", &plugin_id, safe_err);
                        }
                    }
                }
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::ExtensionPageRefreshed { plugin_id, result } => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                if let Some(ActivePluginExperienceState::ExtensionPage {
                    plugin_id: ref pid,
                    ref mut output_text,
                    ref mut error,
                    ..
                }) = ov.active_experience
                    && pid == &plugin_id
                {
                    match result {
                        Ok(val) => {
                            let safe_val = redact_json_sensitive_values(&val);
                            *error = None;
                            *output_text = serde_json::to_string_pretty(&safe_val)
                                .unwrap_or_else(|_| redact_sensitive_text(&safe_val.to_string()));
                        }
                        Err(err) => {
                            *error = Some(redact_sensitive_text(&err));
                        }
                    }
                }
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::ConsoleCommandFinished {
                plugin_id,
                command,
                result,
            } => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                match result {
                    Ok(val) => {
                        let safe_val = redact_json_sensitive_values(&val);
                        push_console_entry(
                            &mut ov.console,
                            "info",
                            &plugin_id,
                            format!("{command} => {safe_val}"),
                        );
                    }
                    Err(err) => {
                        push_console_entry(
                            &mut ov.console,
                            "error",
                            &plugin_id,
                            format!("{command} 失败: {err}"),
                        );
                    }
                }
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::BrowsePathSelected { kind, path } => {
                if let Some(selected) = path {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    if let Some(PluginModalState::PathPrompt(ref mut p)) = ov.active_modal
                        && p.kind == kind
                    {
                        p.path_input = selected;
                        p.error = None;
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::OpenSidebarPluginPage {
                plugin_id,contribution_id,
                restore_page,
            } => {
                self.shell.update(cx, |sh, _| {
                    if sh.model.active_page_id.starts_with("plugin-page:")
                        || sh.model.active_page_id.starts_with("plugin-title-btn:")
                    {
                        sh.model.active_page_id = restore_page.clone();
                    }
                });
                self.set_active_tool(Some(TitleBarTool::Plugins), cx);
                self.open_registered_settings(plugin_id,Some(contribution_id),cx);
            }
            Event::InvokeTitleBarPluginButton {
                plugin_id,
                button_id,
                restore_page,
            } => {
                self.shell.update(cx, |sh, _| {
                    if sh.model.active_page_id.starts_with("plugin-page:")
                        || sh.model.active_page_id.starts_with("plugin-title-btn:")
                    {
                        sh.model.active_page_id = restore_page.clone();
                    }
                });
                self.set_active_tool(Some(TitleBarTool::Plugins), cx);
                let Some(rt) = self.runtime.clone() else {
                    self.handle_plugin_action(PluginAction::OpenPluginExperience(plugin_id), cx);
                    return;
                };
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let contribs = rt.list_plugin_ui_contributions().await;
                    let matched = contribs.into_iter().find(|c| {
                        c.plugin_id == plugin_id
                            && c.id == button_id
                            && c.kind == TwilightUiContributionKind::TitleBarButton
                    });
                    let has_experience = plugin_id == "com.twilightecho.experience.rhine-lab"
                        || plugin_id == "rhine-archive-ui"
                        || rt
                            .experience_host()
                            .list_schemas()
                            .iter()
                            .any(|s| s.plugin_id == plugin_id);
                    if let Some(cmd) = matched
                        .and_then(|c| c.command)
                        .filter(|s| !s.trim().is_empty())
                    {
                        let result = rt
                            .invoke_plugin_command(&plugin_id, &cmd, &[])
                            .await
                            .map_err(|e| e.to_string());
                        push_event(
                            &eq,
                            AppEvent::PluginsDomainEvent(Event::TitleBarCommandFinished {
                                plugin_id,
                                button_id,
                                command: cmd,
                                result,
                                open_experience: has_experience,
                            }),
                        );
                    } else {
                        push_event(
                            &eq,
                            AppEvent::Plugin(PluginAction::OpenPluginExperience(plugin_id)),
                        );
                    }
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::TitleBarCommandFinished {
                plugin_id,
                button_id,
                command,
                result,
                open_experience,
            } => {
                match result {
                    Ok(val) => {
                        let safe_val = redact_json_sensitive_values(&val);
                        let summary = redact_sensitive_text(&format!(
                            "顶栏扩展按钮 `{button_id}` 已执行 `{command}`：{safe_val}"
                        ));
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = None;
                        }
                        {
                            let mut ov = PLUGIN_OVERLAY_STORE.write();
                            ov.notice = Some(summary.clone());
                            push_console_entry(&mut ov.console, "info", &plugin_id, summary);
                        }
                        if open_experience {
                            self.handle_plugin_action(
                                PluginAction::OpenPluginExperience(plugin_id),
                                cx,
                            );
                            return;
                        }
                    }
                    Err(err) => {
                        let safe_err = redact_sensitive_text(&format!(
                            "顶栏扩展按钮 `{button_id}` 执行 `{command}` 失败：{err}"
                        ));
                        {
                            let mut ov = PLUGIN_OVERLAY_STORE.write();
                            ov.notice = None;
                            push_console_entry(&mut ov.console, "error", &plugin_id, safe_err.clone());
                        }
                        if let Ok(mut g) = self.shared.lock() {
                            g.plugins.error = Some(safe_err);
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            Event::SyncRhineArchive => {
                self.sync_rhine_archive_from_runtime(cx);
            }
            Event::RhineMetadataFinished { kind, result } => {
                if let Ok(mut g) = self.shared.lock() {
                    let r = &mut g.rhine_archive;
                    r.loading = false;
                    match result {
                        Ok(res) => {
                            r.error = None;
                            r.notice = Some(res.notice.clone());
                            r.checked_at = Some(res.checked_at.clone());
                            if matches!(
                                kind,
                                RhineMetadataQueryKind::MusicBrainz | RhineMetadataQueryKind::All
                            ) {
                                r.mb_status = if res.mb_matched {
                                    RhineMatchStatus::Matched
                                } else {
                                    RhineMatchStatus::NotFound
                                };
                                if res.mb_release_id.is_some() {
                                    r.mb_release_id = res.mb_release_id;
                                }
                                if res.mb_release_group_id.is_some() {
                                    r.mb_release_group_id = res.mb_release_group_id;
                                }
                                if res.mb_source_url.is_some() {
                                    r.mb_source_url = res.mb_source_url;
                                }
                                if res.label_company.is_some() {
                                    r.label_company = res.label_company;
                                }
                                if res.catalog_number.is_some() {
                                    r.catalog_number = res.catalog_number;
                                }
                            }
                            if matches!(
                                kind,
                                RhineMetadataQueryKind::Wikipedia | RhineMetadataQueryKind::All
                            ) {
                                if res.wikidata_qid.is_some() {
                                    r.wikidata_qid = res.wikidata_qid;
                                }
                                if res.wikipedia_title.is_some() {
                                    r.wikipedia_title = res.wikipedia_title;
                                }
                                if res.wikipedia_url.is_some() {
                                    r.wikipedia_url = res.wikipedia_url;
                                }
                                if res.wikipedia_license.is_some() {
                                    r.wikipedia_license = res.wikipedia_license;
                                }
                                if res.description.is_some() {
                                    r.description = res.description;
                                }
                            }
                            if matches!(
                                kind,
                                RhineMetadataQueryKind::QqCredits | RhineMetadataQueryKind::All
                            ) {
                                r.qq_status = if res.qq_matched {
                                    RhineMatchStatus::Matched
                                } else {
                                    RhineMatchStatus::NotFound
                                };
                            }
                            if !res.genres.is_empty() {
                                r.genres = res.genres;
                            }
                            if !res.credits.is_empty() {
                                r.credits = res
                                    .credits
                                    .into_iter()
                                    .map(|c| RhineCreditPerson {
                                        name: c.name,
                                        role: c.role,
                                        source: c.source,
                                        track_title: c.track_title,
                                        url: c.url,
                                    })
                                    .collect();
                            }
                            push_console_entry(
                                &mut RHINE_CONSOLE_STORE.write(),
                                "info",
                                "rhine-metadata",
                                res.notice,
                            );
                        }
                        Err(err) => {
                            r.notice = None;
                            r.error = Some(redact_sensitive_text(&format!(
                                "元数据检索失败：{err}"
                            )));
                            push_console_entry(
                                &mut RHINE_CONSOLE_STORE.write(),
                                "error",
                                "rhine-metadata",
                                err,
                            );
                        }
                    }
                }
                self.sync_plugins_audit();
                cx.notify();
            }
        }
    }

    // A sidebar contribution may name the same declarative form as a settings panel.
    // Only those matched contributions open the form. Other pages retain their experience path.
    fn open_registered_settings(&mut self,plugin_id:String,sidebar_contribution:Option<String>,cx:&mut Context<Self>){
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let plugin_name = self
                    .shared
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.plugins
                            .installed
                            .iter()
                            .find(|p| p.id == plugin_id)
                            .map(|p| p.name.clone())
                    })
                    .unwrap_or_else(|| plugin_id.clone());
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let contribs = rt.list_plugin_ui_contributions().await;
                    let selected=sidebar_contribution.as_ref().and_then(|id|contribs.iter().find(|c|c.plugin_id==plugin_id && &c.id==id && matches!(c.kind,TwilightUiContributionKind::SidebarPage|TwilightUiContributionKind::LocalSidebarItem)).cloned());
                    let command=if sidebar_contribution.is_some() {selected.as_ref().and_then(|c|c.command.clone())}
                    else {let mut auto=contribs.iter().filter(|c|c.plugin_id==plugin_id && c.kind==TwilightUiContributionKind::SettingsPanel && c.auto_load==Some(true));let first=auto.next();if auto.next().is_none(){first.and_then(|p|p.command.clone())}else{None}};
                    let panel_commands: Vec<PluginSettingsPanelCommand> = contribs
                        .into_iter()
                        .filter(|c| {
                            c.plugin_id == plugin_id
                                && c.kind == TwilightUiContributionKind::SettingsPanel
                        })
                        .map(|c| PluginSettingsPanelCommand {
                            id: c.id,
                            title: c.title,
                            description: c.description,
                            open_command:c.command,
                            submit_command:c.submit_command,
                            reset_command: c.reset_command,
                        })
                        .collect();
                    if sidebar_contribution.is_some() && !command.as_ref().is_some_and(|cmd|panel_commands.iter().any(|p|p.open_command.as_ref()==Some(cmd))) {
                        let result=match selected { Some(c)=>rt.open_sidebar_contribution(c).await.map_err(|e|e.to_string()),None=>Err("所选扩展页面已不可用".into()) };
                        push_event(&eq,AppEvent::PluginsDomainEvent(Event::ExperienceOpened{plugin_id,plugin_name,result}));return;
                    }
                    let result = rt
                        .get_plugin_settings_schema_and_values(&plugin_id)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::SettingsLoaded {
                            plugin_id,
                            plugin_name,
                            panel_commands,
                            command,
                            result,
                        }),
                    );
                })
                .detach();
    }

    pub(super) fn handle_plugin_action(&mut self, action: PluginAction, cx: &mut Context<Self>) {
        match action {
            PluginAction::SelectTab(tab) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.active_tab = tab;
                    g.plugins.error = None;
                }
                PLUGIN_OVERLAY_STORE.write().visible_market_limit = DEFAULT_VISIBLE_MARKET_PLUGINS;
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::UpdateSearch(q) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.search_query = q;
                }
                PLUGIN_OVERLAY_STORE.write().visible_market_limit = DEFAULT_VISIBLE_MARKET_PLUGINS;
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::SetCategory(c) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.category_filter = c;
                }
                PLUGIN_OVERLAY_STORE.write().visible_market_limit = DEFAULT_VISIBLE_MARKET_PLUGINS;
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::SetAuthor(a) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.author_filter = a;
                }
                PLUGIN_OVERLAY_STORE.write().visible_market_limit = DEFAULT_VISIBLE_MARKET_PLUGINS;
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::LoadMoreMarket => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                ov.visible_market_limit = ov
                    .visible_market_limit
                    .saturating_add(DEFAULT_VISIBLE_MARKET_PLUGINS);
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::ToggleDevMode(en) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.dev_mode = en;
                }
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().settings().update(|s| s.developer_mode = en);
                }
                PLUGIN_OVERLAY_STORE.write().notice = Some(if en {
                    "已开启开发者模式：支持加载本地未打包开发目录".into()
                } else {
                    "已关闭开发者模式".into()
                });
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::TogglePluginEnabled { plugin_id, enabled } => {
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.busy_ids.insert(plugin_id.clone());
                    if let Some(p) = g.plugins.installed.iter_mut().find(|p| p.id == plugin_id) {
                        p.enabled = enabled;
                        p.status = if enabled {
                            "active".into()
                        } else {
                            "disabled".into()
                        };
                    }
                }
                if let Some(rt) = self.runtime.clone() {
                    let eq = self.event_queue.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let result = rt
                            .set_plugin_enabled_and_sync(&plugin_id, enabled)
                            .await
                            .map(|d| d.enabled)
                            .map_err(|e| e.to_string());
                        push_event(
                            &eq,
                            AppEvent::PluginsDomainEvent(Event::ToggleFinished {
                                plugin_id,
                                result,
                            }),
                        );
                    })
                    .detach();
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::RefreshMarket => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.loading = true;
                    g.plugins.error = None;
                }
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .refresh_plugin_market()
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::MarketRefreshed(result)),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::InstallFromMarket(plugin_id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.busy_ids.insert(plugin_id.clone());
                    g.plugins.error = None;
                }
                let eq = self.event_queue.clone();
                let pid = plugin_id.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .preview_market_install(&pid)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::InstallPreviewReady {
                            plugin_id_hint: Some(pid),
                            result,
                        }),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::UpdateAllPlugins => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Ok(mut g) = self.shared.lock() {
                    g.plugins.loading = true;
                    g.plugins.error = None;
                }
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .update_all_plugins(false)
                        .await
                        .map(|v| v.len())
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::UpdateAllFinished(result)),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::InstallTepPackage => {
                PLUGIN_OVERLAY_STORE.write().active_modal =
                    Some(PluginModalState::PathPrompt(PluginPathPromptState {
                        kind: "tep".into(),
                        path_input: String::new(),
                        busy: false,
                        error: None,
                    }));
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::InstallDevDirectory => {
                let dev_mode = self
                    .shared
                    .lock()
                    .map(|g| g.plugins.dev_mode)
                    .unwrap_or(false);
                PLUGIN_OVERLAY_STORE.write().active_modal =
                    Some(PluginModalState::PathPrompt(PluginPathPromptState {
                        kind: "directory".into(),
                        path_input: String::new(),
                        busy: false,
                        error: (!dev_mode)
                            .then(|| "提示：建议先开启左下角“开发者模式”，确认后仍可校验预览。".into()),
                    }));
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::UpdateInstallPathInput(val) => {
                if let Some(PluginModalState::PathPrompt(ref mut p)) =
                    PLUGIN_OVERLAY_STORE.write().active_modal
                {
                    p.path_input = val;
                    p.error = None;
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::BrowseInstallPathNative(kind) => {
                let is_dir = matches!(kind.as_str(), "directory" | "dev-dir");
                let prompt = if is_dir {
                    "选择包含 plugin.json 的扩展开发目录"
                } else {
                    "选择本地 .tep 扩展安装包"
                };
                let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: !is_dir,
                    directories: is_dir,
                    multiple: false,
                    prompt: Some(prompt.into()),
                });
                let eq = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    let chosen = match rx.await {
                        Ok(Ok(Some(paths))) => paths
                            .into_iter()
                            .next()
                            .map(|p| p.to_string_lossy().into_owned()),
                        _ => None,
                    };
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::BrowsePathSelected {
                            kind,
                            path: chosen,
                        }),
                    );
                })
                .detach();
            }
            PluginAction::SubmitInstallPath { kind, path } => {
                let trimmed = path.trim().trim_matches('"').to_string();
                if trimmed.is_empty() {
                    if let Some(PluginModalState::PathPrompt(ref mut p)) =
                        PLUGIN_OVERLAY_STORE.write().active_modal
                    {
                        p.error = Some("请先输入或浏览选择有效路径".into());
                    }
                    self.sync_plugins_audit();
                    cx.notify();
                    return;
                }
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Some(PluginModalState::PathPrompt(ref mut p)) =
                    PLUGIN_OVERLAY_STORE.write().active_modal
                {
                    p.busy = true;
                    p.error = None;
                }
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let pbuf = PathBuf::from(&trimmed);
                    let result = if matches!(kind.as_str(), "directory" | "dev-dir") {
                        rt.preview_dev_dir_install(&pbuf)
                            .await
                            .map_err(|e| e.to_string())
                    } else {
                        rt.preview_tep_install(&pbuf)
                            .await
                            .map_err(|e| e.to_string())
                    };
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::InstallPreviewReady {
                            plugin_id_hint: None,
                            result,
                        }),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::ConfirmInstallPreview => {
                let Some(preview) = self.plugins_domain.pending_install_preview.clone() else {
                    return;
                };
                if preview.built_in_blocked {
                    if let Some(PluginModalState::InstallConfirm(ref mut m)) =
                        PLUGIN_OVERLAY_STORE.write().active_modal
                    {
                        m.error = Some("系统内置扩展不能被覆盖安装".into());
                    }
                    self.sync_plugins_audit();
                    cx.notify();
                    return;
                }
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Some(PluginModalState::InstallConfirm(ref mut m)) =
                    PLUGIN_OVERLAY_STORE.write().active_modal
                {
                    m.busy = true;
                    m.error = None;
                }
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = match preview.source_kind.as_str() {
                        "market" => rt
                            .install_from_market_confirmed(&preview, true)
                            .await
                            .map(|m| format!("已从市场安装并启用 `{}` v{}", m.name, m.version)),
                        "directory" | "dev-dir" => rt
                            .install_dev_directory_confirmed(
                                PathBuf::from(&preview.source_location).as_path(),
                                true,
                            )
                            .await
                            .map(|m| format!("已加载开发扩展 `{}` v{}", m.name, m.version)),
                        _ => rt
                            .install_previewed_tep(&preview,true)
                            .await
                            .map(|m| format!("已安装本地包 `{}` v{}", m.name, m.version)),
                    }
                    .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::InstallCommitted { result: res }),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::ClosePluginModal => {
                if let Some(preview) = self.plugins_domain.pending_install_preview.take()
                    && preview.source_kind == "market"
                    && let Some(staged) = preview.staged_path
                {
                    let _ = std::fs::remove_file(staged);
                }
                PLUGIN_OVERLAY_STORE.write().active_modal = None;
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::OpenPluginSettings(plugin_id) => self.open_registered_settings(plugin_id,None,cx),
            PluginAction::UpdateSettingField { key, value_json } => {
                if let Some(PluginModalState::Settings(ref mut m)) =
                    PLUGIN_OVERLAY_STORE.write().active_modal
                {
                    let parsed = serde_json::from_str::<Value>(&value_json)
                        .unwrap_or(Value::String(value_json));
                    if let Some(f)=&mut m.form{f.values.insert(key,parsed);}else{m.values.insert(key,parsed);}
                    m.notice = None;
                    m.error = None;
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::SavePluginSettings => {
                let live={let guard=PLUGIN_OVERLAY_STORE.read();if let Some(PluginModalState::Settings(m))=&guard.active_modal {
                    m.form.as_ref().map(|f|(m.plugin_id.clone(),Some(f.submit.clone())))
                }else{None}};
                if let Some((plugin_id,command))=live {
                    if command.is_some() {push_event(&self.event_queue,AppEvent::Plugin(PluginAction::RunSettingsFormAction{plugin_id,key:"$submit".into()}));}
                    return;
                }

                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let payload = {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    if let Some(PluginModalState::Settings(ref mut m)) = ov.active_modal {
                        m.saving = true;
                        m.error = None;
                        m.notice = None;
                        let mut map = Map::new();
                        for (k, v) in &m.values {
                            map.insert(k.clone(), v.clone());
                        }
                        Some((m.plugin_id.clone(), map))
                    } else {
                        None
                    }
                };
                let Some((plugin_id, map)) = payload else {
                    return;
                };
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .save_plugin_settings_values(&plugin_id, map)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::SettingsSaved { plugin_id, result }),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::ResetPluginSettings => {
                let live={let guard=PLUGIN_OVERLAY_STORE.read();if let Some(PluginModalState::Settings(m))=&guard.active_modal {
                    m.form.as_ref().map(|f|(m.plugin_id.clone(),f.clear.clone()))
                }else{None}};
                if let Some((plugin_id,command))=live {
                    if command.is_some() {push_event(&self.event_queue,AppEvent::Plugin(PluginAction::RunSettingsFormAction{plugin_id,key:"$reset".into()}));}
                    return;
                }

                if let Some(PluginModalState::Settings(ref mut m)) =
                    PLUGIN_OVERLAY_STORE.write().active_modal
                {
                    for f in &m.fields {
                        if let Some(def) = &f.default_value {
                            m.values.insert(f.key.clone(), def.clone());
                        } else {
                            m.values.remove(&f.key);
                        }
                    }
                    m.notice = Some("已恢复默认配置，点击“保存设置”生效".into());
                    m.error = None;
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::RunSettingsFormAction { plugin_id, key } => {
                let Some(rt)=self.runtime.clone()else{return};
                let (command,args)={
                    let mut overlay=PLUGIN_OVERLAY_STORE.write();
                    let Some(PluginModalState::Settings(ref mut state))=overlay.active_modal else{return};
                    if state.saving || state.plugin_id!=plugin_id{return}
                    let Some(form)=state.form.as_ref()else{return};
                    if key!="$reset" && let Some(field)=form.fields.iter().find(|field| form.required.contains(&field.key) && form.values.get(&field.key).is_none_or(|v|v.is_null()||v.as_str().is_some_and(|s|s.trim().is_empty()))) {
                        state.error=Some(format!("请填写{}",field.title));drop(overlay);self.sync_plugins_audit();cx.notify();return;
                    }
                    let values=form.values.iter().map(|(k,v)|(k.clone(),Value::String(v.as_str().map(str::to_owned).unwrap_or_else(||v.to_string())))).collect::<Map<_,_>>();
                    let (command,args)=match key.as_str(){
                        "$reset"=>{let Some(command)=form.clear.clone()else{return};(command,vec![])},
                        "$submit"=>(form.submit.clone(),vec![Value::Object(values)]),
                        _=>{let Some(command)=form.actions.get(&key).cloned()else{return};(command,vec![json!({"action":key,"values":values})])}
                    };
                    state.saving=true;state.error=None;(command,args)
                };
                let eq=self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx,async move{
                    let result=rt.invoke_plugin_command(&plugin_id,&command,&args).await.map_err(|error|error.to_string());
                    push_event(&eq,AppEvent::PluginsDomainEvent(Event::SettingsCommandFinished{plugin_id,command,result}));
                }).detach();
                self.sync_plugins_audit();cx.notify();
            }
            PluginAction::RunSettingsPanelCommand { plugin_id, command } => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let current_values = {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    if let Some(PluginModalState::Settings(ref mut m)) = ov.active_modal {
                        if m.saving || m.plugin_id!=plugin_id {return;}
                        let args=if let Some(f)=&m.form {
                            if command==f.submit {
                                let values=f.values.iter().map(|(k,v)|(k.clone(),Value::String(v.as_str().map(str::to_owned).unwrap_or_else(||v.to_string())))).collect::<Map<_,_>>();Value::Object(values)
                            } else if f.clear.as_ref()==Some(&command){json!({})}else{return}
                        }else if m.panel_commands.iter().any(|p|p.open_command.as_ref()==Some(&command)) { json!({"source":"settingsPanel"}) }
                        else if m.panel_commands.iter().any(|p|p.submit_command.as_ref()==Some(&command)) {json!(m.values)}
                        else if m.panel_commands.iter().any(|p|p.reset_command.as_ref()==Some(&command)){ json!({}) } else {return};
                        m.saving=true;m.error=None;args
                    }else{return}
                };
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .invoke_plugin_command(&plugin_id, &command, &[current_values])
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::SettingsCommandFinished {
                            plugin_id,
                            command,
                            result,
                        }),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::OpenPluginLogs(plugin_id) | PluginAction::RefreshPluginLogs(plugin_id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let plugin_name = self
                    .shared
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.plugins
                            .installed
                            .iter()
                            .find(|p| p.id == plugin_id)
                            .map(|p| p.name.clone())
                    })
                    .unwrap_or_else(|| plugin_id.clone());
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .read_plugin_logs(&plugin_id, None)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::LogsLoaded {
                            plugin_id,
                            plugin_name,
                            result,
                        }),
                    );
                })
                .detach();
            }
            PluginAction::ClearPluginLogs(plugin_id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Some(PluginModalState::Logs(ref mut m)) =
                    PLUGIN_OVERLAY_STORE.write().active_modal
                {
                    m.loading = true;
                    m.error = None;
                }
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .clear_plugin_logs(&plugin_id)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::LogsCleared { plugin_id, result }),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::CopyPluginLogPath(path) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.clone()));
                if let Some(PluginModalState::Logs(ref mut m)) =
                    PLUGIN_OVERLAY_STORE.write().active_modal
                {
                    m.notice = Some(format!("已复制日志路径：{path}"));
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::UninstallPlugin(plugin_id) => {
                let target = self.shared.lock().ok().and_then(|g| {
                    g.plugins
                        .installed
                        .iter()
                        .find(|p| p.id == plugin_id)
                        .cloned()
                });
                let (plugin_name, version, built_in) = match target {
                    Some(p) => (p.name, p.version, p.built_in),
                    None => (plugin_id.clone(), "0.0.0".into(), false),
                };
                PLUGIN_OVERLAY_STORE.write().active_modal =
                    Some(PluginModalState::Uninstall(PluginUninstallModalState {
                        plugin_id,
                        plugin_name,
                        version,
                        built_in,
                        remove_data: false,
                        busy: false,
                        error: built_in.then(|| "系统内置扩展受保护，禁止卸载".into()),
                    }));
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::ToggleUninstallRemoveData(v) => {
                if let Some(PluginModalState::Uninstall(ref mut m)) =
                    PLUGIN_OVERLAY_STORE.write().active_modal
                {
                    m.remove_data = v;
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::ConfirmUninstallPlugin => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let target = {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    if let Some(PluginModalState::Uninstall(ref mut m)) = ov.active_modal {
                        if m.built_in {
                            m.error = Some("系统内置扩展不允许卸载".into());
                            None
                        } else {
                            m.busy = true;
                            m.error = None;
                            Some((m.plugin_id.clone(), m.remove_data))
                        }
                    } else {
                        None
                    }
                };
                let Some((plugin_id, remove_data)) = target else {
                    self.sync_plugins_audit();
                    cx.notify();
                    return;
                };
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .uninstall_plugin(&plugin_id, remove_data)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::UninstallFinished {
                            plugin_id,
                            result,
                        }),
                    );
                })
                .detach();
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::OpenPluginExperience(plugin_id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let plugin_name = self
                    .shared
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.plugins
                            .installed
                            .iter()
                            .find(|p| p.id == plugin_id)
                            .map(|p| p.name.clone())
                    })
                    .unwrap_or_else(|| plugin_id.clone());
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .open_plugin_experience(&plugin_id)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::ExperienceOpened {
                            plugin_id,
                            plugin_name,
                            result,
                        }),
                    );
                })
                .detach();
            }
            PluginAction::ClosePluginExperience => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                ov.active_experience = None;
                ov.console.open = false;
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::DispatchExperienceAction {
                plugin_id,
                experience_id,
                action_id,
                bind_key,
                value_json,
            } => {
                let parsed_value = value_json.as_deref().map(|raw| {
                    serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.into()))
                });
                if let (Some(bk), Some(val)) = (bind_key.as_ref(), parsed_value.as_ref()) {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    if let Some(ActivePluginExperienceState::Declarative {
                        ref mut schema_json,
                        ..
                    }) = ov.active_experience
                        && let Some(state_obj) = schema_json
                            .as_object_mut()
                            .and_then(|o| o.get_mut("state"))
                            .and_then(Value::as_object_mut)
                    {
                        state_obj.insert(bk.clone(), val.clone());
                    }
                }
                if let Some(rt) = self.runtime.clone() {
                    let eq = self.event_queue.clone();
                    let pid = plugin_id.clone();
                    let eid = experience_id.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let ev = ExperienceActionEvent {
                            experience_id: eid.clone(),
                            action_id,
                            bind_key,
                            value: parsed_value,
                        };
                        let result = rt
                            .dispatch_experience_action(&pid, &ev)
                            .await
                            .map(|val| {
                                let updated_schema = rt
                                    .experience_host()
                                    .get_schema(&pid, &eid)
                                    .and_then(|s| serde_json::to_value(s.schema).ok());
                                (val, updated_schema)
                            })
                            .map_err(|e| e.to_string());
                        push_event(
                            &eq,
                            AppEvent::PluginsDomainEvent(Event::ExperienceActionFinished {
                                plugin_id: pid,
                                experience_id: eid,
                                result,
                            }),
                        );
                    })
                    .detach();
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::RefreshExtensionPage => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let target = {
                    let ov = PLUGIN_OVERLAY_STORE.read();
                    if let Some(ActivePluginExperienceState::ExtensionPage {
                        ref plugin_id,
                        ref command,
                        ..
                    }) = ov.active_experience
                    {
                        command
                            .clone()
                            .map(|cmd| (plugin_id.clone(), cmd))
                    } else {
                        None
                    }
                };
                let Some((plugin_id, command)) = target else {
                    return;
                };
                let eq = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt
                        .invoke_plugin_command(&plugin_id, &command, &[])
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &eq,
                        AppEvent::PluginsDomainEvent(Event::ExtensionPageRefreshed {
                            plugin_id,
                            result,
                        }),
                    );
                })
                .detach();
            }
            PluginAction::ToggleExperienceConsole => {
                let mut ov = PLUGIN_OVERLAY_STORE.write();
                ov.console.open = !ov.console.open;
                if ov.console.open && ov.console.entries.is_empty() {
                    push_console_entry(
                        &mut ov.console,
                        "info",
                        "host",
                        "体验调试控制台就绪，输入 `help` 或插件命令 ID 执行。".into(),
                    );
                }
                drop(ov);
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::UpdateConsoleInput(val) => {
                PLUGIN_OVERLAY_STORE.write().console.command_input = val;
                cx.notify();
            }
            PluginAction::RunExperienceConsoleCommand => {
                let (raw_cmd, target_pid, snapshot_desc) = {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    let cmd = std::mem::take(&mut ov.console.command_input);
                    let pid = ov.console.target_plugin_id.clone();
                    let desc = match &ov.active_experience {
                        Some(ActivePluginExperienceState::Declarative {
                            plugin_id,
                            experience_id,
                            schema_json,
                            ..
                        }) => {
                            let mut safe_schema = schema_json.clone();
                            sanitize_experience_schema_for_audit(&mut safe_schema);
                            format!(
                                "Declarative `{plugin_id}/{experience_id}` state={}",
                                safe_schema.get("state").cloned().unwrap_or(json!({}))
                            )
                        }
                        Some(ActivePluginExperienceState::ExtensionPage {
                            plugin_id,
                            contribution_id,
                            command,
                            ..
                        }) => format!(
                            "ExtensionPage `{plugin_id}/{contribution_id}` cmd={command:?}"
                        ),
                        Some(ActivePluginExperienceState::HtmlBridge {
                            plugin_id,
                            experience_id,
                            bridge_version,
                            ..
                        }) => format!(
                            "HtmlBridge `{plugin_id}/{experience_id}` bridgeVersion={bridge_version}"
                        ),
                        None => "无活动体验".into(),
                    };
                    (cmd, pid, desc)
                };
                let trimmed = raw_cmd.trim().to_string();
                if trimmed.is_empty() {
                    return;
                }
                {
                    let mut ov = PLUGIN_OVERLAY_STORE.write();
                    push_console_entry(&mut ov.console, "info", "user", format!("> {trimmed}"));
                    if trimmed.eq_ignore_ascii_case("help") {
                        push_console_entry(
                            &mut ov.console,
                            "info",
                            "host",
                            "支持内置命令 `help` / `status` / `inspect` / `diag` / `isolation` / `restart [plugin_id]` / `reset-circuit [plugin_id]`，或直接输入插件注册的 command ID。".into(),
                        );
                        drop(ov);
                        self.sync_plugins_audit();
                        cx.notify();
                        return;
                    }
                    if trimmed.eq_ignore_ascii_case("status")
                        || trimmed.eq_ignore_ascii_case("inspect")
                    {
                        push_console_entry(&mut ov.console, "info", "host", snapshot_desc);
                        drop(ov);
                        self.sync_plugins_audit();
                        cx.notify();
                        return;
                    }
                    if trimmed.eq_ignore_ascii_case("diag")
                        || trimmed.eq_ignore_ascii_case("isolation")
                    {
                        drop(ov);
                        if let Some(rt) = self.runtime.clone() {
                            let eq = self.event_queue.clone();
                            let pid_opt = target_pid.clone();
                            gpui_tokio::Tokio::spawn(cx, async move {
                                let diags = rt
                                    .plugin_manager()
                                    .worker_diagnostics(pid_opt.as_deref())
                                    .await;
                                push_event(
                                    &eq,
                                    AppEvent::PluginsDomainEvent(
                                        Event::RefreshIsolationDiagnostics(diags),
                                    ),
                                );
                            })
                            .detach();
                        }
                        self.sync_plugins_audit();
                        cx.notify();
                        return;
                    }
                    if trimmed.eq_ignore_ascii_case("restart")
                        || trimmed
                            .to_ascii_lowercase()
                            .starts_with("restart ")
                    {
                        let explicit_id = trimmed
                            .split_once(' ')
                            .map(|(_, rest)| rest.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .or_else(|| target_pid.clone());
                        if let Some(pid) = explicit_id {
                            drop(ov);
                            self.restart_plugin(pid, cx);
                        } else {
                            push_console_entry(
                                &mut ov.console,
                                "warn",
                                "host",
                                "请指定扩展 ID：restart <plugin_id>".into(),
                            );
                            drop(ov);
                            self.sync_plugins_audit();
                            cx.notify();
                        }
                        return;
                    }
                    if trimmed.eq_ignore_ascii_case("reset-circuit")
                        || trimmed
                            .to_ascii_lowercase()
                            .starts_with("reset-circuit ")
                    {
                        let explicit_id = trimmed
                            .split_once(' ')
                            .map(|(_, rest)| rest.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .or_else(|| target_pid.clone());
                        if let (Some(rt), Some(pid)) = (self.runtime.clone(), explicit_id) {
                            drop(ov);
                            let eq = self.event_queue.clone();
                            gpui_tokio::Tokio::spawn(cx, async move {
                                let res = rt
                                    .plugin_manager()
                                    .reset_plugin_circuit(&pid)
                                    .await
                                    .map(|()| json!({ "reset": true }))
                                    .map_err(|e| e.to_string());
                                push_event(
                                    &eq,
                                    AppEvent::PluginsDomainEvent(Event::ConsoleCommandFinished {
                                        plugin_id: pid,
                                        command: "reset-circuit".into(),
                                        result: res,
                                    }),
                                );
                                push_event(
                                    &eq,
                                    AppEvent::PluginsDomainEvent(Event::HydratePlugins),
                                );
                            })
                            .detach();
                        } else {
                            push_console_entry(
                                &mut ov.console,
                                "warn",
                                "host",
                                "请指定扩展 ID：reset-circuit <plugin_id>".into(),
                            );
                            drop(ov);
                        }
                        self.sync_plugins_audit();
                        cx.notify();
                        return;
                    }
                }
                if let (Some(rt), Some(plugin_id)) = (self.runtime.clone(), target_pid) {
                    let eq = self.event_queue.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let result = rt
                            .invoke_plugin_command(&plugin_id, &trimmed, &[])
                            .await
                            .map_err(|e| e.to_string());
                        push_event(
                            &eq,
                            AppEvent::PluginsDomainEvent(Event::ConsoleCommandFinished {
                                plugin_id,
                                command: trimmed,
                                result,
                            }),
                        );
                    })
                    .detach();
                }
                self.sync_plugins_audit();
                cx.notify();
            }
            PluginAction::ClearExperienceConsole => {
                PLUGIN_OVERLAY_STORE.write().console.entries.clear();
                self.sync_plugins_audit();
                cx.notify();
            }
        }
    }

    pub(super) fn handle_rhine_action(&mut self, action: RhineLabAction, cx: &mut Context<Self>) {
        match action {
            RhineLabAction::ExitArchive => {
                self.navigate_to_page("local-home", cx);
            }
            RhineLabAction::ToggleTone => {
                if let Ok(mut g) = self.shared.lock() {
                    g.rhine_archive.tone = match g.rhine_archive.tone {
                        RhineTone::Day => RhineTone::Night,
                        RhineTone::Night => RhineTone::Day,
                    };
                }
            }
            RhineLabAction::SwitchMediaKind(k) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.rhine_archive.media_kind = k;
                }
            }
            RhineLabAction::CameraOrbit { yaw_deg, tilt_deg } => {
                if let Ok(mut g) = self.shared.lock() {
                    g.rhine_archive.yaw_deg = yaw_deg;
                    g.rhine_archive.tilt_deg = tilt_deg;
                }
            }
            RhineLabAction::ResetCamera => {
                if let Ok(mut g) = self.shared.lock() {
                    g.rhine_archive.yaw_deg = -14.0;
                    g.rhine_archive.tilt_deg = 28.0;
                }
            }
            RhineLabAction::TogglePlayPause => {
                if let Some(rt) = self.runtime.clone() {
                    let has_current = rt
                        .app()
                        .playback()
                        .try_snapshot()
                        .and_then(|s| s.window.and_then(|w| w.current))
                        .is_some();
                    if has_current {
                        self.toggle_play_pause(cx);
                        let now_playing = rt
                            .app()
                            .playback()
                            .try_snapshot()
                            .is_some_and(|s| s.clock.state == PlaybackTransportState::Playing);
                        if let Ok(mut g) = self.shared.lock() {
                            g.rhine_archive.playing = now_playing;
                        }
                    } else {
                        let first_id = self
                            .shared
                            .lock()
                            .ok()
                            .and_then(|g| {
                                g.rhine_archive
                                    .active_track_id
                                    .clone()
                                    .or_else(|| g.rhine_archive.tracks.first().map(|t| t.id.clone()))
                            });
                        if let Some(tid) = first_id {
                            self.handle_rhine_action(RhineLabAction::SelectTrack(tid), cx);
                            return;
                        } else if let Ok(mut g) = self.shared.lock() {
                            g.rhine_archive.playing = !g.rhine_archive.playing;
                        }
                    }
                } else if let Ok(mut g) = self.shared.lock() {
                    g.rhine_archive.playing = !g.rhine_archive.playing;
                }
            }
            RhineLabAction::SelectTrack(track_id) => {
                let (track_ids, start_idx) = self
                    .shared
                    .lock()
                    .ok()
                    .map(|mut g| {
                        g.rhine_archive.active_track_id = Some(track_id.clone());
                        let ids: Vec<String> =
                            g.rhine_archive.tracks.iter().map(|t| t.id.clone()).collect();
                        let idx = ids.iter().position(|id| id == &track_id).unwrap_or(0);
                        (ids, idx)
                    })
                    .unwrap_or_else(|| (vec![track_id.clone()], 0));

                if let Some(rt) = self.runtime.clone() {
                    let items: Vec<QueueInsertItem> = if track_ids.is_empty() {
                        vec![QueueInsertItem {
                            track_id: track_id.clone(),
                            snapshot_json: None,
                        }]
                    } else {
                        track_ids
                            .into_iter()
                            .map(|id| QueueInsertItem {
                                track_id: id,
                                snapshot_json: None,
                            })
                            .collect()
                    };
                    match rt.app().playback().load_tracks(
                        &items,
                        start_idx,
                        PlaybackOrderMode::ListLoop,
                        "rhine-archive",
                        true,
                    ) {
                        Ok(state) => {
                            let is_playing =
                                state.clock.state == PlaybackTransportState::Playing;
                            if let Ok(mut g) = self.shared.lock() {
                                g.rhine_archive.playing = is_playing;
                                g.rhine_archive.error = None;
                            }
                            self.project_playback(&rt, &state, cx);
                        }
                        Err(err) => {
                            if let Ok(mut g) = self.shared.lock() {
                                g.rhine_archive.notice = None;
                                g.rhine_archive.error = Some(format!("档案室播放失败：{err}"));
                            }
                        }
                    }
                } else if let Ok(mut g) = self.shared.lock() {
                    g.rhine_archive.playing = true;
                }
            }
            RhineLabAction::LookupMusicBrainz
            | RhineLabAction::LookupWikipedia
            | RhineLabAction::LookupQqCredits
            | RhineLabAction::RefreshAllMetadata => {
                let kind = match action {
                    RhineLabAction::LookupMusicBrainz => RhineMetadataQueryKind::MusicBrainz,
                    RhineLabAction::LookupWikipedia => RhineMetadataQueryKind::Wikipedia,
                    RhineLabAction::LookupQqCredits => RhineMetadataQueryKind::QqCredits,
                    _ => RhineMetadataQueryKind::All,
                };
                let (album, artist, contact) = self
                    .shared
                    .lock()
                    .map(|mut g| {
                        g.rhine_archive.loading = true;
                        g.rhine_archive.notice = None;
                        g.rhine_archive.error = None;
                        (
                            g.rhine_archive.album_title.clone(),
                            g.rhine_archive.artist.clone(),
                            g.rhine_archive.musicbrainz_contact.clone(),
                        )
                    })
                    .unwrap_or_default();

                if let Some(rt) = self.runtime.clone() {
                    let eq = self.event_queue.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let result = rt
                            .query_rhine_archive_metadata(kind, &album, &artist, &contact)
                            .await
                            .map_err(|e| e.to_string());
                        push_event(
                            &eq,
                            AppEvent::PluginsDomainEvent(Event::RhineMetadataFinished {
                                kind,
                                result,
                            }),
                        );
                    })
                    .detach();
                }
            }
            RhineLabAction::ToggleConsole => {
                let mut console = RHINE_CONSOLE_STORE.write();
                console.open = !console.open;
                console.target_label = "Rhine Lab Archive".into();
                console.target_plugin_id =
                    Some("com.twilightecho.experience.rhine-lab".into());
                if console.open && console.entries.is_empty() {
                    push_console_entry(
                        &mut console,
                        "info",
                        "rhine-lab",
                        "Rhine Lab 档案控制台已连接。输入 `help` 查看命令。".into(),
                    );
                }
            }
            RhineLabAction::UpdateConsoleInput(val) => {
                RHINE_CONSOLE_STORE.write().command_input = val;
            }
            RhineLabAction::RunConsoleCommand => {
                let cmd = {
                    let mut console = RHINE_CONSOLE_STORE.write();
                    std::mem::take(&mut console.command_input)
                };
                if let Ok(mut g) = self.shared.lock() {
                    let mut console = RHINE_CONSOLE_STORE.write();
                    execute_rhine_console_command(&cmd, &mut g.rhine_archive, &mut console);
                }
            }
            RhineLabAction::ClearConsole => {
                RHINE_CONSOLE_STORE.write().entries.clear();
            }
        }
        self.sync_plugins_audit();
        cx.notify();
    }

    pub(super) fn dispatch_plugins_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::Plugin(action) => self.handle_plugin_action(action, cx),
            AppEvent::Rhine(action) => self.handle_rhine_action(action, cx),
            _ => {}
        }
    }

    pub(super) fn handle_plugins_dialog_action(
        &mut self,
        action: DialogsAction,
        cx: &mut Context<Self>,
    ) {
        if let DialogsAction::CloseExperienceFlyout = action {
            self.dialogs_host
                .update(cx, |dh, _| dh.model.experience_flyout_open = false);
        }
    }
}

pub(super) fn render_plugins_view(
    model: &PluginPageModel,
    eq: SharedEventQueue,
    _geom: &ResolvedShellGeometry,
) -> AnyElement {
    render_plugins_content(model, eq, false)
}

pub(super) fn render_plugins_console(model: &PluginPageModel, eq: SharedEventQueue) -> AnyElement {
    render_plugins_content(model, eq, true)
}

fn render_plugins_content(model: &PluginPageModel, eq: SharedEventQueue, embedded: bool) -> AnyElement {
    let overlay = PLUGIN_OVERLAY_STORE.read().clone();
    let view = PluginPageView::new(
        model.clone(),
        PluginActions::with_handler(move |a| push_event(&eq, AppEvent::Plugin(a.clone()))),
    )
    .with_overlay(overlay).embedded_console(embedded);
    div().size_full().child(view).into_any_element()
}

pub(super) fn render_rhine_view(
    model: &RhineLabArchiveModel,
    eq: SharedEventQueue,
    _geom: &ResolvedShellGeometry,
) -> AnyElement {
    let console = RHINE_CONSOLE_STORE.read().clone();
    let view = RhineLabArchiveView::new(
        model.clone(),
        RhineLabActions::with_handler(move |a| push_event(&eq, AppEvent::Rhine(a.clone()))),
    )
    .with_console(console);
    div().size_full().child(view).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_core::twilight_plugins::types::{
        PluginEnginesConstraint, TwilightPluginManifest, TwilightPluginPaths,
    };
    use twilight_core::twilight_plugins::{
        PluginSettingField, PluginSettingFieldType, TwilightPluginDescriptor, TwilightPluginType,
    };

    #[test]
    fn command_form_preserves_url_field_value_and_submit() {
        let form = parse_command_form(&json!({
            "submitCommand": "kugou.saveConfig",
            "fields": [{
                "key": "apiBaseUrl", "type": "url", "label": "外部 API 地址",
                "value": "http://127.0.0.1:3000", "placeholder": "留空使用内置服务"
            }]
        })).expect("the official KuGou URL setting must render");
        assert_eq!(form.submit, "kugou.saveConfig");
        assert_eq!(form.fields.len(), 1);
        assert_eq!(form.fields[0].key, "apiBaseUrl");
        assert_eq!(form.fields[0].field_type, "string");
        assert_eq!(form.fields[0].placeholder.as_deref(), Some("留空使用内置服务"));
        assert_eq!(form.values["apiBaseUrl"], "http://127.0.0.1:3000");
    }

    fn sample_detailed_info(id: &str, built_in: bool, has_setting: bool) -> PluginDetailedInfo {
        let mut settings_schema = Vec::new();
        if has_setting {
            settings_schema.push(PluginSettingField {
                key: "apiBase".into(),
                field_type: PluginSettingFieldType::String,
                title: "API Base".into(),
                description: None,
                default_value: Some(Value::String("https://example.invalid".into())),
                options: Vec::new(),
                min: None,
                max: None,
                step: None,
                placeholder: None,
            });
        }
        PluginDetailedInfo {
            descriptor: TwilightPluginDescriptor {
                manifest: TwilightPluginManifest {
                    id: id.into(),
                    name: "Test Plugin".into(),
                    version: "1.2.3".into(),
                    description: "Demo plugin".into(),
                    author: "Twilight Echo".into(),
                    license: "MIT".into(),
                    api_version: 4,
                    plugin_type: vec![TwilightPluginType::Provider],
                    main: Some("index.js".into()),
                    binary: None,
                    engines: PluginEnginesConstraint {
                        twilight_echo: ">=0.1.0".into(),
                    },
                    permissions: Vec::new(),
                    homepage: None,
                    repository: None,
                    icon: None,
                    contributes: None,
                    dependencies: None,
                    signature: None,
                    android_runtime: None,
                    runtime_files: None,
                },
                status: TwilightPluginStatus::Enabled,
                enabled: true,
                requested_enabled: Some(true),
                built_in,
                error: None,
                is_dsp: false,
                source: if built_in { "bundled".into() } else { "local".into() },
                installed_at: None,
                updated_at: None,
                paths: TwilightPluginPaths {
                    root: PathBuf::from("plugins/test"),
                    version_root: PathBuf::from("plugins/test/1.2.3"),
                    manifest_path: PathBuf::from("plugins/test/1.2.3/plugin.json"),
                    data_dir: PathBuf::from("plugin-data/test"),
                    log_path: PathBuf::from("logs/plugins/test.log"),
                },
            },
            settings_schema,
            experiences: Vec::new(),
            ui_contributions: Vec::new(),
            compatibility_badge: Some("原生适配".into()),
            compatibility_note: Some("完整兼容 QuickJS 运行时".into()),
        }
    }

    #[test]
    fn installed_item_projection_preserves_builtin_settings_and_compat_metadata() {
        let info = sample_detailed_info("com.twilightecho.provider.ncm", true, true);
        let (item, extras) = build_installed_item(&info);
        assert_eq!(item.id, "com.twilightecho.provider.ncm");
        assert!(item.built_in);
        assert!(item.has_settings);
        assert_eq!(item.status, "active");
        assert_eq!(extras.compatibility_badge.as_deref(), Some("原生适配"));
        assert!(extras.log_path.as_deref().unwrap_or("").ends_with("test.log"));
    }

    #[test]
    fn rhine_lab_experience_id_marks_has_experiences_even_without_manifest_list() {
        let info = sample_detailed_info("com.twilightecho.experience.rhine-lab", false, false);
        let (item, _) = build_installed_item(&info);
        assert!(item.has_experiences);
    }

    #[test]
    fn rhine_console_commands_update_tone_media_and_camera() {
        let mut model = RhineLabArchiveModel::default();
        model.yaw_deg = 25.0;
        model.tilt_deg = 50.0;
        let mut console = ExperienceConsoleState::default();

        execute_rhine_console_command("tone", &mut model, &mut console);
        assert_eq!(model.tone, RhineTone::Night);

        execute_rhine_console_command("media cd", &mut model, &mut console);
        assert_eq!(model.media_kind, RhineMediaKind::OpticalCd);

        execute_rhine_console_command("reset-camera", &mut model, &mut console);
        assert!((model.yaw_deg - (-14.0)).abs() < 0.01);
        assert!((model.tilt_deg - 28.0).abs() < 0.01);
        assert!(console.entries.len() >= 6);
    }

    #[test]
    fn format_plugin_status_maps_failed_to_failed() {
        assert_eq!(format_plugin_status(TwilightPluginStatus::Failed), "failed");
        assert_eq!(format_plugin_status(TwilightPluginStatus::Enabled), "active");
        assert_eq!(
            format_plugin_status(TwilightPluginStatus::Disabled),
            "disabled"
        );
    }

    #[test]
    fn audit_snapshot_redacts_secret_fields_experience_inputs_and_console_notices() {
        let canary_form = "CANARY_FORM_ONLY_KEY_012";
        let canary_schema_secret = "CANARY_DPAPI_SCHEMA_SECRET_1122";
        let canary_key_secret = "CANARY_KEY_PATTERN_TOKEN_3344";
        let canary_exp_pin = "CANARY_EXP_TEXTINPUT_PIN_5566";
        let canary_exp_cookie = "CANARY_EXP_COOKIE_7788";
        let canary_bearer = "CANARY_BEARER_JWT_9900";
        let canary_kv_token = "CANARY_KV_ASSIGN_4411";

        let plugins = PluginPageModel {
            error: Some(format!("request failed Authorization: Bearer {canary_bearer}")),
            ..Default::default()
        };
        let mut settings_vals = BTreeMap::new();
        settings_vals.insert("greeting".into(), Value::String("hello-plain".into()));
        settings_vals.insert(
            "customVault".into(),
            Value::String(canary_schema_secret.into()),
        );
        settings_vals.insert("apiToken".into(), Value::String(canary_key_secret.into()));
        settings_vals.insert("emptySecret".into(), Value::String(String::new()));

        let mut overlay = PluginOverlayState {
            active_modal: Some(PluginModalState::Settings(PluginSettingsModalState {
                form:parse_command_form(&json!({"submitCommand":"demo.save","fields":[{"key":"vault","type":"secret","label":"Vault","value":canary_form}]})),
                plugin_id: "com.test.redaction".into(),
                plugin_name: "Redaction Probe".into(),
                fields: vec![
                    PluginSettingFieldItem {
                        key: "greeting".into(),
                        field_type: "string".into(),
                        title: "Greeting".into(),
                        description: None,
                        placeholder: None,
                        default_value: None,
                        options: Vec::new(),
                        min: None,
                        max: None,
                        step: None,
                    },
                    PluginSettingFieldItem {
                        key: "customVault".into(),
                        field_type: "secret".into(),
                        title: "Vault".into(),
                        description: None,
                        placeholder: None,
                        default_value: None,
                        options: Vec::new(),
                        min: None,
                        max: None,
                        step: None,
                    },
                    PluginSettingFieldItem {
                        key: "apiToken".into(),
                        field_type: "string".into(),
                        title: "API Token".into(),
                        description: None,
                        placeholder: None,
                        default_value: None,
                        options: Vec::new(),
                        min: None,
                        max: None,
                        step: None,
                    },
                    PluginSettingFieldItem {
                        key: "emptySecret".into(),
                        field_type: "secret".into(),
                        title: "Empty".into(),
                        description: None,
                        placeholder: None,
                        default_value: None,
                        options: Vec::new(),
                        min: None,
                        max: None,
                        step: None,
                    },
                ],
                values: settings_vals,
                panel_commands: Vec::new(),
                saving: false,
                notice: Some(format!("cmd ok token={canary_kv_token}")),
                error: None,
            })),
            active_experience: Some(ActivePluginExperienceState::Declarative {
                plugin_id: "com.test.redaction".into(),
                plugin_name: "Redaction Probe".into(),
                experience_id: "exp-1".into(),
                title: "Secret Exp".into(),
                schema_json: json!({
                    "version": 1,
                    "state": {
                        "vaultPin": canary_exp_pin,
                        "cookie": canary_exp_cookie,
                        "clicks": 7
                    },
                    "root": {
                        "kind": "column",
                        "children": [
                            { "kind": "textInput", "bindKey": "vaultPin", "secret": true },
                            { "kind": "text", "value": "safe" }
                        ]
                    }
                }),
                last_result: Some(format!("Bearer {canary_bearer}")),
                error: None,
            }),
            notice: Some(format!("notice cookie={canary_exp_cookie}")),
            ..Default::default()
        };
        push_console_entry(
            &mut overlay.console,
            "info",
            "com.test.redaction",
            format!("token={canary_kv_token} Bearer {canary_bearer}"),
        );

        let rhine = RhineLabArchiveModel::default();
        let rhine_console = ExperienceConsoleState::default();

        let tmp_dir = std::env::temp_dir().join(format!(
            "twilight-m5c-audit-redact-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let base_path = tmp_dir.join("audit.json");
        write_plugins_audit_snapshot_to_path(
            &base_path,
            &plugins,
            &overlay,
            &rhine,
            &rhine_console,
            true,
        );
        let written_path = base_path.with_extension("plugins.json");
        let raw_json = std::fs::read_to_string(&written_path).unwrap();
        let _ = std::fs::remove_dir_all(&tmp_dir);

        for canary in [
            canary_form,
            canary_schema_secret,
            canary_key_secret,
            canary_exp_pin,
            canary_exp_cookie,
            canary_bearer,
            canary_kv_token,
        ] {
            assert!(
                !raw_json.contains(canary),
                "audit.plugins.json leaked secret canary `{canary}`!\n{raw_json}"
            );
        }

        let parsed: Value = serde_json::from_str(&raw_json).unwrap();
        assert_eq!(parsed["activeModal"]["values"]["greeting"], "hello-plain");
        assert_eq!(parsed["activeModal"]["values"]["customVault"], "[REDACTED]");
        assert_eq!(parsed["activeModal"]["values"]["apiToken"], "[REDACTED]");
        assert_eq!(parsed["activeModal"]["values"]["emptySecret"], "");
        assert_eq!(
            parsed["activeExperience"]["schema_json"]["state"]["vaultPin"],
            "[REDACTED]"
        );
        assert_eq!(
            parsed["activeExperience"]["schema_json"]["state"]["cookie"],
            "[REDACTED]"
        );
        assert_eq!(
            parsed["activeExperience"]["schema_json"]["state"]["clicks"],
            7
        );
    }

    #[test]
    fn audit_payload_includes_redacted_isolation_diagnostics_and_enrich_handles_crash_loop() {
        let diag = PluginWorkerDiagnostics {
            plugin_id: "com.test.worker".into(),
            isolation_mode: "subprocess".into(),
            health_state: PluginWorkerHealthState::CrashLoop,
            pid: None,
            alive: false,
            crash_count: 3,
            restart_count: 2,
            last_exit_code: Some(101),
            last_error: Some("worker failed Authorization: Bearer SECRET_DIAG_JWT cookie=SECRET_COOKIE_VAL".into()),
            last_crashed_at: Some("2026-11-25T13:00:00Z".into()),
            peak_memory_bytes: Some(12 * 1024 * 1024),
            memory_limit_bytes: 128 * 1024 * 1024,
            circuit_open: true,
            circuit_remaining_ms: 15_000,
            in_flight_rpcs: 0,
            queued_rpcs: 0,
            crash_loop_tripped: true,
        };

        let payload = build_plugins_audit_payload_with_diagnostics(
            &PluginPageModel::default(),
            &PluginOverlayState::default(),
            &RhineLabArchiveModel::default(),
            &ExperienceConsoleState::default(),
            true,
            std::slice::from_ref(&diag),
        );
        let serialized = serde_json::to_string(&payload).unwrap();
        assert!(!serialized.contains("SECRET_DIAG_JWT"));
        assert!(!serialized.contains("SECRET_COOKIE_VAL"));
        assert_eq!(payload["isolationDiagnostics"][0]["pluginId"], "com.test.worker");
        assert_eq!(payload["isolationDiagnostics"][0]["crashCount"], 3);
        assert_eq!(payload["isolationDiagnostics"][0]["crashLoopTripped"], true);

        let info = sample_detailed_info("com.test.worker", false, false);
        let (mut item, mut extras) = build_installed_item(&info);
        enrich_installed_with_diagnostics(&mut item, &mut extras, &diag);
        assert_eq!(item.status, "failed");
        assert!(item.error.as_deref().unwrap_or("").contains("[REDACTED]"));
        assert!(extras.compatibility_note.as_deref().unwrap_or("").contains("熔断"));
    }
}
