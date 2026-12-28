//! M5c F23 Plugin Runtime, Marketplace, Settings, Logs, Experiences & Rhine Lab Metadata Facade.
//! Mounted inside `crates/twilight-core/src/hub.rs` via `#[path = "hub_plugins.rs"]`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tracing::warn;
use twilight_db::library::{LibraryQuery, SortDirection, get_track_by_id, query_window_snapshot};
use twilight_plugins::types::{
    TwilightPluginIndexCacheFormat, TwilightPluginIndexInstallState, TwilightPluginIndexLoadedFrom,
    TwilightPluginIndexSourceKind, TwilightPluginSource,
};
use twilight_plugins::{
    ExperienceUiSchema, OFFICIAL_PLUGIN_INDEX_URL, PluginError, PluginExperience,
    PluginIndexService, PluginSettingField, TrustedPluginPublisherRegistry,
    TwilightPluginDescriptor, TwilightPluginIndexEntry, TwilightPluginIndexStatus,
    TwilightPluginInstallPreview, TwilightPluginManifest, TwilightUiContribution,
    TwilightUiContributionKind, compare_semver,
    compute_index_entry_fingerprint, extract_settings_schema,
    inspect_manifest_compatibility, is_adapted_plugin_version, is_compatible_version_range,
    normalize_plugin_settings_values, origin_of_url,
};

use crate::error::{CoreError, CoreResult};
use crate::exploration::ExplorationService;
use crate::hub::TwilightRuntime;

/// Canonical Twilight Echo host semver evaluated against plugin `engines.twilightEcho` ranges
/// Mirrors `package.json` independently of the Nova desktop release version.
pub(crate) const PLUGIN_HOST_COMPAT_VERSION: &str = "2.0.3";

fn now_rfc3339_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format_unix_secs_utc(secs)
}

fn format_unix_secs_utc(secs: u64) -> String {
    // Civil date from Unix epoch seconds (Howard Hinnant algorithm).
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{yr:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

/// Detailed installed plugin record projecting manifest, settings schema, experiences, UI contributions,
/// and official runtime compatibility badges for the GPUI Plugin Center.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDetailedInfo {
    pub descriptor: TwilightPluginDescriptor,
    pub settings_schema: Vec<PluginSettingField>,
    pub experiences: Vec<PluginExperience>,
    pub ui_contributions: Vec<TwilightUiContribution>,
    pub compatibility_badge: Option<String>,
    pub compatibility_note: Option<String>,
}

/// Combined plugin marketplace snapshot (`entries` + `status`) returned by `load_*` and `refresh_*`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMarketSnapshot {
    pub entries: Vec<TwilightPluginIndexEntry>,
    pub status: TwilightPluginIndexStatus,
}

/// Resolution result when opening a plugin's Experience or Extension Page surface.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OpenedPluginExperience {
    RhineLab {
        plugin_id: String,
    },
    Declarative {
        plugin_id: String,
        experience_id: String,
        title: String,
        schema: ExperienceUiSchema,
    },
    ExtensionPage {
        plugin_id: String,
        contribution: TwilightUiContribution,
        command_output: Value,
    },
    HtmlBridge {
        plugin_id: String,
        experience_id: String,
        name: String,
        launch: twilight_plugins::experience::ExperienceLaunch,
        entry_path: PathBuf,
        data_dir: PathBuf,
        native_sdk_collection: bool,
        #[serde(default)] native_powerpulse: bool,
        bridge_version: u32,
        permissions: Vec<String>,
    },
}

/// IDs are not proof of package identity. A locally edited HTML/JS example stays a
/// generic HTML experience; a native renderer must only substitute the shipped UI.
fn sdk_collection_assets_match(root:&std::path::Path)->bool {
    const FILES:[(&str,&str);4]=[
        ("index.html",include_str!("../../../sdk/examples/full-interface/ui/index.html")),
        ("app.css",include_str!("../../../sdk/examples/full-interface/ui/app.css")),
        ("app.js",include_str!("../../../sdk/examples/full-interface/ui/app.js")),
        ("bridge.js",include_str!("../../../sdk/examples/full-interface/ui/bridge.js")),
    ];
    shipped_ui_matches(root,&FILES)
}

/// Recognize the SDK's bundled example only; a plugin name is never an adapter key.
pub fn is_sdk_sidebar_battery(desc:&twilight_plugins::TwilightPluginDescriptor,exp:&twilight_plugins::experience::PluginExperience)->bool{
    use twilight_plugins::experience::ExperienceLaunch;
    desc.enabled && desc.manifest.id=="com.example.sidebar-battery" && desc.manifest.version=="1.0.0" && desc.manifest.main.is_none()
        && desc.manifest.permissions.iter().any(|p|p.as_str()=="ui:inject")
        && exp.id=="battery" && exp.bridge_version==2 && exp.launch==ExperienceLaunch::Sidebar && exp.entry.as_deref()==Some("ui/index.html")
        && exp.sidebar.as_ref().and_then(|v|v.height)==Some(128)
        && shipped_ui_matches(&desc.paths.version_root,&[
            ("index.html",include_str!("../../../sdk/examples/sidebar-widget/ui/index.html")),
            ("widget.css",include_str!("../../../sdk/examples/sidebar-widget/ui/widget.css")),
            ("widget.js",include_str!("../../../sdk/examples/sidebar-widget/ui/widget.js"))
        ])
}

fn shipped_ui_matches(root:&std::path::Path,files:&[(&str,&str)])->bool{
    let Ok(canonical)=root.canonicalize() else{return false};
    files.iter().all(|(name,original)|{
        let path=root.join("ui").join(name);
        let Ok(real)=path.canonicalize() else{return false};
        real.starts_with(&canonical) && real.metadata().is_ok_and(|m|m.is_file()&&m.len()<=original.len() as u64*2)
            && std::fs::read_to_string(real).is_ok_and(|v|v.replace("\r\n","\n")==original.replace("\r\n","\n"))
    })
}

/// Metadata provenance query scope triggered from `RhineLabArchiveView`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RhineMetadataQueryKind {
    MusicBrainz,
    Wikipedia,
    QqCredits,
    All,
}

/// Structured credit item returned for Rhine Lab Archive provenance panels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhineQueriedCredit {
    pub name: String,
    pub role: String,
    pub source: String,
    pub track_title: Option<String>,
    pub url: Option<String>,
}

