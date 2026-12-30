//! Unified sandboxed plugin host (`PluginManager` + `SandboxedPluginInstance`):
//! manages on-demand `rquickjs` lifetimes, dependency DAG planning, lazy wakeups,
//! idle hibernation with loopback playback protection, `.tep` transactional installs, and RPC dispatch.

mod activation;
mod catalog;
mod health;
mod install;
mod js_runtime;
mod lifecycle;
mod providers;
mod registrations;
mod decoder;
pub use decoder::DecoderSession;
mod runtime_calls;
mod sandbox;
mod sandbox_rpc;
mod worker_ipc;

#[path = "manager_management.rs"]
mod management;
#[path = "manager_session.rs"]
mod session;

#[cfg(test)]
mod tests;

use catalog::resolve_plugin_log_path;
pub(crate) use js_runtime::{InterruptWatchdog, format_js_error};
use sandbox_rpc::WorkerRpcState;
use worker_ipc::install_worker_ipc_overrides;

use crate::error::{PluginError, Result, redact_sensitive_text};
use crate::experience::{ExperienceActionEvent, PluginExperience, normalize_experiences};
use crate::manifest::validate_plugin_manifest;
use crate::ncm::gateway::PureRustNcmGateway;
use crate::package::{
    PluginSettingsRepository, PluginStatePersistence, trial_staged_plugin_candidate,
};
use crate::proxy::ProxyAwareHttpClient;
use crate::runtime::coordinator::{
    DEFAULT_HOST_IDLE_HIBERNATE_MS, PluginHostIdleTracker, PluginRpcCoordinator, RpcCircuit,
};
use crate::runtime::host_api::async_trait_shim::{HostServices, NoopHostServices};
use crate::runtime::host_api::{
    HostApiDeps, PluginRuntimeRegistrations, install_twilight_host_api,
};
use crate::runtime::polyfills::{
    PLUGIN_LOG_DEFAULT_TAIL_BYTES, PluginModuleLoader, PluginModuleResolver, SandboxHostShared,
    clear_plugin_log, install_runtime_polyfills, read_plugin_log_tail,
};
use crate::runtime::qishui::QishuiAuthBridge;
use crate::runtime::worker_host::{
    IsolatedPluginWorker, WorkerCrashInfo, WorkerReverseBridge, WorkerReverseHostContext,
    collect_declared_secret_keys, evaluate_ephemeral_js_in_worker, locate_plugin_host_exe,
    sanitize_registrations_for_manifest,
};
use crate::runtime::worker_protocol::{
    CancelRequestScope, ReverseHostOp, WorkerInitConfig,
};
use crate::trust::hex_sha256;
use crate::types::{
    TwilightDecoderRegistration, TwilightMediaProviderRegistration, TwilightPluginDescriptor, TwilightPluginInstallPreview,
    TwilightPluginManifest, TwilightPluginSource, TwilightPluginStateRecord, TwilightPluginStatus,
    TwilightPluginType, TwilightUiContribution, inspect_manifest_compatibility,
};
use crate::version::{PluginDependencyRecord, PluginStartupPlan, plan_plugin_startup};
use rquickjs::{
    ArrayBuffer, AsyncContext, AsyncRuntime, Ctx, Function, Module, TypedArray,
    Value as JsValue,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock, broadcast, oneshot};
use tokio::task::JoinHandle;

pub const DEFAULT_JS_MEMORY_LIMIT_BYTES: usize = 128 * 1024 * 1024;
/// Decoder plugins may hold a decrypted metadata block and a read-ahead window while probing.
pub const DEFAULT_DECODER_JS_MEMORY_LIMIT_BYTES: usize = 256 * 1024 * 1024;
pub const DEFAULT_DECODER_PROCESS_MEMORY_LIMIT_BYTES: usize = 1024 * 1024 * 1024;
pub const DEFAULT_JS_STACK_SIZE_BYTES: usize = 384 * 1024;
pub const MAX_SAFE_JS_STACK_SIZE_BYTES: usize = 512 * 1024;
pub const DEFAULT_ACTIVATION_TIMEOUT_MS: u64 = 15_000;

pub(crate) fn clamp_js_stack_size_bytes(requested: usize) -> usize {
    requested.clamp(64 * 1024, MAX_SAFE_JS_STACK_SIZE_BYTES)
}
pub const DEFAULT_RPC_TIMEOUT_MS: u64 = 30_000;

pub fn memory_limit_for_manifest(manifest: &TwilightPluginManifest) -> usize {
    if manifest
        .plugin_type
        .contains(&TwilightPluginType::Decoder)
    {
        DEFAULT_DECODER_JS_MEMORY_LIMIT_BYTES
    } else {
        DEFAULT_JS_MEMORY_LIMIT_BYTES
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PluginIsolationMode {
    #[cfg_attr(debug_assertions, default)]
    Auto,
    #[cfg_attr(not(debug_assertions), default)]
    StrictWorker,
    InProcess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PluginWorkerHealthState {
    #[default]
    Stopped,
    Running,
    Hibernated,
    Crashed,
    CrashLoop,
    InProcess,
    InProcessFallback,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginWorkerDiagnostics {
    pub plugin_id: String,
    pub isolation_mode: String,
    pub health_state: PluginWorkerHealthState,
    pub pid: Option<u32>,
    pub alive: bool,
    pub crash_count: u32,
    pub restart_count: u32,
    pub last_exit_code: Option<i32>,
    pub last_error: Option<String>,
    pub last_crashed_at: Option<String>,
    pub peak_memory_bytes: Option<u64>,
    pub memory_limit_bytes: usize,
    pub circuit_open: bool,
    pub circuit_remaining_ms: u64,
    pub in_flight_rpcs: usize,
    pub queued_rpcs: usize,
    pub crash_loop_tripped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRuntimeEvent {
    pub revision: u64,
    pub plugin_id: String,
    pub kind: String,
    pub pid: Option<u32>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RpcPriority {
    High,
    #[default]
    Normal,
    Low,
}

#[derive(Debug, Clone, Default)]
pub struct ProviderCallOptions {
    pub idempotency_key: Option<String>,
    pub priority: RpcPriority,
    pub timeout_override: Option<Duration>,
    pub metadata_signal: bool,
}

// Login and cloud uploads also use the cancellable bridge. Only the caller
// knows whether a search is for the foreground, library enrichment or an MV.
#[derive(Clone, Copy)]
enum ProviderCall {
    Regular,
    Cancellable,
    Metadata,
    MovieSearch,
}

impl ProviderCall {
    fn circuit(self, method: &str) -> RpcCircuit {
        match self {
            Self::Metadata if method == "readPlaylistImportPage" => RpcCircuit::ImportPage,
            Self::Metadata => RpcCircuit::Metadata,
            Self::MovieSearch => RpcCircuit::Movie,
            _ if method == "getTrackMv" => RpcCircuit::Movie,
            _ => RpcCircuit::Plugin,
        }
    }
}

/// Options controlling an isolated `rquickjs` plugin sandbox instance.
#[derive(Clone)]
pub struct SandboxLaunchConfig {
    pub manifest: TwilightPluginManifest,
    pub plugin_root: PathBuf,
    pub data_dir: PathBuf,
    pub settings_repo: PluginSettingsRepository,
    pub http: ProxyAwareHttpClient,
    pub ncm_gateway: Option<PureRustNcmGateway>,
    pub official_ncm_login_available: bool,
    pub qishui_auth: QishuiAuthBridge,
    pub host_services: Arc<dyn HostServices>,
    pub allow_loopback_http: bool,
    pub memory_limit_bytes: usize,
    pub max_stack_size_bytes: usize,
    pub activation_timeout: Duration,
    pub rpc_timeout: Duration,
}

struct RuntimeHandles {
    async_ctx: AsyncContext,
    async_rt: AsyncRuntime,
    drive_task: JoinHandle<()>,
}

/// Live sandboxed `rquickjs` instance for a single active plugin.
pub struct SandboxedPluginInstance {
    wallpaper: Option<super::wallpaper::Catalog>,
    playlist_bridge: Option<super::playlist_bridge::Filesystem>,
    official_tickets: Option<super::official_bili::Tickets>,
    manifest: TwilightPluginManifest,
    shared: SandboxHostShared,
    coordinator: PluginRpcCoordinator,
    registrations: Arc<Mutex<PluginRuntimeRegistrations>>,
    rpc_timeout: Duration,
    interrupt_flag: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
    runtime_handles: tokio::sync::RwLock<Option<RuntimeHandles>>,
    worker_rpc_state: Arc<std::sync::Mutex<WorkerRpcState>>,
}

/// Discovered plugin catalog record managed by `PluginManager`.
#[derive(Debug, Clone)]
pub struct InstalledPluginEntry {
    pub manifest: TwilightPluginManifest,
    pub container_dir: PathBuf,
    pub root_dir: PathBuf,
    pub data_dir: PathBuf,
    pub log_path: PathBuf,
    pub state: TwilightPluginStateRecord,
    pub built_in: bool,
}

#[derive(Debug, Clone)]
pub struct PluginManagerConfig {
    pub plugins_dir: PathBuf,
    pub bundled_plugins_dir: Option<PathBuf>,
    pub data_root: PathBuf,
    pub state_file: PathBuf,
    pub host_version: String,
    pub allow_loopback_http: bool,
    pub idle_hibernate_ms: u64,
    pub official_ncm_login_available: bool,
}

#[derive(Clone)]
enum ActiveRuntimeKind {
    Worker(Arc<IsolatedPluginWorker>),
    InProcess(Arc<SandboxedPluginInstance>),
}

#[derive(Clone)]
struct ActivePluginRuntime {
    selfhost:Option<super::selfhost::Binding>,
    playlist_bridge: Option<super::playlist_bridge::Filesystem>,
    generation: u64,
    kind: ActiveRuntimeKind,
}

#[derive(Debug, Clone, Default)]
struct WorkerHealthRecord {
    isolation_mode: String,
    health_state: PluginWorkerHealthState,
    pid: Option<u32>,
    alive: bool,
    crash_count: u32,
    restart_count: u32,
    last_exit_code: Option<i32>,
    last_error: Option<String>,
    last_crashed_at: Option<String>,
    peak_memory_bytes: Option<u64>,
    memory_limit_bytes: usize,
    crash_loop_tripped: bool,
    recent_crash_instants: VecDeque<Instant>,
}

fn env_isolation_override() -> Option<PluginIsolationMode> {
    if std::env::var("TWILIGHT_PLUGIN_IN_PROCESS")
        .ok()
        .is_some_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
    {
        return Some(PluginIsolationMode::InProcess);
    }
    match std::env::var("TWILIGHT_PLUGIN_ISOLATION")
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("strict") | Some("strict-worker") | Some("worker") => {
            Some(PluginIsolationMode::StrictWorker)
        }
        Some("in-process") | Some("in_process") | Some("inprocess") => {
            Some(PluginIsolationMode::InProcess)
        }
        _ => None,
    }
}

struct PluginManagerInner {
    selfhost:super::selfhost::Authorities,
    config: PluginManagerConfig,
    http: ProxyAwareHttpClient,
    ncm_gateway: PureRustNcmGateway,
    qishui_auth: QishuiAuthBridge,
    settings_repo: PluginSettingsRepository,
    state_store: PluginStatePersistence,
    host_services: Arc<dyn HostServices>,
    installed: Arc<RwLock<BTreeMap<String, InstalledPluginEntry>>>,
    /// One lock per plugin: starting, hibernating or stopping one never delays calls to another.
    lifecycle: std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Plugins start side by side, so listings follow this order instead of who registered first.
    startup_order: RwLock<Vec<String>>,
    state_writes: Mutex<()>,
    management: Mutex<()>,
    shutting_down: AtomicBool,
    active_runtimes: Arc<Mutex<BTreeMap<String, ActivePluginRuntime>>>,
    account_calls: Mutex<BTreeMap<(String,String),Arc<RwLock<()>>>>,
    coordinators: Arc<RwLock<BTreeMap<String, PluginRpcCoordinator>>>,
    health_records: Arc<std::sync::Mutex<BTreeMap<String, WorkerHealthRecord>>>,
    wallpaper_catalog: Arc<std::sync::Mutex<Option<super::wallpaper::Catalog>>>,
    official_tickets: Arc<std::sync::Mutex<BTreeMap<String, super::official_bili::Tickets>>>,
    isolation_mode: Arc<std::sync::Mutex<PluginIsolationMode>>,
    worker_exe_override: Arc<std::sync::Mutex<Option<Option<PathBuf>>>>,
    next_generation: AtomicU64,
    runtime_revision: AtomicU64,
    runtime_events_tx: broadcast::Sender<PluginRuntimeEvent>,
    provider_index: Arc<RwLock<BTreeMap<String, TwilightMediaProviderRegistration>>>,
    provider_epoch: AtomicU64,
    provider_generations: RwLock<BTreeMap<String, u64>>,
    provider_order: Arc<RwLock<Vec<String>>>,
    decoder_index: std::sync::RwLock<Vec<TwilightDecoderRegistration>>,
    ui_contributions: Arc<RwLock<BTreeMap<String, Vec<TwilightUiContribution>>>>,
    experiences_index: Arc<RwLock<BTreeMap<String, Vec<PluginExperience>>>>,
    idle_tracker: Arc<std::sync::Mutex<PluginHostIdleTracker>>,
}

impl PluginManagerInner {
    fn emit_runtime_event(
        &self,
        plugin_id: &str,
        kind: &str,
        pid: Option<u32>,
        message: Option<String>,
    ) {
        let rev = self.runtime_revision.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.runtime_events_tx.send(PluginRuntimeEvent {
            revision: rev,
            plugin_id: plugin_id.to_string(),
            kind: kind.to_string(),
            pid,
            message: message.map(|m| redact_sensitive_text(&m)),
        });
    }

    fn effective_isolation_mode(&self) -> PluginIsolationMode {
        let configured = *self.isolation_mode.lock().unwrap();
        match configured {
            PluginIsolationMode::Auto => env_isolation_override().unwrap_or(PluginIsolationMode::Auto),
            explicit => explicit,
        }
    }

    fn resolve_worker_exe(&self) -> Option<PathBuf> {
        let ov = self.worker_exe_override.lock().unwrap().clone();
        match ov {
            Some(Some(p)) => p.is_file().then_some(p),
            Some(None) => None,
            None => locate_plugin_host_exe(),
        }
    }

    fn worker_for(&self, mode: PluginIsolationMode) -> Result<Option<PathBuf>> {
        match mode {
            PluginIsolationMode::InProcess => Ok(None),
            PluginIsolationMode::Auto => Ok(self.resolve_worker_exe()),
            PluginIsolationMode::StrictWorker => self.resolve_worker_exe().map(Some).ok_or_else(|| {
                PluginError::Runtime(
                    "twilight-plugin-host executable not found in StrictWorker isolation mode; repair the Twilight Echo installation and retry".into(),
                )
            }),
        }
    }

    fn lifecycle_lock(&self, plugin_id: &str) -> Arc<Mutex<()>> {
        let mut locks = self.lifecycle.lock().unwrap();
        locks.entry(plugin_id.to_string()).or_default().clone()
    }

    async fn persist_states(&self) -> Result<()> {
        // Concurrent starts must not let an older snapshot overwrite a newer one.
        let _write = self.state_writes.lock().await;
        let map: BTreeMap<String, TwilightPluginStateRecord> = self
            .installed
            .read()
            .await
            .iter()
            .map(|(k, v)| (k.clone(), v.state.clone()))
            .collect();
        self.state_store.save(&map)
    }
}

/// Top-level Zero-WebView2 plugin host orchestrator owning discovery, DAG startup,
/// lazy on-demand `rquickjs` runtimes (out-of-process worker or fallback), idle hibernation,
/// NCM gateway, and `.tep` updates.
pub struct PluginManager {
    inner: Arc<PluginManagerInner>,
    idle_task: std::sync::Mutex<Option<JoinHandle<()>>>,
}

impl Drop for PluginManager {
    fn drop(&mut self) {
        if let Some(h) = self.idle_task.lock().unwrap().take() {
            h.abort();
        }
        if let Ok(mut guard) = self.inner.active_runtimes.try_lock() {
            guard.clear();
        }
    }
}

impl PluginManager {
    /// Cheap, synchronous sample for the native backdrop. Lock contention retains the prior state.
    pub fn wallpaper_snapshot(&self) -> Option<Option<super::wallpaper::Clip>> {
        let guard = self.inner.wallpaper_catalog.try_lock().ok()?;
        Some(guard.as_ref().and_then(|w| w.clip()))
    }
    pub fn wallpaper_page_snapshot(&self)->Option<Option<super::wallpaper::Page>> {
        let guard=self.inner.wallpaper_catalog.try_lock().ok()?;
        Some(guard.as_ref().and_then(|w|w.page()))
    }

    pub fn new(
        config: PluginManagerConfig,
        http: ProxyAwareHttpClient,
        ncm_gateway: PureRustNcmGateway,
        host_services: Option<Arc<dyn HostServices>>,
    ) -> Self {
        let settings_repo = PluginSettingsRepository::new(config.data_root.join("settings"));
        let state_store = PluginStatePersistence::new(&config.state_file);
        let idle_tracker = PluginHostIdleTracker::new(
            config.idle_hibernate_ms.max(DEFAULT_HOST_IDLE_HIBERNATE_MS),
            0,
        );
        let qishui_auth =
            QishuiAuthBridge::with_quickjs_backend(http.clone(), config.allow_loopback_http);
        let (runtime_events_tx, _) = broadcast::channel(128);

        let inner = Arc::new(PluginManagerInner {
            selfhost:super::selfhost::Authorities::new(config.data_root.join("native-selfhost-authority")),
            config,
            http,
            ncm_gateway,
            qishui_auth,
            settings_repo,
            state_store,
            host_services: host_services.unwrap_or_else(|| Arc::new(NoopHostServices)),
            installed: Arc::new(RwLock::new(BTreeMap::new())),
            lifecycle: Default::default(),
            startup_order: RwLock::new(Vec::new()),
            state_writes: Mutex::new(()),
            management: Mutex::new(()),
            shutting_down: AtomicBool::new(false),
            active_runtimes: Arc::new(Mutex::new(BTreeMap::new())),
            account_calls: Mutex::new(BTreeMap::new()),
            coordinators: Arc::new(RwLock::new(BTreeMap::new())),
            health_records: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
            wallpaper_catalog: Arc::new(std::sync::Mutex::new(None)),
            official_tickets: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
            isolation_mode: Arc::new(std::sync::Mutex::new(PluginIsolationMode::default())),
            worker_exe_override: Arc::new(std::sync::Mutex::new(None)),
            next_generation: AtomicU64::new(1),
            runtime_revision: AtomicU64::new(1),
            runtime_events_tx,
            provider_index: Arc::new(RwLock::new(BTreeMap::new())),
            provider_epoch: AtomicU64::new(1),
            provider_generations: RwLock::new(BTreeMap::new()),
            provider_order: Arc::new(RwLock::new(Vec::new())),
            decoder_index: Default::default(),
            ui_contributions: Arc::new(RwLock::new(BTreeMap::new())),
            experiences_index: Arc::new(RwLock::new(BTreeMap::new())),
            idle_tracker: Arc::new(std::sync::Mutex::new(idle_tracker)),
        });

        let idle_task = if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let weak: Weak<PluginManagerInner> = Arc::downgrade(&inner);
            Some(handle.spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(15));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                interval.tick().await;
                loop {
                    interval.tick().await;
                    let Some(strong) = weak.upgrade() else {
                        break;
                    };
                    let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
                    let _ = strong.hibernate_idle_plugins_internal(now_ms).await;
                }
            }))
        } else {
            None
        };

        Self {
            inner,
            idle_task: std::sync::Mutex::new(idle_task),
        }
    }

    pub fn with_isolation_mode(self, mode: PluginIsolationMode) -> Self {
        self.set_isolation_mode(mode);
        self
    }

    pub fn set_isolation_mode(&self, mode: PluginIsolationMode) {
        *self.inner.isolation_mode.lock().unwrap() = mode;
    }

    pub fn isolation_mode(&self) -> PluginIsolationMode {
        *self.inner.isolation_mode.lock().unwrap()
    }

    pub fn with_worker_exe_override(self, exe: Option<PathBuf>) -> Self {
        self.set_worker_exe_override(exe);
        self
    }

    pub fn set_worker_exe_override(&self, exe: Option<PathBuf>) {
        *self.inner.worker_exe_override.lock().unwrap() = Some(exe);
    }

    pub fn runtime_revision(&self) -> u64 {
        self.inner.runtime_revision.load(Ordering::Acquire)
    }

    pub fn subscribe_runtime_events(&self) -> broadcast::Receiver<PluginRuntimeEvent> {
        self.inner.runtime_events_tx.subscribe()
    }

    pub fn ncm_gateway(&self) -> &PureRustNcmGateway {
        &self.inner.ncm_gateway
    }

    pub fn settings_repository(&self) -> &PluginSettingsRepository {
        &self.inner.settings_repo
    }

    pub fn qishui_auth(&self) -> &QishuiAuthBridge {
        &self.inner.qishui_auth
    }

    pub fn set_qqmusic_official_sign_in(
        &self,
        handler: Option<crate::runtime::qishui::QqMusicOfficialSignIn>,
    ) {
        self.inner.qishui_auth.set_qqmusic_official_sign_in(handler);
    }

    async fn get_active_runtime(&self, plugin_id: &str) -> Result<ActivePluginRuntime> {
        self.ensure_plugin_active(plugin_id).await?;
        self.inner
            .active_runtimes
            .lock()
            .await
            .get(plugin_id)
            .cloned()
            .ok_or_else(|| PluginError::Runtime(format!("plugin `{plugin_id}` is not active")))
    }
}