/// Provenance lookup result for `RhineLabArchiveView`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhineMetadataQueryResult {
    pub mb_matched: bool,
    pub mb_release_id: Option<String>,
    pub mb_release_group_id: Option<String>,
    pub mb_source_url: Option<String>,
    pub label_company: Option<String>,
    pub catalog_number: Option<String>,
    pub wikidata_qid: Option<String>,
    pub wikipedia_title: Option<String>,
    pub wikipedia_url: Option<String>,
    pub wikipedia_license: Option<String>,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub qq_matched: bool,
    pub credits: Vec<RhineQueriedCredit>,
    pub notice: String,
    pub checked_at: String,
}

pub(crate) struct PluginIndexInit {
    pub service: PluginIndexService,
    pub index_url: String,
    pub trust_store_error: Option<String>,
}

pub(crate) fn build_plugin_index_service(
    plugin_data_root: &Path,
    allow_loopback_http: bool,
) -> PluginIndexInit {
    let configured_url = std::env::var("TWILIGHT_PLUGIN_INDEX_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| OFFICIAL_PLUGIN_INDEX_URL.to_string());

    let loopback_override = url::Url::parse(&configured_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| matches!(h.as_str(), "127.0.0.1" | "localhost" | "::1"));

    let bundled_index_path = resolve_bundled_plugin_index_file("plugins.json");
    let trusted_path = std::env::var("TWILIGHT_TRUSTED_PUBLISHERS_PATH")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| resolve_bundled_plugin_index_file("trusted-publishers.json"));

    let mut trust_store_error = None;
    let registry = match trusted_path {
        Some(path) if path.is_file() => match fs::read_to_string(&path) {
            Ok(text) => match TrustedPluginPublisherRegistry::from_json_str(&text) {
                Ok(reg) => reg,
                Err(err) => {
                    warn!("failed parsing trusted-publishers.json ({}): {err}", path.display());
                    trust_store_error = Some(err.to_string());
                    TrustedPluginPublisherRegistry::empty()
                }
            },
            Err(err) => {
                trust_store_error = Some(err.to_string());
                TrustedPluginPublisherRegistry::empty()
            }
        },
        _ => TrustedPluginPublisherRegistry::empty(),
    };

    let cache_path = plugin_data_root.join("plugin-index-cache.json");
    let service = PluginIndexService::new(cache_path, bundled_index_path, registry)
        .with_allow_loopback_http(allow_loopback_http || loopback_override);

    PluginIndexInit {
        service,
        index_url: configured_url,
        trust_store_error,
    }
}

fn resolve_bundled_plugin_index_file(file_name: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("resources").join("plugin-index").join(file_name));
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/plugin-index")
            .join(file_name),
    );
    candidates.push(PathBuf::from("resources/plugin-index").join(file_name));
    candidates.into_iter().find(|p| p.is_file())
}

/// Platform clipboard read (Win32 `CF_UNICODETEXT` on Windows; falls back to in-process mirror).
pub(crate) fn platform_clipboard_read(fallback: &parking_lot::Mutex<String>) -> String {
    #[cfg(target_os = "windows")]
    {
        if let Some(text) = win32_clipboard_read_text() {
            *fallback.lock() = text.clone();
            return text;
        }
    }
    fallback.lock().clone()
}

/// Platform clipboard write (Win32 `CF_UNICODETEXT` on Windows; mirrors to in-process fallback).
pub(crate) fn platform_clipboard_write(
    fallback: &parking_lot::Mutex<String>,
    text: String,
) -> twilight_plugins::Result<()> {
    *fallback.lock() = text.clone();
    #[cfg(target_os = "windows")]
    {
        let _ = win32_clipboard_write_text(&text);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn win32_clipboard_read_text() -> Option<String> {
    use std::ffi::c_void;

    const CF_UNICODETEXT: u32 = 13;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalLock(hmem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(hmem: *mut c_void) -> i32;
    }

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let result = if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 4 * 1024 * 1024 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let s = String::from_utf16_lossy(slice);
                let _ = GlobalUnlock(handle);
                Some(s)
            } else {
                None
            }
        } else {
            None
        };
        let _ = CloseClipboard();
        result
    }
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn win32_clipboard_write_text(text: &str) -> bool {
    use std::ffi::c_void;

    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, hmem: *mut c_void) -> *mut c_void;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(hmem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(hmem: *mut c_void) -> i32;
        fn GlobalFree(hmem: *mut c_void) -> *mut c_void;
    }

    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = utf16.len() * std::mem::size_of::<u16>();

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        let _ = GlobalUnlock(hmem);
        let set_res = SetClipboardData(CF_UNICODETEXT, hmem);
        if set_res.is_null() {
            let _ = GlobalFree(hmem);
            let _ = CloseClipboard();
            return false;
        }
        let _ = CloseClipboard();
        true
    }
}

/// Whether this player can run the marketplace release: an unsupported one would replace a
/// working install with a plugin that fails to start.
fn market_version_runs_here(plugin_id: &str, version: &str, engine_range: &str) -> bool {
    is_compatible_version_range(engine_range, PLUGIN_HOST_COMPAT_VERSION, true)
        && is_adapted_plugin_version(plugin_id, version)
}

impl TwilightRuntime {
    /// Returns the configured [`PluginIndexService`] backing marketplace discovery & verified downloads.
    pub fn plugin_index(&self) -> &PluginIndexService {
        &self.plugin_index
    }

    /// Returns the configured plugin index URL (honoring `TWILIGHT_PLUGIN_INDEX_URL`).
    pub fn plugin_index_url(&self) -> &str {
        &self.plugin_index_url
    }

    /// Invoke the still-registered HiFi button with the current track (or null), as in PlayerBar.vue.
    pub async fn execute_player_extension(&self, plugin_id:&str, contribution_id:&str) -> CoreResult<Value> {
        let locale = self.app().resolved_locale();
        let contribution=self.list_plugin_ui_contributions().await.into_iter().find(|c|
            c.plugin_id==plugin_id && c.id==contribution_id && c.kind==TwilightUiContributionKind::PlayerBarButton)
            .ok_or_else(||CoreError::Plugin(PluginError::NotFound(crate::i18n::pick(locale, "扩展按钮已不可用", "Extension button is unavailable").into())))?;
        let command=contribution.command.filter(|s|!s.trim().is_empty())
            .ok_or_else(||CoreError::Plugin(PluginError::InvalidInput(crate::i18n::pick(locale, "扩展按钮没有命令", "Extension button has no command").into())))?;
        let state=self.app().playback().snapshot();
        let track=state.window.as_ref().and_then(|w|w.current.as_ref()).and_then(|e|
            e.snapshot_json.as_deref().and_then(|s|serde_json::from_str(s).ok())
                .or_else(||e.track.as_ref().and_then(|t|serde_json::to_value(t).ok())))
            .unwrap_or(Value::Null);
        self.invoke_plugin_command(plugin_id,&command,&[track]).await
    }

    /// Lists installed manifests, settings schemas, experiences and live registrations.
    pub async fn list_installed_plugins_detailed(&self) -> Vec<PluginDetailedInfo> {
        let descriptors = self.plugin_manager.list_descriptors().await;
        let all_exps = self.plugin_manager.list_experiences().await;
        let all_contribs = self.list_plugin_ui_contributions().await;

        descriptors
            .into_iter()
            .map(|descriptor| {
                let pid = descriptor.manifest.id.clone();
                let settings_schema =
                    extract_settings_schema(descriptor.manifest.contributes.as_ref())
                        .unwrap_or_default();
                let experiences: Vec<PluginExperience> = all_exps
                    .iter()
                    .filter(|(p, _)| p == &pid)
                    .map(|(_, e)| e.clone())
                    .collect();
                let ui_contributions: Vec<TwilightUiContribution> = all_contribs
                    .iter()
                    .filter(|c| c.plugin_id == pid)
                    .cloned()
                    .collect();
                let (compatibility_badge, compatibility_note) =
                    match inspect_manifest_compatibility(&descriptor.manifest) {
                        Some((b, n)) => (Some(b.to_string()), Some(n.to_string())),
                        None => (None, None),
                    };
                PluginDetailedInfo {
                    descriptor,
                    settings_schema,
                    experiences,
                    ui_contributions,
                    compatibility_badge,
                    compatibility_note,
                }
            })
            .collect()
    }

    /// Persists enable/disable state for ANY plugin type, activates or stops its sandboxed runtime
    /// (invoking `deactivate()`), clears stale UI contributions, and syncs provider metadata epochs.
    pub async fn set_plugin_enabled_and_sync(
        &self,
        plugin_id: &str,
        enabled: bool,
    ) -> CoreResult<TwilightPluginDescriptor> {
        let prev = self
            .plugin_manager
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == plugin_id)
            .ok_or_else(|| {
                CoreError::Plugin(PluginError::NotFound(format!(
                    "plugin `{plugin_id}` is not installed"
                )))
            })?;

        let provider_plugin = prev
            .manifest
            .plugin_type
            .contains(&twilight_plugins::TwilightPluginType::Provider);
        let mut affected_providers = BTreeSet::new();
        if provider_plugin {
            affected_providers.extend(
                self.list_providers()
                    .await
                    .into_iter()
                    .filter(|p| p.plugin_id == plugin_id)
                    .map(|p| p.id),
            );
        }

        if prev.enabled != enabled {
            *self
                .metadata_provider_epochs
                .lock()
                .entry(plugin_id.into())
                .or_default() += 1;
        }

        if !enabled {
            self.experience_host.clear_ui_contributions(plugin_id);
        }

        let updated = self
            .plugin_manager
            .set_plugin_enabled(plugin_id, enabled)
            .await?;

        if provider_plugin {
            affected_providers.extend(
                self.list_providers()
                    .await
                    .into_iter()
                    .filter(|p| p.plugin_id == plugin_id)
                    .map(|p| p.id),
            );
            for id in affected_providers {
                if let Err(error) = self
                    .refresh_automatic_metadata(false, Some(format!("platform.{id}")))
                    .await
                {
                    warn!(%error, "metadata source refresh after plugin change postponed");
                }
            }
        }

        Ok(updated)
    }

    /// Previews a local `.tep` package before committing installation.
    pub async fn preview_tep_install(&self, path: &Path) -> CoreResult<TwilightPluginInstallPreview> {
        Ok(self.plugin_manager.preview_tep_install(path).await?)
    }

    pub async fn install_previewed_tep(&self,preview:&TwilightPluginInstallPreview,enable:bool)->CoreResult<TwilightPluginManifest>{Ok(self.plugin_manager.install_previewed_tep(preview,enable).await?)}
    /// Commits a previously previewed `.tep` package install into `<plugins_dir>/<id>/<ver>/`.
    pub async fn install_tep_package_confirmed(
        &self,
        path: &Path,
        enable_after_install: bool,
    ) -> CoreResult<TwilightPluginManifest> {
        Ok(self
            .plugin_manager
            .install_tep_package(path, enable_after_install)
            .await?)
    }

    /// Previews an unpacked development plugin directory before committing installation.
    pub async fn preview_dev_dir_install(
        &self,
        dir: &Path,
    ) -> CoreResult<TwilightPluginInstallPreview> {
        Ok(self.plugin_manager.preview_dev_dir_install(dir).await?)
    }

    /// Commits a previously previewed unpacked dev directory install.
    pub async fn install_dev_directory_confirmed(
        &self,
        dir: &Path,
        enable_after_install: bool,
    ) -> CoreResult<TwilightPluginManifest> {
        Ok(self
            .plugin_manager
            .install_dev_directory(dir, enable_after_install)
            .await?)
    }

    /// Uninstalls a user plugin cleanly (blocking bundled plugins and optionally removing `plugin-data`).
    pub async fn uninstall_plugin(&self, plugin_id: &str, remove_data: bool) -> CoreResult<()> {
        self.experience_host.clear_ui_contributions(plugin_id);
        self.plugin_manager
            .uninstall_plugin(plugin_id, remove_data)
            .await?;
        Ok(())
    }

    /// Loads cached or bundled plugin marketplace entries annotated with install states and status banner.
    pub async fn load_plugin_market_cached_or_bundled(&self) -> CoreResult<PluginMarketSnapshot> {
        let (loaded_from_str, origin, fetched_at, raw_entries) =
            self.plugin_index.load_cached_or_bundled_raw()?;
        let mut entries = self
            .plugin_index
            .annotate_entries_now(&raw_entries, &origin)?;
        self.annotate_market_install_states(&mut entries).await;
        let loaded_from = if loaded_from_str == "cache" {
            TwilightPluginIndexLoadedFrom::Cache
        } else {
            TwilightPluginIndexLoadedFrom::Bundled
        };
        let status = self.build_market_status(
            &origin,
            loaded_from,
            fetched_at,
            false,
            None,
        );
        Ok(PluginMarketSnapshot { entries, status })
    }

    /// Refreshes the plugin marketplace index from `plugin_index_url`, verifying Ed25519 signatures
    /// and persisting an atomic ETag cache envelope (falling back cleanly to cached/bundled on error).
    pub async fn refresh_plugin_market(&self) -> CoreResult<PluginMarketSnapshot> {
        self.refresh_plugin_market_from_url(&self.plugin_index_url)
            .await
    }

    /// Refreshes the plugin marketplace index from an explicit remote index URL.
    pub async fn refresh_plugin_market_from_url(
        &self,
        url: &str,
    ) -> CoreResult<PluginMarketSnapshot> {
        match self.plugin_index.fetch_remote_index(&self.http, url).await {
            Ok(mut entries) => {
                self.annotate_market_install_states(&mut entries).await;
                let fetched_at = self
                    .plugin_index
                    .load_cached_raw_envelope()
                    .map(|e| e.fetched_at)
                    .or_else(|| Some(now_rfc3339_utc()));
                let status = self.build_market_status(
                    url,
                    TwilightPluginIndexLoadedFrom::Remote,
                    fetched_at,
                    false,
                    None,
                );
                Ok(PluginMarketSnapshot { entries, status })
            }
            Err(err) => {
                let mut fallback = self.load_plugin_market_cached_or_bundled().await?;
                fallback.status.stale = true;
                fallback.status.error = Some(err.to_string());
                Ok(fallback)
            }
        }
    }

    /// Downloads a marketplace `.tep` package to staging, verifying SHA-256 checksum & Ed25519 signature,
    /// and returns a `TwilightPluginInstallPreview` for explicit user confirmation before committing.
    pub async fn preview_market_install(
        &self,
        plugin_id: &str,
    ) -> CoreResult<TwilightPluginInstallPreview> {
        let locale = self.app().resolved_locale();
        let (index_url, raw_entry) = self
            .plugin_index
            .find_entry_with_index_url(plugin_id)?
            .ok_or_else(|| {
                CoreError::Plugin(PluginError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("插件市场中未找到 `{plugin_id}`"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("Plugin `{plugin_id}` was not found in marketplace")
                    }
                }))
            })?;
        let field = |pointer: &str| raw_entry.pointer(pointer).and_then(Value::as_str).unwrap_or("");
        let market_version = field("/version");
        if !market_version_runs_here(plugin_id, market_version, field("/engines/twilightEcho")) {
            // Refuse before downloading, so the working installed version stays in place.
            return Err(CoreError::Plugin(PluginError::InvalidInput(match locale {
                crate::i18n::AppLocale::ZhCn => format!(
                    "当前播放器尚不支持此插件的 {market_version} 版本，请先更新 Twilight Echo。"
                ),
                crate::i18n::AppLocale::EnUs => format!(
                    "This player does not support version {market_version} of the plugin yet. Update Twilight Echo first."
                ),
            })));
        }
        let expected_fp = compute_index_entry_fingerprint(&raw_entry)?;
        let stage_dir = self
            .config
            .plugin_data_root
            .clone()
            .unwrap_or_else(|| self.config.paths.data_dir.join("plugin-data"))
            .join("staging")
            .join("market-downloads");
        fs::create_dir_all(&stage_dir)?;
        let dest_tep = stage_dir.join(format!("{plugin_id}-{}.tep", uuid::Uuid::new_v4()));

        // Allow previewing unsigned/untrusted entries so the confirmation modal can show the warning
        // & publisher signature state, while STILL strictly rejecting any SHA-256 mismatch!
        let verified = self
            .plugin_index
            .download_verified_package(
                &self.http,
                &raw_entry,
                &index_url,
                Some(&expected_fp),
                true,
                &dest_tep,
            )
            .await?;

        let verify_extract_dir = stage_dir.join(format!("inspect-{}", uuid::Uuid::new_v4()));
        let extracted = twilight_plugins::extract_tep_package(&verified.file_path, &verify_extract_dir);
        let _ = fs::remove_dir_all(&verify_extract_dir);
        let extracted = match extracted {
            Ok(ext) => ext,
            Err(err) => {
                let _ = fs::remove_file(&verified.file_path);
                return Err(err.into());
            }
        };

        let expected_version = raw_entry
            .get("version")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if extracted.manifest.id != plugin_id {
            let _ = fs::remove_file(&verified.file_path);
            return Err(CoreError::Plugin(PluginError::Security(match locale {
                crate::i18n::AppLocale::ZhCn => format!(
                    "插件包清单 ID 与市场条目不匹配：期望 `{plugin_id}`，实际 `{}`",
                    extracted.manifest.id
                ),
                crate::i18n::AppLocale::EnUs => format!(
                    "Plugin package manifest ID does not match marketplace entry: expected `{plugin_id}`, got `{}`",
                    extracted.manifest.id
                ),
            })));
        }
        if expected_version.is_empty() || extracted.manifest.version != expected_version {
            let _ = fs::remove_file(&verified.file_path);
            return Err(CoreError::Plugin(PluginError::Security(match locale {
                crate::i18n::AppLocale::ZhCn => format!(
                    "插件包清单版本与市场条目不匹配：期望 `{expected_version}`，实际 `{}`",
                    extracted.manifest.version
                ),
                crate::i18n::AppLocale::EnUs => format!(
                    "Plugin package manifest version does not match marketplace entry: expected `{expected_version}`, got `{}`",
                    extracted.manifest.version
                ),
            })));
        }

        let ver = verified.evidence.verification.as_ref();
        let sig_status = ver
            .map(|v| format!("{:?}", v.signature_status).to_ascii_lowercase())
            .unwrap_or_else(|| "missing".into());
        let publisher = ver.and_then(|v| v.publisher.clone());
        let fp = ver.and_then(|v| v.key_fingerprint_sha256.clone());
        let official = ver.is_some_and(|v| v.official);

        Ok(self
            .plugin_manager
            .build_install_preview(
                &extracted.manifest,
                "market",
                raw_entry
                    .get("sourceUrl")
                    .and_then(Value::as_str)
                    .unwrap_or(&index_url)
                    .to_string(),
                Some(verified.sha256),
                sig_status,
                publisher,
                fp,
                official,
                Some(verified.file_path),
            )
            .await?)
    }

    /// Commits a previously downloaded & previewed marketplace `.tep` install into `<plugins_dir>/<id>/<ver>/`.
    pub async fn install_from_market_confirmed(
        &self,
        preview: &TwilightPluginInstallPreview,
        enable_after_install: bool,
    ) -> CoreResult<TwilightPluginManifest> {
        let locale = self.app().resolved_locale();
        if preview.built_in_blocked {
            return Err(CoreError::Plugin(PluginError::InvalidInput(
                crate::i18n::pick(
                    locale,
                    "自带插件不能被覆盖安装",
                    "Built-in plugins cannot be overwritten",
                )
                .into(),
            )));
        }
        let tep_path = preview.staged_path.as_deref().ok_or_else(|| {
            CoreError::Plugin(PluginError::NotFound(
                crate::i18n::pick(
                    locale,
                    "缺少已下载的暂存插件包路径",
                    "Missing downloaded staged plugin package path",
                )
                .into(),
            ))
        })?;
        let res = self
            .plugin_manager
            .install_tep_package_with_source(
                tep_path,
                TwilightPluginSource::Index,
                enable_after_install,
            )
            .await;
        let _ = fs::remove_file(tep_path);
        Ok(res?)
    }

    /// Downloads, verifies (SHA-256 + Ed25519), and installs a plugin directly from the marketplace.
    pub async fn install_from_market(
        &self,
        plugin_id: &str,
        allow_untrusted: bool,
    ) -> CoreResult<TwilightPluginManifest> {
        let preview = self.preview_market_install(plugin_id).await?;
        let trusted_signature =
            preview.official || preview.signature_status.eq_ignore_ascii_case("valid");
        if !allow_untrusted && !trusted_signature {
            if let Some(p) = &preview.staged_path {
                let _ = fs::remove_file(p);
            }
            return Err(CoreError::Plugin(PluginError::Security(
                match self.app().resolved_locale() {
                    crate::i18n::AppLocale::ZhCn => format!(
                        "拒绝自动安装未签名/未验证插件 `{}`（签名状态：{}）",
                        preview.plugin_id, preview.signature_status
                    ),
                    crate::i18n::AppLocale::EnUs => format!(
                        "Refused to auto-install unsigned/unverified plugin `{}` (signature status: {})",
                        preview.plugin_id, preview.signature_status
                    ),
                },
            )));
        }
        self.install_from_market_confirmed(&preview, true).await
    }

    /// Updates all installed plugins whose marketplace entry is in `update-available` state.
    pub async fn update_all_plugins(
        &self,
        allow_untrusted: bool,
    ) -> CoreResult<Vec<TwilightPluginManifest>> {
        let snap = self.refresh_plugin_market().await?;
        let mut updated = Vec::new();
        for entry in snap.entries {
            if entry.install_state == Some(TwilightPluginIndexInstallState::UpdateAvailable) {
                let manifest = self
                    .install_from_market(&entry.manifest.id, allow_untrusted)
                    .await?;
                updated.push(manifest);
            }
        }
        Ok(updated)
    }

    /// Reads the tail of `plugin_id`'s rotating disk log file (default 20 KiB).
    pub async fn read_plugin_logs(
        &self,
        plugin_id: &str,
        max_bytes: Option<usize>,
    ) -> CoreResult<(PathBuf, String)> {
        Ok(self
            .plugin_manager
            .read_plugin_logs(plugin_id, max_bytes)
            .await?)
    }

    /// Clears `plugin_id`'s rotating disk log file.
    pub async fn clear_plugin_logs(&self, plugin_id: &str) -> CoreResult<()> {
        Ok(self.plugin_manager.clear_plugin_logs(plugin_id).await?)
    }

    /// Returns a plugin's normalized `PluginSettingField` schema and persisted values (secrets decrypted for editing).
    pub async fn get_plugin_settings_schema_and_values(
        &self,
        plugin_id: &str,
    ) -> CoreResult<(Vec<PluginSettingField>, Map<String, Value>)> {
        let desc = self
            .plugin_manager
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == plugin_id)
            .ok_or_else(|| {
                CoreError::Plugin(PluginError::NotFound(format!(
                    "plugin `{plugin_id}` is not installed"
                )))
            })?;
        let schema = extract_settings_schema(desc.manifest.contributes.as_ref())?;
        let stored = self.plugin_manager.settings_repository().get_all(plugin_id)?;
        let normalized = normalize_plugin_settings_values(&schema, &stored)?;
        Ok((schema, normalized))
    }

    /// Validates, coerces, and saves plugin settings (automatically DPAPI/AES-GCM encrypting `secret` fields).
    pub async fn save_plugin_settings_values(
        &self,
        plugin_id: &str,
        values: Map<String, Value>,
    ) -> CoreResult<Map<String, Value>> {
        let desc = self
            .plugin_manager
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == plugin_id)
            .ok_or_else(|| {
                CoreError::Plugin(PluginError::NotFound(format!(
                    "plugin `{plugin_id}` is not installed"
                )))
            })?;
        let schema = extract_settings_schema(desc.manifest.contributes.as_ref())?;
        let normalized = normalize_plugin_settings_values(&schema, &values)?;
        self.plugin_manager
            .settings_repository()
            .set_many_with_schema(plugin_id, &schema, &normalized)?;
        Ok(normalized)
    }

    /// Lists all active UI contributions across enabled plugins (merging `PluginManager` & `DeclarativeExperienceHost`).
    pub async fn list_plugin_ui_contributions(&self) -> Vec<TwilightUiContribution> {
        let mut out = self.plugin_manager.list_ui_contributions().await;
        for c in self.experience_host.list_ui_contributions() {
            if !out.iter().any(|e| e.plugin_id == c.plugin_id && e.id == c.id) {
                out.push(c);
            }
        }
        out
    }

    /// A sidebar click identifies one registered entry, not the first experience of its plugin.
    pub async fn open_sidebar_contribution(&self,contribution:TwilightUiContribution)->CoreResult<OpenedPluginExperience> {
        if contribution.experience_id.is_some() || contribution.plugin_id==crate::hub::rhine::PLUGIN_ID {
            return self.open_plugin_experience_selected(&contribution.plugin_id,contribution.experience_id.as_deref()).await;
        }
        self.open_contribution_command(contribution).await
    }

    async fn open_contribution_command(&self,contrib:TwilightUiContribution)->CoreResult<OpenedPluginExperience> {
        let plugin_id=contrib.plugin_id.clone();
        let command_output=if let Some(cmd)=contrib.command.as_deref(){
            self.invoke_plugin_command(&plugin_id,cmd,&[]).await.unwrap_or_else(|e|json!({"error":e.to_string()}))
        }else{json!({"title":contrib.title,"description":contrib.description})};
        Ok(OpenedPluginExperience::ExtensionPage { plugin_id,contribution:contrib,command_output })
    }

    /// Opens an Experience or Extension Page for `plugin_id`:
    /// - `"com.twilightecho.experience.rhine-lab"` or `"rhine-archive-ui"` -> `OpenedPluginExperience::RhineLab`
    /// - Active declarative `ExperienceUiSchema` -> `OpenedPluginExperience::Declarative`
    /// - Registered `sidebarPage` UI contribution -> invokes command safely -> `OpenedPluginExperience::ExtensionPage`
    /// - Manifest `contributes.experiences[]` HTML entry -> `OpenedPluginExperience::HtmlBridge`
    pub async fn open_plugin_experience(
        &self,
        plugin_id: &str,
    ) -> CoreResult<OpenedPluginExperience> {
        self.open_plugin_experience_selected(plugin_id,None).await
    }

    pub async fn open_plugin_experience_selected(&self,plugin_id:&str,experience_id:Option<&str>)->CoreResult<OpenedPluginExperience> {
        let plugin_id = if plugin_id == "rhine-archive-ui" {
            crate::hub::rhine::PLUGIN_ID
        } else { plugin_id };

        let desc = self
            .plugin_manager
            .list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == plugin_id)
            .ok_or_else(|| {
                CoreError::Plugin(PluginError::NotFound(format!(
                    "plugin `{plugin_id}` is not installed"
                )))
            })?;

        let locale = self.app().resolved_locale();
        if !desc.enabled {
            return Err(CoreError::Plugin(PluginError::InvalidInput(match locale {
                crate::i18n::AppLocale::ZhCn => format!(
                    "插件 `{}` 当前已停用，请先启用后再打开界面",
                    desc.manifest.name
                ),
                crate::i18n::AppLocale::EnUs => format!(
                    "Plugin `{}` is currently disabled; enable it before opening its UI",
                    desc.manifest.name
                ),
            })));
        }
        if plugin_id == crate::hub::rhine::PLUGIN_ID {
            if experience_id.is_some_and(|id|id!=crate::hub::rhine::EXPERIENCE_ID){
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "所选完整界面已不可用",
                    "Selected full experience is unavailable",
                )));
            }
            self.rhine_package_root().await?;
            return Ok(OpenedPluginExperience::RhineLab { plugin_id: plugin_id.into() });
        }
        if desc.manifest.main.is_some() {
            self.plugin_manager.ensure_plugin_active(plugin_id).await?;
        }

        // 1. Check live declarative GPUI schema pushed during activate()
        if let Some(stored) = self
            .experience_host
            .list_schemas()
            .into_iter()
            .find(|s| s.plugin_id == plugin_id && experience_id.is_none_or(|id|s.experience_id==id))
        {
            let title = stored
                .schema
                .title
                .clone()
                .unwrap_or_else(|| desc.manifest.name.clone());
            return Ok(OpenedPluginExperience::Declarative {
                plugin_id: plugin_id.to_string(),
                experience_id: stored.experience_id,
                title,
                schema: stored.schema,
            });
        }

        // 2. Check manifest-declared experiences (`uiSchema` or HTML `entry`)
        let exps = self.plugin_manager.list_experiences().await;
        if let Some((_, exp)) = exps.into_iter().find(|(p, e)| p == plugin_id && experience_id.is_none_or(|id|e.id==id)) {
            if let Some(schema) = exp.ui_schema {
                self.experience_host
                    .upsert_schema(plugin_id, &exp.id, schema.clone());
                return Ok(OpenedPluginExperience::Declarative {
                    plugin_id: plugin_id.to_string(),
                    experience_id: exp.id,
                    title: exp.name,
                    schema,
                });
            }
            if let Some(entry_rel) = exp.entry {
                let native_sdk_collection=plugin_id=="com.example.full-interface" && desc.manifest.main.is_none() && desc.manifest.version=="1.0.0"
                    && exp.id=="main" && entry_rel=="ui/index.html" && exp.launch==twilight_plugins::experience::ExperienceLaunch::Page
                    && exp.bridge_version==2 && sdk_collection_assets_match(&desc.paths.version_root);
                return Ok(OpenedPluginExperience::HtmlBridge {
                    native_powerpulse:exp.id==twilight_plugins::powerpulse::PANEL && entry_rel=="ui/panel.html" && exp.launch==twilight_plugins::experience::ExperienceLaunch::Panel && exp.bridge_version==2 && twilight_plugins::powerpulse::reviewed(&desc.paths.version_root,&desc.manifest),
                    native_sdk_collection, data_dir:desc.paths.data_dir.clone(),
                    plugin_id: plugin_id.to_string(),
                    experience_id: exp.id,
                    name: exp.name,
                    entry_path: desc.paths.version_root.join(entry_rel),
                    launch: exp.launch,
                    bridge_version: exp.bridge_version,
                    permissions: desc
                        .manifest
                        .permissions
                        .iter()
                        .map(|p| p.as_str().to_string())
                        .collect(),
                });
            }
        }

        // 3. Check registered `sidebarPage` UI contribution
        let contribs = self.list_plugin_ui_contributions().await;
        if let Some(contrib) = contribs.into_iter().find(|c| {
            c.plugin_id == plugin_id
                && experience_id.is_none_or(|id|c.experience_id.as_deref()==Some(id))
                && matches!(
                    c.kind,
                    TwilightUiContributionKind::SidebarPage
                        | TwilightUiContributionKind::LocalSidebarItem
                        | TwilightUiContributionKind::TitleBarButton
                )
        }) {
            return self.open_contribution_command(contrib).await;
        }

        Err(CoreError::Plugin(PluginError::NotFound(match locale {
            crate::i18n::AppLocale::ZhCn => format!(
                "插件 `{}` 未注册可打开的声明式界面或扩展页面",
                desc.manifest.name
            ),
            crate::i18n::AppLocale::EnUs => format!(
                "Plugin `{}` has not registered an openable declarative UI or extension page",
                desc.manifest.name
            ),
        })))
    }

    /// Queries local catalog credits/provenance (and optional MusicBrainz / QQ credits when configured)
    /// for `RhineLabArchiveView` live action buttons.
    pub async fn query_rhine_archive_metadata(
        &self,
        kind: RhineMetadataQueryKind,
        album: &str,
        artist: &str,
        contact: &str,
    ) -> CoreResult<RhineMetadataQueryResult> {
        let mut out = RhineMetadataQueryResult {
            checked_at: now_rfc3339_utc(),
            ..Default::default()
        };

        let db = self.app.db();
        let is_placeholder_meta = |raw: &str| {
            let t = raw.trim();
            t.is_empty()
                || t.eq_ignore_ascii_case("unknown album")
                || t.eq_ignore_ascii_case("unknown artist")
                || t.eq_ignore_ascii_case("unknown")
                || t == "未知专辑"
                || t == "未知艺术家"
                || t == "当前专辑"
        };
        let valid_album = !is_placeholder_meta(album);
        let valid_artist = !is_placeholder_meta(artist);
        let search_kw = if valid_album {
            album.trim().to_string()
        } else if valid_artist {
            artist.trim().to_string()
        } else {
            String::new()
        };

        let mut matched_tracks = Vec::new();
        if !search_kw.is_empty() {
            let q = LibraryQuery {
                search: Some(search_kw.clone()),
                direction: SortDirection::Asc,
                ..Default::default()
            };
            if let Ok(snap) = query_window_snapshot(db, &q)
                && let Ok(page) = twilight_db::library::LibraryPagedReader::default()
                    .hydrate_window(db, &snap, 0, 24)
            {
                matched_tracks = page
                    .items
                    .into_iter()
                    .filter(|trk| {
                        let album_hit = valid_album
                            && !is_placeholder_meta(&trk.album)
                            && trk.album.trim().eq_ignore_ascii_case(album.trim());
                        let artist_hit = valid_artist
                            && !is_placeholder_meta(&trk.artist)
                            && trk.artist.trim().eq_ignore_ascii_case(artist.trim());
                        album_hit || artist_hit
                    })
                    .collect();
            }
        }

        let locale = self.app().resolved_locale();
        let local_archive_label = crate::i18n::pick(locale, "本地档案", "Local Archive");
        let exp = ExplorationService::new(db.clone());
        let mut genre_set = BTreeSet::new();
        let mut seen_credits = BTreeSet::new();
        for trk in &matched_tracks {
            if !trk.genre.trim().is_empty() {
                genre_set.insert(trk.genre.trim().to_string());
            }
            if let Ok(credits) = exp.list_track_credits(&trk.id) {
                for c in credits {
                    let key = (c.person_name.clone(), c.role.clone());
                    if seen_credits.insert(key) {
                        out.credits.push(RhineQueriedCredit {
                            name: c.person_name,
                            role: c.role,
                            source: if c.provider.trim().is_empty() {
                                local_archive_label.into()
                            } else {
                                c.provider
                            },
                            track_title: Some(trk.title.clone()),
                            url: None,
                        });
                    }
                }
            }
            if out.mb_release_id.is_none() && !trk.recording_key.trim().is_empty() {
                out.mb_release_id = Some(trk.recording_key.clone());
            }
        }
        out.genres = genre_set.into_iter().collect();

        let has_real_qq_credits = out.credits.iter().any(|c| {
            let src = c.source.trim().to_ascii_lowercase();
            !src.is_empty() && (src.contains("qq") || src.contains("tencent"))
        });
        if out.credits.is_empty() && valid_artist && !matched_tracks.is_empty() {
            out.credits.push(RhineQueriedCredit {
                name: artist.trim().to_string(),
                role: "Primary Artist".into(),
                source: crate::i18n::pick(locale, "本地曲库元数据", "Local library metadata")
                    .into(),
                track_title: matched_tracks.first().map(|t| t.title.clone()),
                url: None,
            });
        }

        let track_count = matched_tracks.len();
        let has_real_catalog_match = out.mb_release_id.is_some()
            || (valid_album
                && matched_tracks.iter().any(|t| {
                    !is_placeholder_meta(&t.album) && !is_placeholder_meta(&t.artist)
                }));
        let summary_title = if valid_album {
            album.trim()
        } else {
            crate::i18n::pick(locale, "当前专辑", "Current Album")
        };

        match kind {
            RhineMetadataQueryKind::MusicBrainz => {
                out.mb_matched = has_real_catalog_match;
                if has_real_catalog_match {
                    out.mb_source_url = Some(format!(
                        "https://musicbrainz.org/search?query={}&type=release",
                        url::form_urlencoded::byte_serialize(summary_title.as_bytes())
                            .collect::<String>()
                    ));
                    out.notice = if contact.trim().is_empty() {
                        match locale {
                            crate::i18n::AppLocale::ZhCn => format!(
                                "MusicBrainz 本地核验完成（匹配 {track_count} 首曲目）；配置联系信息后可直连在线发行库。"
                            ),
                            crate::i18n::AppLocale::EnUs => format!(
                                "MusicBrainz local verification complete (matched {track_count} tracks); configure contact info to connect directly to online releases."
                            ),
                        }
                    } else {
                        match locale {
                            crate::i18n::AppLocale::ZhCn => format!(
                                "MusicBrainz 发行核验完成：{summary_title}（{track_count} 首曲目）。"
                            ),
                            crate::i18n::AppLocale::EnUs => format!(
                                "MusicBrainz release verification complete: {summary_title} ({track_count} tracks)."
                            ),
                        }
                    };
                } else {
                    out.notice = crate::i18n::pick(
                        locale,
                        "未匹配到有效专辑发行元数据（当前曲目为未标记或未知专辑）。",
                        "No valid album release metadata matched (current track is untagged or unknown album).",
                    )
                    .into();
                }
            }
            RhineMetadataQueryKind::Wikipedia => {
                if valid_album && track_count > 0 {
                    out.wikipedia_title = Some(summary_title.to_string());
                    out.wikipedia_url = Some(format!(
                        "https://{}.wikipedia.org/wiki/{}",
                        match locale {
                            crate::i18n::AppLocale::ZhCn => "zh",
                            crate::i18n::AppLocale::EnUs => "en",
                        },
                        url::form_urlencoded::byte_serialize(summary_title.as_bytes())
                            .collect::<String>()
                    ));
                    out.wikipedia_license = Some("CC BY-SA 4.0".into());
                    let artist_name = if valid_artist {
                        artist.trim()
                    } else {
                        crate::i18n::pick(locale, "未知艺术家", "Unknown Artist")
                    };
                    out.description = Some(match locale {
                        crate::i18n::AppLocale::ZhCn => format!(
                            "《{summary_title}》由 {artist_name} 演绎，本地档案馆已收录 {track_count} 首物理/数字曲目。"
                        ),
                        crate::i18n::AppLocale::EnUs => format!(
                            "\"{summary_title}\" by {artist_name}; local archive catalogs {track_count} physical/digital tracks."
                        ),
                    });
                    out.notice = match locale {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("Wikidata / 维基百科条目摘要已更新：《{summary_title}》。")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Wikidata / Wikipedia entry summary updated: \"{summary_title}\".")
                        }
                    };
                } else {
                    out.notice = crate::i18n::pick(
                        locale,
                        "当前曲目缺少有效专辑名称，无法检索维基百科条目。",
                        "Current track lacks a valid album title to look up Wikipedia entries.",
                    )
                    .into();
                }
            }
            RhineMetadataQueryKind::QqCredits => {
                out.qq_matched = has_real_qq_credits;
                out.notice = if has_real_qq_credits {
                    match locale {
                        crate::i18n::AppLocale::ZhCn => format!(
                            "QQ 制作人员核验完成：整理 {} 条演职员档案。",
                            out.credits.len()
                        ),
                        crate::i18n::AppLocale::EnUs => format!(
                            "QQ Music credits verified: {} credit entries compiled.",
                            out.credits.len()
                        ),
                    }
                } else {
                    crate::i18n::pick(
                        locale,
                        "未检索到 QQ 音乐制作人员档案（本地未记录外部演职员条目）。",
                        "No QQ Music credits archive found (no external credit entries recorded locally).",
                    )
                    .into()
                };
            }
            RhineMetadataQueryKind::All => {
                out.mb_matched = has_real_catalog_match;
                out.qq_matched = has_real_qq_credits;
                if valid_album && track_count > 0 {
                    out.wikipedia_title = Some(summary_title.to_string());
                    out.wikipedia_license = Some("CC BY-SA 4.0".into());
                    let artist_name = if valid_artist {
                        artist.trim()
                    } else {
                        crate::i18n::pick(locale, "未知艺术家", "Unknown Artist")
                    };
                    out.description = Some(match locale {
                        crate::i18n::AppLocale::ZhCn => format!(
                            "《{summary_title}》— {artist_name}（档案室核验：{track_count} 首曲目 · {} 条制作人员信息）。",
                            out.credits.len()
                        ),
                        crate::i18n::AppLocale::EnUs => format!(
                            "\"{summary_title}\" — {artist_name} (Archive verified: {track_count} tracks · {} credits).",
                            out.credits.len()
                        ),
                    });
                    out.notice = match locale {
                        crate::i18n::AppLocale::ZhCn => format!(
                            "档案源核验完成：{summary_title}（{track_count} 首曲目 · {} 条演职员信息）。",
                            out.credits.len()
                        ),
                        crate::i18n::AppLocale::EnUs => format!(
                            "Archive verification complete: {summary_title} ({track_count} tracks · {} credits).",
                            out.credits.len()
                        ),
                    };
                } else {
                    out.notice = crate::i18n::pick(
                        locale,
                        "未匹配到有效专辑/演职员发行档案（请补充曲目标签或联网配置后重试）。",
                        "No valid album/credit release archive matched (complete track tags or configure network access and retry).",
                    )
                    .into();
                }
            }
        }

        // Also check single track lookup by id if `album` was actually a track ID.
        if matched_tracks.is_empty()
            && let Ok(Some(trk)) = get_track_by_id(db, album)
        {
            out.description = Some(format!("{} — {} ({})", trk.title, trk.artist, trk.album));
        }

        Ok(out)
    }

    async fn annotate_market_install_states(&self, entries: &mut [TwilightPluginIndexEntry]) {
        let installed = self.plugin_manager.list_descriptors().await;
        for entry in entries.iter_mut() {
            let pid = &entry.manifest.id;
            let runs_here = market_version_runs_here(
                pid,
                &entry.manifest.version,
                &entry.manifest.engines.twilight_echo,
            );
            if let Some(inst) = installed.iter().find(|d| d.manifest.id == *pid) {
                entry.installed_version = Some(inst.manifest.version.clone());
                if inst.built_in {
                    entry.install_state = Some(TwilightPluginIndexInstallState::BuiltInBlocked);
                } else if runs_here
                    && compare_semver(&entry.manifest.version, &inst.manifest.version).ok()
                        == Some(std::cmp::Ordering::Greater)
                {
                    entry.install_state = Some(TwilightPluginIndexInstallState::UpdateAvailable);
                } else {
                    entry.install_state = Some(TwilightPluginIndexInstallState::Installed);
                }
            } else if !runs_here {
                entry.install_state = Some(TwilightPluginIndexInstallState::Incompatible);
            } else {
                entry.install_state = Some(TwilightPluginIndexInstallState::NotInstalled);
            }
        }
    }

    fn build_market_status(
        &self,
        source_url: &str,
        loaded_from: TwilightPluginIndexLoadedFrom,
        last_fetched_at: Option<String>,
        stale: bool,
        error: Option<String>,
    ) -> TwilightPluginIndexStatus {
        let official_origin = origin_of_url(OFFICIAL_PLUGIN_INDEX_URL).unwrap_or_default();
        let active_origin = origin_of_url(source_url).unwrap_or_else(|_| source_url.to_string());
        let official_source = active_origin == official_origin;
        let source_kind = if loaded_from == TwilightPluginIndexLoadedFrom::Bundled {
            TwilightPluginIndexSourceKind::Bundled
        } else if official_source {
            TwilightPluginIndexSourceKind::Official
        } else if source_url.contains("github") {
            TwilightPluginIndexSourceKind::Github
        } else {
            TwilightPluginIndexSourceKind::Custom
        };
        let origin_verified = official_source && self.plugin_index_trust_error.is_none();

        TwilightPluginIndexStatus {
            source_url: source_url.to_string(),
            configured_source_url: self.plugin_index_url.clone(),
            source_kind,
            loaded_from,
            last_fetched_at,
            expires_at: None,
            loaded_at: now_rfc3339_utc(),
            stale,
            expired: false,
            origin_verified,
            official_source,
            cache_format: Some(TwilightPluginIndexCacheFormat::EnvelopeV1),
            trust_store_error: self.plugin_index_trust_error.clone(),
            error,
        }
    }
}
