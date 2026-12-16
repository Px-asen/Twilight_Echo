//! Unified sandboxed plugin host (`PluginManager` + `SandboxedPluginInstance`):
//! manages on-demand `rquickjs` lifetimes, dependency DAG planning, lazy wakeups,
//! idle hibernation with loopback playback protection, `.tep` transactional installs, and RPC dispatch.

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
    TwilightMediaProviderRegistration, TwilightPluginDescriptor, TwilightPluginInstallPreview,
    TwilightPluginManifest, TwilightPluginSource, TwilightPluginStateRecord, TwilightPluginStatus,
    TwilightPluginType, TwilightUiContribution, inspect_official_plugin_compatibility,
};
use crate::version::{PluginDependencyRecord, PluginStartupPlan, plan_plugin_startup};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use rquickjs::promise::Promised;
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
pub const DEFAULT_JS_STACK_SIZE_BYTES: usize = 384 * 1024;
pub const MAX_SAFE_JS_STACK_SIZE_BYTES: usize = 512 * 1024;
pub const DEFAULT_ACTIVATION_TIMEOUT_MS: u64 = 15_000;

pub(crate) fn clamp_js_stack_size_bytes(requested: usize) -> usize {
    requested.clamp(64 * 1024, MAX_SAFE_JS_STACK_SIZE_BYTES)
}
pub const DEFAULT_RPC_TIMEOUT_MS: u64 = 30_000;
const CRASH_LOOP_WINDOW: Duration = Duration::from_secs(60);
const CRASH_LOOP_THRESHOLD: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PluginIsolationMode {
    #[default]
    Auto,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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
            Self::Metadata => RpcCircuit::Metadata,
            Self::MovieSearch => RpcCircuit::Movie,
            _ if method == "getTrackMv" => RpcCircuit::Movie,
            _ => RpcCircuit::Plugin,
        }
    }
}

/// Dropping a metadata RPC notifies only that invocation. Other requests in the same
/// plugin keep their slots and transports.
struct MetadataRpcGuard {
    ctx: AsyncContext,
    shared: SandboxHostShared,
    id: u64,
    armed: bool,
}
impl Drop for MetadataRpcGuard {
    fn drop(&mut self) {
        if self.armed {
            let ctx = self.ctx.clone();
            let shared = self.shared.clone();
            let id = self.id;
            tokio::spawn(async move {
                shared.pending_rpcs.lock().await.remove(&id);
                ctx.with(|c| {
                    if let Ok(i) = c
                        .globals()
                        .get::<_, rquickjs::Object>("__twilight_internal")
                        && let Ok(f) = i.get::<_, Function>("__cancelMetadataProvider")
                    {
                        let _ = f.call::<_, ()>((id,));
                    }
                })
                .await;
            });
        }
    }
}
struct ActiveCall<'a>(&'a std::sync::Mutex<PluginHostIdleTracker>, &'a str);
impl Drop for ActiveCall<'_> {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap()
            .end_rpc(self.1, chrono::Utc::now().timestamp_millis().max(0) as u64);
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

/// OS-thread deadline watchdog that flips QuickJS's interrupt handler even if synchronous JS
/// loops block the caller Tokio worker thread without yielding.
pub(crate) struct InterruptWatchdog {
    cancel: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    timed_out: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl InterruptWatchdog {
    pub(crate) fn arm(
        interrupt_flag: Arc<AtomicBool>,
        shutting_down: Arc<AtomicBool>,
        timeout: Duration,
    ) -> Self {
        Self::arm_inner(interrupt_flag, shutting_down, timeout, true)
    }

    pub(crate) fn arm_deferred_clear(
        interrupt_flag: Arc<AtomicBool>,
        shutting_down: Arc<AtomicBool>,
        timeout: Duration,
    ) -> Self {
        Self::arm_inner(interrupt_flag, shutting_down, timeout, false)
    }

    fn arm_inner(
        interrupt_flag: Arc<AtomicBool>,
        shutting_down: Arc<AtomicBool>,
        timeout: Duration,
        clear_on_arm: bool,
    ) -> Self {
        if clear_on_arm && !shutting_down.load(Ordering::SeqCst) {
            interrupt_flag.store(false, Ordering::SeqCst);
        }
        let cancel = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let timed_out = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let timed_out_bg = timed_out.clone();
        let handle = std::thread::spawn(move || {
            let (lock, cv) = &*cancel_bg;
            let Ok(mut done) = lock.lock() else {
                return;
            };
            let deadline = std::time::Instant::now() + timeout;
            while !*done {
                let rem = deadline.saturating_duration_since(std::time::Instant::now());
                if rem.is_zero() {
                    timed_out_bg.store(true, Ordering::SeqCst);
                    interrupt_flag.store(true, Ordering::SeqCst);
                    break;
                }
                let Ok((guard, wait_res)) = cv.wait_timeout(done, rem) else {
                    break;
                };
                done = guard;
                if wait_res.timed_out() && !*done {
                    timed_out_bg.store(true, Ordering::SeqCst);
                    interrupt_flag.store(true, Ordering::SeqCst);
                    break;
                }
            }
        });
        Self {
            cancel,
            timed_out,
            handle: Some(handle),
        }
    }

    pub(crate) fn is_timed_out(&self) -> bool {
        self.timed_out.load(Ordering::SeqCst)
    }
}

impl Drop for InterruptWatchdog {
    fn drop(&mut self) {
        let (lock, cv) = &*self.cancel;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cv.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[derive(Default)]
struct WorkerRpcState {
    alias_map: HashMap<u64, (u64, Arc<AtomicBool>)>,
    current_ctx_rpc: Option<u64>,
    cancelled_order: VecDeque<u64>,
    cancelled_set: HashSet<u64>,
}

impl WorkerRpcState {
    fn record_early_cancel(&mut self, worker_rpc_id: u64) {
        if self.cancelled_set.insert(worker_rpc_id) {
            self.cancelled_order.push_back(worker_rpc_id);
            while self.cancelled_order.len() > 1024 {
                if let Some(old) = self.cancelled_order.pop_front() {
                    self.cancelled_set.remove(&old);
                }
            }
        }
    }

    fn bind_or_take_cancel(
        &mut self,
        worker_rpc_id: u64,
        rpc_id: u64,
        cancel_flag: Arc<AtomicBool>,
    ) -> bool {
        if self.cancelled_set.remove(&worker_rpc_id) {
            return false;
        }
        self.alias_map.insert(worker_rpc_id, (rpc_id, cancel_flag));
        true
    }
}

struct WorkerRpcAliasGuard<'a> {
    state: &'a std::sync::Mutex<WorkerRpcState>,
    worker_rpc_id: Option<u64>,
}

impl Drop for WorkerRpcAliasGuard<'_> {
    fn drop(&mut self) {
        if let Some(wid) = self.worker_rpc_id {
            self.state.lock().unwrap().alias_map.remove(&wid);
        }
    }
}

struct ActiveCtxRpcGuard<'a> {
    state: &'a std::sync::Mutex<WorkerRpcState>,
    rpc_id: u64,
    interrupt_flag: &'a AtomicBool,
    shutting_down: &'a AtomicBool,
}

impl Drop for ActiveCtxRpcGuard<'_> {
    fn drop(&mut self) {
        {
            let mut st = self.state.lock().unwrap();
            if st.current_ctx_rpc == Some(self.rpc_id) {
                st.current_ctx_rpc = None;
            }
        }
        if !self.shutting_down.load(Ordering::SeqCst) {
            self.interrupt_flag.store(false, Ordering::SeqCst);
        }
    }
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

impl SandboxedPluginInstance {
    /// Spawns an isolated `rquickjs` runtime, injects Twilight v4 host APIs + polyfills,
    /// loads the plugin's ESM or CJS entrypoint, and awaits `activate(context)`.
    pub async fn start_and_activate(cfg: SandboxLaunchConfig) -> Result<Self> {
        Self::start_and_activate_with_log_path(cfg, None).await
    }

    /// Spawns an isolated `rquickjs` runtime with optional rotating disk log path persistence.
    pub async fn start_and_activate_with_log_path(
        cfg: SandboxLaunchConfig,
        log_path: Option<PathBuf>,
    ) -> Result<Self> {
        Self::start_and_activate_internal(cfg, log_path, None).await
    }

    /// Spawns an isolated `rquickjs` runtime inside the `twilight-plugin-host` worker process,
    /// overriding host-privileged and network JS bridges to forward over reverse-RPC.
    pub async fn start_and_activate_for_worker(
        cfg: SandboxLaunchConfig,
        log_path: Option<PathBuf>,
        bridge: Arc<WorkerReverseBridge>,
    ) -> Result<Self> {
        Self::start_and_activate_internal(cfg, log_path, Some(bridge)).await
    }

    async fn start_and_activate_internal(
        cfg: SandboxLaunchConfig,
        log_path: Option<PathBuf>,
        worker_bridge: Option<Arc<WorkerReverseBridge>>,
    ) -> Result<Self> {
        let rt = AsyncRuntime::new().map_err(|e| PluginError::Runtime(e.to_string()))?;
        rt.set_memory_limit(cfg.memory_limit_bytes).await;
        rt.set_max_stack_size(clamp_js_stack_size_bytes(cfg.max_stack_size_bytes))
            .await;

        let interrupt_flag = Arc::new(AtomicBool::new(false));
        let shutting_down = Arc::new(AtomicBool::new(false));
        let flag_for_qjs = interrupt_flag.clone();
        rt.set_interrupt_handler(Some(Box::new(move || flag_for_qjs.load(Ordering::Relaxed))))
            .await;

        let resolver = PluginModuleResolver::new(cfg.plugin_root.clone())?;
        let mut loader = PluginModuleLoader::new(cfg.plugin_root.clone())?;
        loader.adapted_entry = match cfg.manifest.id.as_str() {
            "com.twilightecho.provider.bilibili" => super::official_bili::entry(&cfg.manifest, &cfg.plugin_root)?,
            "com.twilightecho.provider.qqmusic" => super::official_qq::entry(&cfg.manifest, &cfg.plugin_root)?,
            "com.twilightecho.provider.ytmusic" => super::official_youtube::entry(&cfg.manifest, &cfg.plugin_root)?,
            "com.twilightecho.provider.kugou" => super::official_kugou::entry(&cfg.manifest, &cfg.plugin_root)?,
            _ => None,
        };
        loader.wallpaper_entry = super::wallpaper::entry(&cfg.manifest, &cfg.plugin_root)?;
        loader.playlist_bridge_entry = super::playlist_bridge::entry(&cfg.manifest, &cfg.plugin_root)?;
        let has_playlist_bridge = loader.playlist_bridge_entry.is_some();
        let playlist_bridge = if has_playlist_bridge && worker_bridge.is_none() {
            Some(super::playlist_bridge::Filesystem::from_settings(&cfg.settings_repo)?)
        } else { None };
        let wallpaper = if worker_bridge.is_some() {
            None
        } else {
            loader
                .wallpaper_entry
                .as_ref()
                .map(|_| super::wallpaper::Catalog::with_runtime(cfg.http.uses_offline_fixtures(), &cfg.data_dir, &cfg.plugin_root))
        };
        let has_wallpaper = loader.wallpaper_entry.is_some();
        let provider_scope = loader.adapted_entry.as_ref().map(|e| e.provider);
        let official_tickets = if worker_bridge.is_some() {
            None
        } else {
            loader
                .adapted_entry
                .as_ref()
                .map(|_| super::official_bili::Tickets::default())
        };
        let has_tickets = loader.adapted_entry.is_some();
        rt.set_loader(resolver, loader).await;

        let ctx = AsyncContext::full(&rt)
            .await
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let drive_task = tokio::spawn(rt.drive());

        let registrations = Arc::new(Mutex::new(PluginRuntimeRegistrations::default()));
        #[cfg(any(test,feature="provider-fixtures"))]
        let offline_qishui=cfg.manifest.id==crate::types::QISHUI_PLUGIN_ID && cfg.http.uses_offline_fixtures();
        let shared = SandboxHostShared {
            plugin_id: cfg.manifest.id.clone(),
            plugin_root: cfg.plugin_root.clone(),
            log_path,
            log_write_lock: Arc::new(std::sync::Mutex::new(())),
            permissions: Arc::new(cfg.manifest.permissions.iter().copied().collect()),
            http: {
                let http=cfg.http;
                #[cfg(any(test,feature="provider-fixtures"))]
                let http=if offline_qishui{http.for_offline_qishui()}else{http};
                if let Some(p)=provider_scope{http.with_provider_scope(p)}else{http}
            },
            allow_loopback_http: cfg.allow_loopback_http,
            next_id: Arc::new(AtomicU64::new(1)),
            timer_tasks: Arc::new(Mutex::new(Default::default())),
            fetch_bodies: Default::default(),
            fetch_aborts: Arc::new(Mutex::new(Default::default())),
            ws_senders: Arc::new(Mutex::new(Default::default())),
            pending_rpcs: Arc::new(Mutex::new(Default::default())),
            logs: Arc::new(Mutex::new(Vec::new())),
            ctx_holder: Arc::new(Mutex::new(Some(ctx.clone()))),
        };

        let host_deps = HostApiDeps {
            manifest: cfg.manifest.clone(),
            data_dir: cfg.data_dir,
            settings_repo: cfg.settings_repo,
            ncm_gateway: cfg.ncm_gateway,
            official_ncm_login_available: cfg.official_ncm_login_available,
            qishui_auth: cfg.qishui_auth,
            host_services: cfg.host_services,
            registrations: registrations.clone(),
        };

        let init_res: Result<()> = ctx
            .with(|c| {
                install_runtime_polyfills(&c, shared.clone())?;
                if let (Some(t), Some(p)) = (&official_tickets, provider_scope) {
                    t.install(&c, shared.http.clone(), p)?;
                } else if worker_bridge.is_some()
                    && let Some(p) = provider_scope
                    && p == super::official_transport::Provider::QqMusic
                {
                    super::official_qq::install(&c)?;
                } else if worker_bridge.is_some()
                    && provider_scope == Some(super::official_transport::Provider::Kugou)
                {
                    super::official_kugou::install(&c)?;
                } else if worker_bridge.is_some()
                    && provider_scope == Some(super::official_transport::Provider::YoutubeMusic)
                {
                    super::official_youtube::install(&c)?;
                } else if worker_bridge.is_some()
                    && let Some(p) = provider_scope
                    && p == super::official_transport::Provider::Bilibili
                {
                    // Re-use Tickets::install on a dummy local Tickets just to install `__twilight_bili_image`,
                    // then override `__twilight_issue_provider_audio` right below.
                    super::official_bili::Tickets::default().install(&c, shared.http.clone(), p)?;
                }
                if let Some(w) = &wallpaper {
                    w.install(&c)?;
                }
                if let Some(filesystem) = &playlist_bridge {
                    filesystem.install(&c)?;
                } else if has_playlist_bridge {
                    super::playlist_bridge::install_codecs(&c)?;
                }
                if worker_bridge.is_none() && provider_scope == Some(super::official_transport::Provider::Kugou) {
                    super::official_kugou::external::install(&c,shared.clone(),host_deps.settings_repo.clone())?;
                }
                install_twilight_host_api(&c, shared.clone(), host_deps)?;
                if let Some(ref bridge) = worker_bridge {
                    install_worker_ipc_overrides(
                        &c,
                        bridge,
                        has_tickets,
                        has_wallpaper,
                        has_playlist_bridge,
                        provider_scope == Some(super::official_transport::Provider::Kugou),
                    )?;
                }
                Ok(())
            })
            .await;

        if let Err(err) = init_res {
            shared.shutdown_background_tasks().await;
            *shared.ctx_holder.lock().await = None;
            drive_task.abort();
            return Err(err);
        }

        let coordinator = PluginRpcCoordinator::new(cfg.manifest.id.clone());
        let instance = Self {
            wallpaper,
            playlist_bridge,
            official_tickets,
            manifest: cfg.manifest.clone(),
            shared,
            coordinator,
            registrations,
            rpc_timeout: cfg.rpc_timeout,
            interrupt_flag,
            shutting_down,
            runtime_handles: tokio::sync::RwLock::new(Some(RuntimeHandles {
                async_ctx: ctx,
                async_rt: rt,
                drive_task,
            })),
            worker_rpc_state: Arc::new(std::sync::Mutex::new(WorkerRpcState::default())),
        };

        if let Some(main_rel) = cfg.manifest.main.as_deref()
            && let Err(err) = instance
                .evaluate_and_activate_entry(main_rel, cfg.activation_timeout)
                .await
        {
            instance.shutdown().await;
            return Err(err);
        }

        Ok(instance)
    }

    async fn clone_async_ctx(&self) -> Result<AsyncContext> {
        let guard = self.runtime_handles.read().await;
        guard
            .as_ref()
            .map(|h| h.async_ctx.clone())
            .ok_or_else(|| PluginError::Runtime("plugin runtime is hibernated or stopped".into()))
    }

    async fn evaluate_and_activate_entry(&self, main_rel: &str, timeout: Duration) -> Result<()> {
        let entry_path = self.shared.plugin_root.join(main_rel);
        let entry_source = fs::read_to_string(&entry_path).map_err(|e| {
            PluginError::NotFound(format!(
                "failed reading plugin entry `{}`: {e}",
                entry_path.display()
            ))
        })?;
        let is_esm = is_esm_entrypoint(main_rel, &entry_source);

        let rpc_id = self
            .shared
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.shared.pending_rpcs.lock().await.insert(rpc_id, tx);

        let ctx = self.clone_async_ctx().await?;
        let _watchdog = if !self.shutting_down.load(Ordering::SeqCst) {
            Some(InterruptWatchdog::arm(
                self.interrupt_flag.clone(),
                self.shutting_down.clone(),
                timeout,
            ))
        } else {
            None
        };

        let main_rel_owned = main_rel.replace('\\', "/");
        let sync_res: Result<()> = ctx
            .with(|c| {
                let attach_reject: Function = c
                    .eval("(p, id) => Promise.resolve(p).catch(e => globalThis.__twilight_rpc_reject(id, e && e.stack ? e.stack : String(e)))")
                    .map_err(|e| PluginError::Runtime(format!("harness compile error: {e}")))?;

                if is_esm {
                    let harness = format!(
                        "import * as __mod from './{main_rel_owned}';\n\
                         const __exp = (__mod && __mod.default !== undefined) ? __mod.default : __mod;\n\
                         await globalThis.__twilight_internal.__activatePlugin({rpc_id}, __exp);"
                    );
                    let promise_res = Module::evaluate(c.clone(), "plugin://__entry_harness__.mjs", harness);
                    match promise_res {
                        Ok(promise) => {
                            let _: JsValue = attach_reject
                                .call((promise, rpc_id))
                                .map_err(|e| PluginError::Runtime(format_js_error(&c, e)))?;
                        }
                        Err(e) => {
                            return Err(PluginError::Runtime(format_js_error(&c, e)));
                        }
                    }
                } else {
                    let cjs_boot = format!(
                        "const __mod = globalThis.require('./{main_rel_owned}');\n\
                         const __exp = (__mod && __mod.default !== undefined) ? __mod.default : __mod;\n\
                         const __p = globalThis.__twilight_internal.__activatePlugin({rpc_id}, __exp);\n\
                         Promise.resolve(__p).catch(e => globalThis.__twilight_rpc_reject({rpc_id}, e && e.stack ? e.stack : String(e)));"
                    );
                    let res: std::result::Result<(), rquickjs::Error> = c.eval(cjs_boot);
                    if let Err(e) = res {
                        return Err(PluginError::Runtime(format_js_error(&c, e)));
                    }
                }

                while c.execute_pending_job() {}
                Ok(())
            })
            .await;

        if let Err(err) = sync_res {
            self.shared.pending_rpcs.lock().await.remove(&rpc_id);
            if self.interrupt_flag.load(Ordering::SeqCst) {
                return Err(PluginError::Timeout(format!(
                    "plugin `{}` activation exceeded {}ms CPU/wall timeout (interrupted)",
                    self.manifest.id,
                    timeout.as_millis()
                )));
            }
            return Err(err);
        }

        let outcome = tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| {
                self.interrupt_flag.store(true, Ordering::SeqCst);
                PluginError::Timeout(format!(
                    "plugin `{}` activation timed out after {}ms",
                    self.manifest.id,
                    timeout.as_millis()
                ))
            })?
            .map_err(|_| PluginError::Runtime("activation RPC channel dropped".into()))?;

        outcome.map(|_| ())
    }

    pub fn coordinator(&self) -> &PluginRpcCoordinator {
        &self.coordinator
    }

    pub async fn registrations(&self) -> PluginRuntimeRegistrations {
        self.registrations.lock().await.clone()
    }

    pub async fn logs(&self) -> Vec<String> {
        self.shared.logs.lock().await.clone()
    }

    /// Invokes a registered media provider method inside JS under RPC concurrency/circuit guards.
    pub async fn invoke_provider_method(
        &self,
        provider_id: &str,
        method: &str,
        args: &[Value],
        idempotency_key: Option<&str>,
    ) -> Result<Value> {
        let provider_owned = provider_id.to_string();
        let method_owned = method.to_string();
        let args_json = serde_json::to_string(args)?;

        self.coordinator
            .execute_scoped(ProviderCall::Regular.circuit(method), idempotency_key, || async {
                self.call_js_bridge(
                    "__invokeProvider",
                    json!([provider_owned, method_owned, args_json]),
                )
                .await
            })
            .await
    }

    /// Invokes a plugin-registered command (`context.twilight.commands.register`).
    pub async fn invoke_command(&self, command_id: &str, args: &[Value]) -> Result<Value> {
        if command_id=="we.settings.save" && let Some(w)=&self.wallpaper && let Some(dir)=args.first().and_then(|v|v["extraDir"].as_str()) { w.authorize(dir)?; }
        if command_id == "plfile.settings" && let Some(filesystem) = &self.playlist_bridge {
            filesystem.authorize_command(args)?;
        }
        let cmd = command_id.to_string();
        let args_json = serde_json::to_string(args)?;
        self.coordinator
            .execute(None, || async {
                self.call_js_bridge("__invokeCommand", json!([cmd, args_json]))
                    .await
            })
            .await
    }

    /// Delivers a declarative GPUI UI interaction back to the plugin's `onExperienceAction` handler.
    pub async fn dispatch_experience_action(&self, event: &ExperienceActionEvent) -> Result<Value> {
        let exp_id = event.experience_id.clone();
        let ev_json = serde_json::to_string(event)?;
        self.coordinator
            .execute(None, || async {
                self.call_js_bridge("__invokeExperienceAction", json!([exp_id, ev_json]))
                    .await
            })
            .await
    }

    /// Delivers an experience bridge RPC request to handlers registered via `twilight.experience.onRequest`.
    pub async fn invoke_experience_request(&self, request: &Value) -> Result<Value> {
        let req_json = serde_json::to_string(request)?;
        self.coordinator
            .execute(None, || async {
                self.call_js_bridge("__invokeExperienceRequest", json!(["", req_json]))
                    .await
            })
            .await
    }

    /// Broadcasts a host event (e.g. `player:stateChange`) into the active JS context cleanly.
    pub async fn emit_host_event(&self, event: &str, payload: &Value) -> Result<()> {
        let Ok(ctx) = self.clone_async_ctx().await else {
            return Ok(());
        };
        let ev_s = event.to_string();
        let payload_s = payload.to_string();
        ctx.with(|c| {
            let internal: rquickjs::Object = c
                .globals()
                .get("__twilight_internal")
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            let func: Function = internal
                .get("__dispatchHostEvent")
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            func.call::<_, ()>((ev_s, payload_s))
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            while c.execute_pending_job() {}
            Ok(())
        })
        .await
    }

    pub async fn call_js_bridge_for_worker(
        &self,
        worker_rpc_id: u64,
        bridge_fn_name: &str,
        params_arr: Value,
        timeout_override: Option<Duration>,
    ) -> Result<Value> {
        self.call_js_bridge_inner(
            Some(worker_rpc_id),
            bridge_fn_name,
            params_arr,
            timeout_override,
        )
        .await
    }

    pub async fn eval_js(&self, source: &str, timeout: Duration) -> Result<Value> {
        self.eval_js_inner(None, source, timeout).await
    }

    pub async fn eval_js_for_worker(
        &self,
        worker_rpc_id: u64,
        source: &str,
        timeout: Duration,
    ) -> Result<Value> {
        self.eval_js_inner(Some(worker_rpc_id), source, timeout)
            .await
    }

    pub fn mark_worker_rpc_cancelled(&self, worker_rpc_id: u64) {
        let mut st = self.worker_rpc_state.lock().unwrap();
        if let Some((rpc_id, cancel_flag)) = st.alias_map.get(&worker_rpc_id).cloned() {
            cancel_flag.store(true, Ordering::SeqCst);
            if st.current_ctx_rpc == Some(rpc_id) {
                self.interrupt_flag.store(true, Ordering::SeqCst);
            }
        } else {
            st.record_early_cancel(worker_rpc_id);
        }
    }

    async fn eval_js_inner(
        &self,
        worker_rpc_id: Option<u64>,
        source: &str,
        timeout: Duration,
    ) -> Result<Value> {
        let ctx = self.clone_async_ctx().await?;
        let rpc_id = self
            .shared
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let call_cancelled = Arc::new(AtomicBool::new(false));
        let (tx, rx) = oneshot::channel();
        self.shared.pending_rpcs.lock().await.insert(rpc_id, tx);
        if let Some(wid) = worker_rpc_id
            && !self.worker_rpc_state.lock().unwrap().bind_or_take_cancel(
                wid,
                rpc_id,
                Arc::clone(&call_cancelled),
            )
        {
            self.shared.pending_rpcs.lock().await.remove(&rpc_id);
            return Err(PluginError::Aborted("RPC cancelled by host".into()));
        }
        let _alias_guard = WorkerRpcAliasGuard {
            state: &self.worker_rpc_state,
            worker_rpc_id,
        };

        let watchdog = if !self.shutting_down.load(Ordering::SeqCst) {
            Some(InterruptWatchdog::arm_deferred_clear(
                self.interrupt_flag.clone(),
                self.shutting_down.clone(),
                timeout,
            ))
        } else {
            None
        };

        let src_json = serde_json::to_string(source)?;
        let script = format!(
            "(function() {{\n\
                const __reject = (e) => {{\n\
                    try {{\n\
                        globalThis.__twilight_rpc_reject({rpc_id}, e && e.stack ? e.stack : String(e));\n\
                    }} catch (_) {{\n\
                        globalThis.__twilight_rpc_reject({rpc_id}, 'JS evaluation failed');\n\
                    }}\n\
                }};\n\
                try {{\n\
                    const __val = (0, eval)({src_json});\n\
                    Promise.resolve(__val).then((v) => {{\n\
                        const __json = JSON.stringify({{ value: v === undefined ? null : v }});\n\
                        globalThis.__twilight_rpc_resolve({rpc_id}, __json);\n\
                    }}).catch(__reject);\n\
                }} catch (e) {{\n\
                    __reject(e);\n\
                }}\n\
            }})();"
        );

        let dispatch_res: Result<()> = ctx
            .with(|c| {
                {
                    let mut st = self.worker_rpc_state.lock().unwrap();
                    if call_cancelled.load(Ordering::SeqCst) {
                        return Err(PluginError::Aborted("RPC cancelled by host".into()));
                    }
                    st.current_ctx_rpc = Some(rpc_id);
                }
                let _ctx_guard = ActiveCtxRpcGuard {
                    state: &self.worker_rpc_state,
                    rpc_id,
                    interrupt_flag: &self.interrupt_flag,
                    shutting_down: &self.shutting_down,
                };
                if !self.shutting_down.load(Ordering::SeqCst) {
                    self.interrupt_flag.store(false, Ordering::SeqCst);
                }
                if call_cancelled.load(Ordering::SeqCst) {
                    return Err(PluginError::Aborted("RPC cancelled by host".into()));
                }
                if watchdog.as_ref().is_some_and(|w| w.is_timed_out()) {
                    return Err(PluginError::Timeout(format!(
                        "plugin `{}` eval exceeded {}ms CPU/wall timeout (interrupted)",
                        self.manifest.id,
                        timeout.as_millis()
                    )));
                }
                let res: std::result::Result<(), rquickjs::Error> = c.eval(script);
                if let Err(e) = res {
                    return Err(PluginError::Runtime(format_js_error(&c, e)));
                }
                while c.execute_pending_job() {}
                Ok(())
            })
            .await;

        if let Err(err) = dispatch_res {
            self.shared.pending_rpcs.lock().await.remove(&rpc_id);
            if call_cancelled.load(Ordering::SeqCst) {
                return Err(PluginError::Aborted("RPC cancelled by host".into()));
            }
            if watchdog.as_ref().is_some_and(|w| w.is_timed_out())
                || self.interrupt_flag.load(Ordering::SeqCst)
            {
                return Err(PluginError::Timeout(format!(
                    "plugin `{}` eval exceeded {}ms CPU/wall timeout (interrupted)",
                    self.manifest.id,
                    timeout.as_millis()
                )));
            }
            return Err(err);
        }

        let outcome = tokio::time::timeout(timeout, rx).await;
        if call_cancelled.load(Ordering::SeqCst) {
            return Err(PluginError::Aborted("RPC cancelled by host".into()));
        }
        let raw_json = outcome
            .map_err(|_| {
                self.interrupt_flag.store(true, Ordering::SeqCst);
                PluginError::Timeout(format!(
                    "plugin `{}` eval timed out after {}ms",
                    self.manifest.id,
                    timeout.as_millis()
                ))
            })?
            .map_err(|_| PluginError::Runtime("eval RPC channel closed".into()))??;

        let wrapper: Value = serde_json::from_str(&raw_json)?;
        Ok(wrapper.get("value").cloned().unwrap_or(Value::Null))
    }

    pub async fn cancel_rpc(&self, worker_rpc_id: u64) {
        let child_id = {
            let mut st = self.worker_rpc_state.lock().unwrap();
            match st.alias_map.remove(&worker_rpc_id) {
                Some((cid, cancel_flag)) => {
                    cancel_flag.store(true, Ordering::SeqCst);
                    if st.current_ctx_rpc == Some(cid) {
                        self.interrupt_flag.store(true, Ordering::SeqCst);
                    }
                    cid
                }
                None => {
                    st.record_early_cancel(worker_rpc_id);
                    return;
                }
            }
        };
        if let Some(tx) = self.shared.pending_rpcs.lock().await.remove(&child_id) {
            let _ = tx.send(Err(PluginError::Aborted("RPC cancelled by host".into())));
        }
        if let Ok(ctx) = self.clone_async_ctx().await {
            tokio::spawn(async move {
                ctx.with(|c| {
                    if let Ok(i) = c
                        .globals()
                        .get::<_, rquickjs::Object>("__twilight_internal")
                        && let Ok(f) = i.get::<_, Function>("__cancelMetadataProvider")
                    {
                        let _ = f.call::<_, ()>((child_id,));
                    }
                    while c.execute_pending_job() {}
                })
                .await;
            });
        }
    }

    pub async fn dispatch_ws_event(&self, ws_id: u64, kind: &str, payload_json: &str) {
        let Ok(ctx) = self.clone_async_ctx().await else {
            return;
        };
        let kind_s = kind.to_string();
        let payload_s = payload_json.to_string();
        ctx.with(|c| {
            let _: rquickjs::Result<()> = (|| {
                let internal: rquickjs::Object = c.globals().get("__twilight_internal")?;
                let fire: Function = internal.get("__dispatchWs")?;
                fire.call::<_, ()>((ws_id, kind_s, payload_s))?;
                while c.execute_pending_job() {}
                Ok(())
            })();
        })
        .await;
    }

    async fn call_js_bridge(&self, bridge_fn_name: &str, params_arr: Value) -> Result<Value> {
        self.call_js_bridge_inner(None, bridge_fn_name, params_arr, None)
            .await
    }

    async fn call_js_bridge_inner(
        &self,
        worker_rpc_id: Option<u64>,
        bridge_fn_name: &str,
        params_arr: Value,
        timeout_override: Option<Duration>,
    ) -> Result<Value> {
        let ctx = self.clone_async_ctx().await?;
        let rpc_id = self
            .shared
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let call_cancelled = Arc::new(AtomicBool::new(false));
        let (tx, rx) = oneshot::channel();
        self.shared.pending_rpcs.lock().await.insert(rpc_id, tx);
        if let Some(wid) = worker_rpc_id
            && !self.worker_rpc_state.lock().unwrap().bind_or_take_cancel(
                wid,
                rpc_id,
                Arc::clone(&call_cancelled),
            )
        {
            self.shared.pending_rpcs.lock().await.remove(&rpc_id);
            return Err(PluginError::Aborted("RPC cancelled by host".into()));
        }
        let _alias_guard = WorkerRpcAliasGuard {
            state: &self.worker_rpc_state,
            worker_rpc_id,
        };

        let mut metadata = MetadataRpcGuard {
            ctx: ctx.clone(),
            shared: self.shared.clone(),
            id: rpc_id,
            armed: bridge_fn_name == "__invokeMetadataProvider",
        };
        // Electron grants the provider 240s: a 180s authorization window plus account verification.
        let timeout = timeout_override.unwrap_or_else(|| {
            if bridge_fn_name == "__invokeMetadataProvider" && params_arr[1] == "openOfficialLogin" {
                self.rpc_timeout.max(Duration::from_secs(240))
            } else {
                self.rpc_timeout
            }
        });
        let watchdog = if !self.shutting_down.load(Ordering::SeqCst) {
            Some(InterruptWatchdog::arm_deferred_clear(
                self.interrupt_flag.clone(),
                self.shutting_down.clone(),
                timeout,
            ))
        } else {
            None
        };

        let fn_name = bridge_fn_name.to_string();
        let p_vec = params_arr.as_array().cloned().unwrap_or_default();
        let a0 = p_vec
            .first()
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let a1 = p_vec
            .get(1)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let a2 = p_vec
            .get(2)
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let a3 = p_vec
            .get(3)
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let dispatch_res: Result<()> = ctx
            .with(|c| {
                {
                    let mut st = self.worker_rpc_state.lock().unwrap();
                    if call_cancelled.load(Ordering::SeqCst) {
                        return Err(PluginError::Aborted("RPC cancelled by host".into()));
                    }
                    st.current_ctx_rpc = Some(rpc_id);
                }
                let _ctx_guard = ActiveCtxRpcGuard {
                    state: &self.worker_rpc_state,
                    rpc_id,
                    interrupt_flag: &self.interrupt_flag,
                    shutting_down: &self.shutting_down,
                };
                if !self.shutting_down.load(Ordering::SeqCst) {
                    self.interrupt_flag.store(false, Ordering::SeqCst);
                }
                if call_cancelled.load(Ordering::SeqCst) {
                    return Err(PluginError::Aborted("RPC cancelled by host".into()));
                }
                if watchdog.as_ref().is_some_and(|w| w.is_timed_out()) {
                    return Err(PluginError::Timeout(format!(
                        "plugin `{}` RPC `{bridge_fn_name}` exceeded {}ms CPU/wall timeout (interrupted)",
                        self.manifest.id,
                        timeout.as_millis()
                    )));
                }
                let internal: rquickjs::Object = c
                    .globals()
                    .get("__twilight_internal")
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
                let bridge_fn: Function = internal
                    .get(fn_name.as_str())
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
                if let Some(fourth) = a3 {
                    bridge_fn
                        .call::<_, ()>((rpc_id, a0, a1, a2.unwrap_or_default(), fourth))
                        .map_err(|e| PluginError::Runtime(format_js_error(&c, e)))?;
                } else if let Some(third) = a2 {
                    bridge_fn
                        .call::<_, ()>((rpc_id, a0, a1, third))
                        .map_err(|e| PluginError::Runtime(format_js_error(&c, e)))?;
                } else {
                    bridge_fn
                        .call::<_, ()>((rpc_id, a0, a1))
                        .map_err(|e| PluginError::Runtime(format_js_error(&c, e)))?;
                }
                while c.execute_pending_job() {}
                Ok(())
            })
            .await;

        if let Err(err) = dispatch_res {
            self.shared.pending_rpcs.lock().await.remove(&rpc_id);
            if call_cancelled.load(Ordering::SeqCst) {
                return Err(PluginError::Aborted("RPC cancelled by host".into()));
            }
            if watchdog.as_ref().is_some_and(|w| w.is_timed_out())
                || self.interrupt_flag.load(Ordering::SeqCst)
            {
                return Err(PluginError::Timeout(format!(
                    "plugin `{}` RPC `{bridge_fn_name}` exceeded {}ms CPU/wall timeout (interrupted)",
                    self.manifest.id,
                    timeout.as_millis()
                )));
            }
            return Err(err);
        }

        let recv_res = tokio::time::timeout(timeout, rx).await;
        if call_cancelled.load(Ordering::SeqCst) {
            return Err(PluginError::Aborted("RPC cancelled by host".into()));
        }
        let raw_json = recv_res
            .map_err(|_| {
                self.interrupt_flag.store(true, Ordering::SeqCst);
                PluginError::Timeout(format!(
                    "plugin `{}` RPC `{bridge_fn_name}` timed out after {}ms",
                    self.manifest.id,
                    timeout.as_millis()
                ))
            })?
            .map_err(|_| PluginError::Runtime("RPC response channel closed".into()))??;

        metadata.armed = false;
        let wrapper: Value = serde_json::from_str(&raw_json)?;
        Ok(wrapper.get("value").cloned().unwrap_or(Value::Null))
    }

    /// Gracefully calls `deactivate()`, invalidates coordinator epochs, cancels timers/sockets,
    /// and tears down QuickJS context & runtime cleanly.
    pub async fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.coordinator.invalidate_epoch_and_reset().await;

        if let Ok(ctx) = self.clone_async_ctx().await {
            let rpc_id = self
                .shared
                .next_id
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (tx, rx) = oneshot::channel();
            self.shared.pending_rpcs.lock().await.insert(rpc_id, tx);
            let _deact_wd = InterruptWatchdog::arm(
                self.interrupt_flag.clone(),
                Arc::new(AtomicBool::new(false)),
                Duration::from_millis(1_500),
            );
            let _ = ctx
                .with(|c| {
                    if let Ok(internal) = c
                        .globals()
                        .get::<_, rquickjs::Object>("__twilight_internal")
                        && let Ok(deact) = internal.get::<_, Function>("__deactivatePlugin")
                    {
                        let _ = deact.call::<_, ()>((rpc_id,));
                        while c.execute_pending_job() {}
                    }
                })
                .await;
            let _ = tokio::time::timeout(Duration::from_millis(1_500), rx).await;
            self.shared.pending_rpcs.lock().await.remove(&rpc_id);
        }

        self.interrupt_flag.store(true, Ordering::SeqCst);
        self.shared.shutdown_background_tasks().await;
        *self.shared.ctx_holder.lock().await = None;

        if let Some(handles) = self.runtime_handles.write().await.take() {
            drop(handles.async_ctx);
            handles.async_rt.idle().await;
            drop(handles.async_rt);
            handles.drive_task.abort();
        }
    }
}

fn install_worker_ipc_overrides(
    ctx: &Ctx<'_>,
    bridge: &Arc<WorkerReverseBridge>,
    has_tickets: bool,
    has_wallpaper: bool,
    has_playlist_bridge: bool,
    has_kugou: bool,
) -> Result<()> {
    const SYNC_TIMEOUT: Duration = Duration::from_secs(15);
    let globals = ctx.globals();
    if has_playlist_bridge {
        let br = Arc::clone(bridge);
        globals.set("__playlist_bridge_expand", Function::new(ctx.clone(), move |path: String| -> rquickjs::Result<String> {
            br.call_sync(ReverseHostOp::PlaylistBridge { op: "expand".into(), path }, SYNC_TIMEOUT)
                .map(|value| value.as_str().unwrap_or_default().to_owned())
                .map_err(|_| rquickjs::Error::Unknown)
        }).map_err(|e| PluginError::Runtime(e.to_string()))?).map_err(|e| PluginError::Runtime(e.to_string()))?;
        let br = Arc::clone(bridge);
        globals.set("__playlist_bridge_call", Function::new(ctx.clone(), move |op: String, path: String| {
            let br = Arc::clone(&br);
            Promised(async move {
                match br.call_async(ReverseHostOp::PlaylistBridge { op, path }).await {
                    Ok(value) => value.as_str().unwrap_or_default().to_owned(),
                    Err(error) => json!({"ok":false,"error":error.message}).to_string(),
                }
            })
        }).map_err(|e| PluginError::Runtime(e.to_string()))?).map_err(|e| PluginError::Runtime(e.to_string()))?;
    }
    if has_kugou {
        let br=Arc::clone(bridge);
        globals.set("__twilight_kugou_external_fetch",Function::new(ctx.clone(),move |fetch_id:u64,url:String,method:String,headers_json:String,body:Option<String>| {
            let br=Arc::clone(&br);
            Promised(async move {
                match br.call_async(ReverseHostOp::KugouExternalFetch{fetch_id,url,method,headers_json,body}).await {
                    Ok(v)=>v.as_str().unwrap_or("{}").to_string(),
                    Err(e)=>json!({"__twilightError":true,"message":redact_sensitive_text(&e.message)}).to_string()
                }
            })
        }).map_err(|e|PluginError::Runtime(e.to_string()))?).map_err(|e|PluginError::Runtime(e.to_string()))?;
    }

    // 1. Settings API (sync reverse-RPC)
    {
        let br = Arc::clone(bridge);
        globals
            .set(
                "__twilight_host_settings_call",
                Function::new(
                    ctx.clone(),
                    move |op: String, key: Option<String>, val_json: Option<String>| -> String {
                        match br.call_sync(
                            ReverseHostOp::SettingsCall { op, key, val_json },
                            SYNC_TIMEOUT,
                        ) {
                            Ok(val) => val.to_string(),
                            Err(msg) => json!({ "error": msg }).to_string(),
                        }
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 2. Pure-Rust NCM Gateway & Song Cache (async reverse-RPC + cancel)
    {
        let br = Arc::clone(bridge);
        globals
            .set(
                "__twilight_host_ncm_invoke",
                Function::new(ctx.clone(), move |route: String, params_json: String| {
                    let br = Arc::clone(&br);
                    Promised(async move {
                        match br
                            .call_async(ReverseHostOp::NcmInvoke { route, params_json })
                            .await
                        {
                            Ok(val) => val.to_string(),
                            Err(e) => json!({ "error": redact_sensitive_text(&e.message) })
                                .to_string(),
                        }
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_login = Arc::clone(bridge);
        globals
            .set(
                "__twilight_host_ncm_official_login",
                Function::new(ctx.clone(), move |id: u32| {
                    let br = Arc::clone(&br_login);
                    Promised(async move {
                        match br
                            .call_async(ReverseHostOp::NcmOfficialLogin { req_id: id })
                            .await
                        {
                            Ok(val) => val.to_string(),
                            Err(e) => json!({ "error": redact_sensitive_text(&e.message) })
                                .to_string(),
                        }
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_cancel = Arc::clone(bridge);
        globals
            .set(
                "__twilight_cancel_ncm_request",
                Function::new(ctx.clone(), move |id: u32| {
                    br_cancel.send_cancel_request(CancelRequestScope::Ncm, id);
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_req = Arc::clone(bridge);
        globals
            .set(
                "__twilight_host_ncm_request",
                Function::new(
                    ctx.clone(),
                    move |path_with_query: String, cookie: Option<String>, id: u32| {
                        let br = Arc::clone(&br_req);
                        Promised(async move {
                            match br
                                .call_async(ReverseHostOp::NcmRequest {
                                    req_id: id,
                                    path_with_query,
                                    cookie,
                                })
                                .await
                            {
                                Ok(val) => val.to_string(),
                                Err(e) => json!({ "error": redact_sensitive_text(&e.message) })
                                    .to_string(),
                            }
                        })
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_cache = Arc::clone(bridge);
        globals
            .set(
                "__twilight_host_ncm_cache",
                Function::new(
                    ctx.clone(),
                    move |op: String, track_id: String, quality: String, url_str: String| {
                        let br = Arc::clone(&br_cache);
                        Promised(async move {
                            match br
                                .call_async(ReverseHostOp::NcmCache {
                                    op,
                                    track_id,
                                    quality,
                                    url_str,
                                })
                                .await
                            {
                                Ok(val) => val.to_string(),
                                Err(e) => json!({ "error": redact_sensitive_text(&e.message) })
                                    .to_string(),
                            }
                        })
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 3. Qishui & QQ Music Auth Bridge
    {
        let br_qs = Arc::clone(bridge);
        globals
            .set(
                "__twilight_host_qishui_auth",
                Function::new(ctx.clone(), move |op: String, args_json: String| {
                    let br = Arc::clone(&br_qs);
                    Promised(async move {
                        match br
                            .call_async(ReverseHostOp::QishuiAuth { op, args_json })
                            .await
                        {
                            Ok(val) => val.to_string(),
                            Err(e) => json!({ "error": redact_sensitive_text(&e.message) })
                                .to_string(),
                        }
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_qq = Arc::clone(bridge);
        globals
            .set(
                "__twilight_host_qqmusic_official_login",
                Function::new(ctx.clone(), move |id: u32| {
                    let br = Arc::clone(&br_qq);
                    Promised(async move {
                        match br
                            .call_async(ReverseHostOp::QqMusicOfficialLogin { req_id: id })
                            .await
                        {
                            Ok(val) => val.to_string(),
                            Err(e) => json!({ "error": redact_sensitive_text(&e.message) })
                                .to_string(),
                        }
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_qq_cancel = Arc::clone(bridge);
        globals
            .set(
                "__twilight_cancel_qqmusic_login",
                Function::new(ctx.clone(), move |id: u32| {
                    br_qq_cancel.send_cancel_request(CancelRequestScope::QqLogin, id);
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 4. Official provider audio tickets (sync reverse-RPC keeping GrantedMedia in parent)
    if has_tickets {
        let br = Arc::clone(bridge);
        globals
            .set(
                "__twilight_issue_provider_audio",
                Function::new(
                    ctx.clone(),
                    move |raw: String, cookie: String, ua: String| -> rquickjs::Result<String> {
                        match br.call_sync(
                            ReverseHostOp::IssueOfficialAudio { raw, cookie, ua },
                            SYNC_TIMEOUT,
                        ) {
                            Ok(val) => Ok(val.as_str().unwrap_or_default().to_string()),
                            Err(msg) => Err(rquickjs::Error::new_from_js_message(
                                "JS",
                                "OfficialProvider",
                                msg,
                            )),
                        }
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 5. Wallpaper Engine catalog (sync reverse-RPC keeping File handles & Clip in parent)
    if has_wallpaper {
        for (name,op) in [("__we_project","project"),("__we_properties","properties")] {
            let br=Arc::clone(bridge);
            globals.set(name,Function::new(ctx.clone(),move|raw:String|->String{
                br.call_sync(ReverseHostOp::WallpaperOp{op:op.into(),arg:Some(raw)},SYNC_TIMEOUT).ok().and_then(|v|v.as_str().map(str::to_owned)).unwrap_or_else(||"null".into())
            }).map_err(|e|PluginError::Runtime(e.to_string()))?).map_err(|e|PluginError::Runtime(e.to_string()))?;
        }
        let br_scan = Arc::clone(bridge);
        globals
            .set(
                "__we_scan",
                Function::new(ctx.clone(), move || -> String {
                    match br_scan.call_sync(
                        ReverseHostOp::WallpaperOp {
                            op: "scan".into(),
                            arg: None,
                        },
                        SYNC_TIMEOUT,
                    ) {
                        Ok(val) => val.as_str().unwrap_or("{}").to_string(),
                        Err(_) => r#"{"install":null,"items":[]}"#.to_string(),
                    }
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_apply = Arc::clone(bridge);
        globals
            .set(
                "__we_apply",
                Function::new(ctx.clone(), move |id: String| -> String {
                    match br_apply.call_sync(
                        ReverseHostOp::WallpaperOp {
                            op: "apply".into(),
                            arg: Some(id),
                        },
                        SYNC_TIMEOUT,
                    ) {
                        Ok(val) => val.as_str().unwrap_or_default().to_string(),
                        Err(msg) => msg,
                    }
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_ctrl = Arc::clone(bridge);
        globals
            .set(
                "__we_control",
                Function::new(ctx.clone(), move |op: String| {
                    let _ = br_ctrl.call_sync(
                        ReverseHostOp::WallpaperOp {
                            op: "control".into(),
                            arg: Some(op),
                        },
                        SYNC_TIMEOUT,
                    );
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_layout = Arc::clone(bridge);
        globals
            .set(
                "__we_layout",
                Function::new(ctx.clone(), move |raw: String| {
                    let _ = br_layout.call_sync(
                        ReverseHostOp::WallpaperOp {
                            op: "layout".into(),
                            arg: Some(raw),
                        },
                        SYNC_TIMEOUT,
                    );
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // 6. Confined Network (`fetch` + `WebSocket`) forwarded through parent ProxyAwareHttpClient
    {
        let br_fetch = Arc::clone(bridge);
        globals
            .set(
                "__twilight_native_fetch",
                Function::new(
                    ctx.clone(),
                    move |fetch_id: u64,
                          url: String,
                          method: String,
                          headers_json: String,
                          body_val: JsValue<'_>| {
                        let br = Arc::clone(&br_fetch);
                        let body_res: std::result::Result<Option<Vec<u8>>, String> =
                            if body_val.is_null() || body_val.is_undefined() {
                                Ok(None)
                            } else {
                                extract_js_bytes(&body_val)
                                    .map(Some)
                                    .map_err(|e| e.to_string())
                            };
                        Promised(async move {
                            let body_b64 = match body_res {
                                Ok(Some(bytes)) => Some(B64.encode(bytes)),
                                Ok(None) => None,
                                Err(err_msg) => {
                                    return json!({
                                        "__twilightError": true,
                                        "message": redact_sensitive_text(&err_msg),
                                    })
                                    .to_string();
                                }
                            };
                            match br
                                .call_async(ReverseHostOp::HttpFetch {
                                    fetch_id,
                                    stream_response: true,
                                    url,
                                    method,
                                    headers_json,
                                    body_b64,
                                })
                                .await
                            {
                                Ok(val) => val.as_str().unwrap_or("{}").to_string(),
                                Err(err) => json!({
                                    "__twilightError": true,
                                    "message": redact_sensitive_text(&err.message),
                                })
                                .to_string(),
                            }
                        })
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_read=Arc::clone(bridge);
        globals.set("__twilight_native_fetch_read",Function::new(ctx.clone(),move|id:u64|{let br=br_read.clone();Promised(async move{match br.call_async(ReverseHostOp::HttpBodyRead{fetch_id:id}).await{Ok(val)=>val.as_str().unwrap_or("{}").to_owned(),Err(e)=>json!({"__twilightError":true,"message":redact_sensitive_text(&e.message)}).to_string()}})})).map_err(|e|PluginError::Runtime(e.to_string()))?;
        let br_abort = Arc::clone(bridge);
        globals
            .set(
                "__twilight_native_fetch_abort",
                Function::new(ctx.clone(), move |fetch_id: u64| {
                    br_abort.send_cancel_fetch(fetch_id);
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_ws_conn = Arc::clone(bridge);
        globals
            .set(
                "__twilight_native_ws_connect",
                Function::new(
                    ctx.clone(),
                    move |ws_id: u64, ws_url: String, headers_json: String| -> rquickjs::Result<bool> {
                        match br_ws_conn.call_sync(
                            ReverseHostOp::WsConnect {
                                ws_id,
                                url: ws_url,
                                headers_json,
                            },
                            SYNC_TIMEOUT,
                        ) {
                            Ok(val) => Ok(val.as_bool().unwrap_or(false)),
                            Err(_) => Ok(false),
                        }
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_ws_send = Arc::clone(bridge);
        globals
            .set(
                "__twilight_native_ws_send",
                Function::new(
                    ctx.clone(),
                    move |ws_id: u64, is_binary: bool, val: JsValue<'_>| -> rquickjs::Result<bool> {
                        let bytes = if is_binary {
                            extract_js_bytes(&val)?
                        } else {
                            val.as_string()
                                .and_then(|st| st.to_string().ok())
                                .unwrap_or_default()
                                .into_bytes()
                        };
                        let br = Arc::clone(&br_ws_send);
                        let data_b64 = B64.encode(bytes);
                        tokio::spawn(async move {
                            let _ = br
                                .call_async(ReverseHostOp::WsSend {
                                    ws_id,
                                    is_binary,
                                    data_b64,
                                })
                                .await;
                        });
                        Ok(true)
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let br_ws_close = Arc::clone(bridge);
        globals
            .set(
                "__twilight_native_ws_close",
                Function::new(
                    ctx.clone(),
                    move |ws_id: u64, code: Option<u16>, reason: Option<String>| {
                        let br = Arc::clone(&br_ws_close);
                        tokio::spawn(async move {
                            let _ = br
                                .call_async(ReverseHostOp::WsClose {
                                    ws_id,
                                    code,
                                    reason,
                                })
                                .await;
                        });
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    Ok(())
}

#[allow(unsafe_code)]
fn extract_js_bytes(val: &JsValue<'_>) -> rquickjs::Result<Vec<u8>> {
    if let Some(s) = val.as_string() {
        return Ok(s.to_string()?.into_bytes());
    }
    if let Ok(ta) = TypedArray::<u8>::from_value(val.clone())
        && let Some(slice) = unsafe { ta.as_bytes() }
    {
        return Ok(slice.to_vec());
    }
    if let Some(ab) = ArrayBuffer::from_value(val.clone())
        && let Some(slice) = unsafe { ab.as_bytes() }
    {
        return Ok(slice.to_vec());
    }
    if let Some(obj) = val.as_object() {
        if let Ok(ab) = obj.get::<_, ArrayBuffer>("buffer")
            && let Some(slice) = unsafe { ab.as_bytes() }
        {
            let offset: usize = obj.get("byteOffset").unwrap_or(0);
            let len: usize = obj.get("byteLength").unwrap_or(slice.len());
            if offset.saturating_add(len) <= slice.len() {
                return Ok(slice[offset..offset + len].to_vec());
            }
        }
        let len: usize = obj.get("length").unwrap_or(0);
        if len > 0 {
            let mut out = Vec::with_capacity(len.min(32 * 1024 * 1024));
            for i in 0..len {
                let b: u32 = obj.get(i as u32).unwrap_or(0);
                out.push((b & 0xff) as u8);
            }
            return Ok(out);
        }
    }
    Ok(Vec::new())
}

async fn eval_ephemeral_js_in_process(
    scope_id: &str,
    source: &str,
    timeout: Duration,
    memory_limit_bytes: usize,
    max_stack_size_bytes: usize,
) -> Result<Value> {
    let rt = AsyncRuntime::new().map_err(|e| PluginError::Runtime(e.to_string()))?;
    rt.set_memory_limit(memory_limit_bytes).await;
    rt.set_max_stack_size(clamp_js_stack_size_bytes(max_stack_size_bytes))
        .await;
    let interrupt_flag = Arc::new(AtomicBool::new(false));
    let shutting_down = Arc::new(AtomicBool::new(false));
    let flag_qjs = Arc::clone(&interrupt_flag);
    rt.set_interrupt_handler(Some(Box::new(move || flag_qjs.load(Ordering::Relaxed))))
        .await;
    let ctx = AsyncContext::full(&rt)
        .await
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
    let drive_task = tokio::spawn(rt.drive());
    let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<std::result::Result<String, String>>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let p_res = Arc::clone(&pending);
    let p_rej = Arc::clone(&pending);
    ctx.with(|c| {
        let g = c.globals();
        let pr = Arc::clone(&p_res);
        g.set(
            "__twilight_rpc_resolve",
            Function::new(c.clone(), move |id: u64, payload: String| {
                let p = Arc::clone(&pr);
                tokio::spawn(async move {
                    if let Some(tx) = p.lock().await.remove(&id) {
                        let _ = tx.send(Ok(payload));
                    }
                });
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let pj = Arc::clone(&p_rej);
        g.set(
            "__twilight_rpc_reject",
            Function::new(c.clone(), move |id: u64, err: String| {
                let p = Arc::clone(&pj);
                tokio::spawn(async move {
                    if let Some(tx) = p.lock().await.remove(&id) {
                        let _ = tx.send(Err(err));
                    }
                });
            })
            .map_err(|e| PluginError::Runtime(e.to_string()))?,
        )
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
        Ok::<_, PluginError>(())
    })
    .await?;

    let (tx, rx) = oneshot::channel();
    pending.lock().await.insert(1, tx);
    let _wd = InterruptWatchdog::arm(
        Arc::clone(&interrupt_flag),
        Arc::clone(&shutting_down),
        timeout,
    );
    let src_json = serde_json::to_string(source)?;
    let script = format!(
        "(function() {{\n\
            const __reject = (e) => {{\n\
                try {{\n\
                    globalThis.__twilight_rpc_reject(1, e && e.stack ? e.stack : String(e));\n\
                }} catch (_) {{\n\
                    globalThis.__twilight_rpc_reject(1, 'JS evaluation failed');\n\
                }}\n\
            }};\n\
            try {{\n\
                const __val = (0, eval)({src_json});\n\
                Promise.resolve(__val).then((v) => {{\n\
                    const __json = JSON.stringify({{ value: v === undefined ? null : v }});\n\
                    globalThis.__twilight_rpc_resolve(1, __json);\n\
                }}).catch(__reject);\n\
            }} catch (e) {{\n\
                __reject(e);\n\
            }}\n\
        }})();"
    );
    let eval_res: Result<()> = ctx
        .with(|c| {
            let r: std::result::Result<(), rquickjs::Error> = c.eval(script);
            if let Err(e) = r {
                return Err(PluginError::Runtime(format_js_error(&c, e)));
            }
            while c.execute_pending_job() {}
            Ok(())
        })
        .await;

    let out = match eval_res {
        Err(e) => {
            if interrupt_flag.load(Ordering::SeqCst) {
                Err(PluginError::Timeout(format!(
                    "ephemeral scope `{scope_id}` timed out after {}ms",
                    timeout.as_millis()
                )))
            } else {
                Err(e)
            }
        }
        Ok(()) => match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(json_str))) => {
                let wrapper: Value = serde_json::from_str(&json_str)?;
                Ok(wrapper.get("value").cloned().unwrap_or(Value::Null))
            }
            Ok(Ok(Err(err_msg))) => {
                if interrupt_flag.load(Ordering::SeqCst) {
                    Err(PluginError::Timeout(format!(
                        "ephemeral scope `{scope_id}` interrupted after {}ms",
                        timeout.as_millis()
                    )))
                } else {
                    Err(PluginError::Runtime(err_msg))
                }
            }
            Ok(Err(_)) => Err(PluginError::Runtime("ephemeral eval channel closed".into())),
            Err(_) => {
                interrupt_flag.store(true, Ordering::SeqCst);
                Err(PluginError::Timeout(format!(
                    "ephemeral scope `{scope_id}` timed out after {}ms",
                    timeout.as_millis()
                )))
            }
        },
    };

    shutting_down.store(true, Ordering::SeqCst);
    interrupt_flag.store(true, Ordering::SeqCst);
    drop(ctx);
    rt.idle().await;
    drop(rt);
    drive_task.abort();
    out
}

fn is_esm_entrypoint(main_rel: &str, source: &str) -> bool {
    if main_rel.ends_with(".mjs") {
        return true;
    }
    if main_rel.ends_with(".cjs") {
        return false;
    }
    source.contains("export default")
        || source.contains("export function")
        || source.contains("export const")
        || source.lines().any(|l| {
            let t = l.trim_start();
            t.starts_with("import ") || t.starts_with("export ")
        })
}

pub(crate) fn format_js_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> String {
    if matches!(err, rquickjs::Error::Exception) {
        let exc = ctx.catch();
        if let Some(obj) = exc.as_object() {
            let msg: String = obj.get("message").unwrap_or_default();
            let stack: String = obj.get("stack").unwrap_or_default();
            if !stack.is_empty() {
                return format!("{msg}\n{stack}");
            }
            if !msg.is_empty() {
                return msg;
            }
        }
        if let Some(s) = exc.as_string().and_then(|st| st.to_string().ok()) {
            return s;
        }
    }
    err.to_string()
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

impl ActivePluginRuntime {
    fn is_alive(&self) -> bool {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => w.is_alive(),
            ActiveRuntimeKind::InProcess(_) => true,
        }
    }

    fn pid(&self) -> Option<u32> {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => Some(w.pid()),
            ActiveRuntimeKind::InProcess(_) => None,
        }
    }

    fn peak_memory_bytes(&self) -> Option<u64> {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => w.peak_memory_bytes(),
            ActiveRuntimeKind::InProcess(_) => None,
        }
    }

    async fn invoke_command(&self, command_id: &str, args: &[Value]) -> Result<Value> {
        if command_id == "plfile.settings" && let Some(filesystem) = &self.playlist_bridge {
            filesystem.authorize_command(args)?;
        }
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => {
                let cmd = command_id.to_string();
                let args_json = serde_json::to_string(args)?;
                w.coordinator()
                    .execute(None, || async {
                        w.call_js_bridge("__invokeCommand", json!([cmd, args_json]), None)
                            .await
                    })
                    .await
            }
            ActiveRuntimeKind::InProcess(i) => i.invoke_command(command_id, args).await,
        }
    }

    async fn dispatch_experience_action(&self, event: &ExperienceActionEvent) -> Result<Value> {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => {
                let exp_id = event.experience_id.clone();
                let ev_json = serde_json::to_string(event)?;
                w.coordinator()
                    .execute(None, || async {
                        w.call_js_bridge(
                            "__invokeExperienceAction",
                            json!([exp_id, ev_json]),
                            None,
                        )
                        .await
                    })
                    .await
            }
            ActiveRuntimeKind::InProcess(i) => i.dispatch_experience_action(event).await,
        }
    }

    async fn invoke_experience_request(&self, request: &Value) -> Result<Value> {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => {
                let req_json = serde_json::to_string(request)?;
                w.coordinator()
                    .execute(None, || async {
                        w.call_js_bridge(
                            "__invokeExperienceRequest",
                            json!(["", req_json]),
                            None,
                        )
                        .await
                    })
                    .await
            }
            ActiveRuntimeKind::InProcess(i) => i.invoke_experience_request(request).await,
        }
    }

    async fn eval_js(&self, source: &str, timeout: Duration) -> Result<Value> {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => {
                w.coordinator()
                    .execute(None, || w.eval_js(source, timeout))
                    .await
            }
            ActiveRuntimeKind::InProcess(i) => {
                i.coordinator
                    .execute(None, || i.eval_js(source, timeout))
                    .await
            }
        }
    }

    async fn provider_call(
        &self,
        provider_id: &str,
        method: &str,
        args: &[Value],
        idempotency_key: Option<&str>,
        call: ProviderCall,
        timeout: Duration,
    ) -> Result<Value> {
        let args_json = serde_json::to_string(args)?;
        let circuit = call.circuit(method);
        let (bridge, input) = if matches!(call, ProviderCall::Cancellable | ProviderCall::Metadata) {
            ("__invokeMetadataProvider", json!([provider_id, method, args_json, idempotency_key]))
        } else {
            ("__invokeProvider", json!([provider_id, method, args_json]))
        };
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => w.coordinator()
                .execute_scoped(circuit, idempotency_key, || {
                    w.call_js_bridge(bridge, input, Some(timeout))
                })
                .await,
            ActiveRuntimeKind::InProcess(i) => i.coordinator
                .execute_scoped(circuit, idempotency_key, || {
                    i.call_js_bridge_inner(None, bridge, input, Some(timeout))
                })
                .await,
        }
    }

    async fn shutdown(&self) {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => w.shutdown().await,
            ActiveRuntimeKind::InProcess(i) => i.shutdown().await,
        }
    }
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

fn provider_timeout_for_method(
    method: &str,
    default_rpc: Duration,
    override_opt: Option<Duration>,
) -> Duration {
    if let Some(d) = override_opt {
        return d;
    }
    match method {
        "openOfficialLogin" => default_rpc.max(Duration::from_secs(240)),
        "fetchPlaylistTracks"
        | "fetchPlaylistTracksPage"
        | "readPlaylistImportPage"
        | "fetchUserLibrary"
        | "fetchLikedTracks"
        | "fetchLikedTracksPage"
        | "fetchCloudSongsPage" => default_rpc.max(Duration::from_secs(120)),
        "reportListening" => default_rpc.max(Duration::from_secs(45)),
        _ => default_rpc,
    }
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

#[path = "manager_management.rs"]
mod management;
#[path = "manager_session.rs"]
mod session;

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
    lifecycle: Mutex<()>,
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

    async fn get_or_create_coordinator(&self, plugin_id: &str) -> PluginRpcCoordinator {
        if let Some(existing) = self.coordinators.read().await.get(plugin_id).cloned() {
            return existing;
        }
        let mut map = self.coordinators.write().await;
        map.entry(plugin_id.to_string())
            .or_insert_with(|| PluginRpcCoordinator::new(plugin_id))
            .clone()
    }

    async fn apply_registrations(
        &self,
        plugin_id: &str,
        regs: PluginRuntimeRegistrations,
    ) -> Result<()> {
        let manifest = self
            .installed
            .read()
            .await
            .get(plugin_id)
            .map(|e| e.manifest.clone())
            .ok_or_else(|| PluginError::NotFound(format!("plugin `{plugin_id}` is not installed")))?;
        let (regs, _) = sanitize_registrations_for_manifest(&manifest, regs);
        let conflict = {
            let idx = self.provider_index.read().await;
            regs.providers
                .keys()
                .find(|p| idx.get(*p).is_some_and(|r| r.plugin_id != plugin_id))
                .cloned()
        };
        if let Some(id) = conflict {
            return Err(PluginError::InvalidInput(format!(
                "provider id {id} is already registered"
            )));
        }
        {
            let mut idx = self.provider_index.write().await;
            let mut order = self.provider_order.write().await;
            for pid in &regs.provider_order {
                if !idx.contains_key(pid) && !order.contains(pid) {
                    order.push(pid.clone());
                }
            }
            // Workers also report their registrations after ordinary RPCs. A read such
            // as isTrackLiked must not invalidate the same observation that requested it.
            let mut revision = None;
            let mut generations = self.provider_generations.write().await;
            for (pid, reg) in regs.providers {
                if idx.get(&pid) != Some(&reg) {
                    let changed = *revision.get_or_insert_with(|| self.provider_epoch.fetch_add(1, Ordering::AcqRel) + 1);
                    generations.insert(pid.clone(), changed);
                    idx.insert(pid, reg);
                }
            }
        }
        if regs.ui_contributions.is_empty() {
            self.ui_contributions.write().await.remove(plugin_id);
        } else {
            self.ui_contributions
                .write()
                .await
                .insert(plugin_id.to_string(), regs.ui_contributions);
        }
        Ok(())
    }

    async fn clear_plugin_registrations(&self, id: &str) {
        {
            let mut idx = self.provider_index.write().await;
            idx.retain(|_, v| v.plugin_id != id);
            self.provider_generations
                .write()
                .await
                .retain(|p, _| idx.contains_key(p));
            self.provider_epoch.fetch_add(1, Ordering::Release);
            self.provider_order
                .write()
                .await
                .retain(|v| idx.contains_key(v));
        }
        self.ui_contributions.write().await.remove(id);
    }

    fn record_crash_sync(&self, info: &WorkerCrashInfo) -> (bool, String) {
        let redacted = redact_sensitive_text(&info.reason);
        let now_inst = Instant::now();
        let now_rfc = chrono::Utc::now().to_rfc3339();
        let mut guard = self.health_records.lock().unwrap();
        let rec = guard.entry(info.plugin_id.clone()).or_default();
        rec.pid = None;
        rec.alive = false;
        rec.crash_count = rec.crash_count.saturating_add(1);
        rec.last_exit_code = info.exit_code;
        rec.last_error = Some(redacted.clone());
        rec.last_crashed_at = Some(now_rfc);
        if let Some(peak) = info.peak_memory_bytes {
            rec.peak_memory_bytes = Some(rec.peak_memory_bytes.unwrap_or(0).max(peak));
        }
        rec.recent_crash_instants
            .push_back(now_inst);
        while let Some(&front) = rec.recent_crash_instants.front() {
            if now_inst.duration_since(front) > CRASH_LOOP_WINDOW {
                rec.recent_crash_instants.pop_front();
            } else {
                break;
            }
        }
        if rec.recent_crash_instants.len() >= CRASH_LOOP_THRESHOLD {
            rec.crash_loop_tripped = true;
            rec.health_state = PluginWorkerHealthState::CrashLoop;
        } else {
            rec.health_state = PluginWorkerHealthState::Crashed;
        }
        (rec.crash_loop_tripped, redacted)
    }

    async fn finalize_crash_cleanup(
        &self,
        info: WorkerCrashInfo,
        crash_loop_tripped: bool,
        redacted: String,
    ) {
        let removed = {
            let mut active = self.active_runtimes.lock().await;
            if active
                .get(&info.plugin_id)
                .is_some_and(|r| r.generation == info.generation)
            {
                active.remove(&info.plugin_id)
            } else {
                None
            }
        };
        if removed.is_none() {
            return;
        }
        if info.plugin_id == super::wallpaper::ID {
            *self.wallpaper_catalog.lock().unwrap() = None;
        }
        self.official_tickets.lock().unwrap().remove(&info.plugin_id);
        self.clear_plugin_registrations(&info.plugin_id).await;
        if let Some(coord) = self.coordinators.read().await.get(&info.plugin_id).cloned() {
            coord.invalidate_epoch_and_reset().await;
        }
        if let Some(entry) = self.installed.write().await.get_mut(&info.plugin_id) {
            entry.state.last_error = Some(redacted.clone());
        }
        let _ = self.persist_states().await;
        let kind = if crash_loop_tripped {
            "crash-loop"
        } else {
            "crashed"
        };
        self.emit_runtime_event(&info.plugin_id, kind, None, Some(redacted));
    }

    async fn persist_states(&self) -> Result<()> {
        let map: BTreeMap<String, TwilightPluginStateRecord> = self
            .installed
            .read()
            .await
            .iter()
            .map(|(k, v)| (k.clone(), v.state.clone()))
            .collect();
        self.state_store.save(&map)
    }

    async fn hibernate_idle_plugins_internal(&self, now_ms: u64) -> Vec<String> {
        let _guard = self.lifecycle.lock().await;
        let wp_clip_active = self
            .wallpaper_catalog
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|w| w.clip().is_some());
        let candidate_ids: Vec<String> = {
            let runtimes = self.active_runtimes.lock().await;
            let tracker = self.idle_tracker.lock().unwrap();
            runtimes
                .keys()
                .filter(|id| {
                    tracker.should_hibernate(id, now_ms)
                        && !(*id == super::wallpaper::ID && wp_clip_active)
                })
                .cloned()
                .collect()
        };

        let mut drained = Vec::new();
        {
            let mut active = self.active_runtimes.lock().await;
            for id in candidate_ids {
                if let Some(inst) = active.remove(&id) {
                    drained.push((id, inst));
                }
            }
        }

        let mut hibernated = Vec::new();
        for (id, inst) in drained {
            if id == super::wallpaper::ID {
                *self.wallpaper_catalog.lock().unwrap() = None;
            }
            self.official_tickets.lock().unwrap().remove(&id);
            let peak = inst.peak_memory_bytes();
            inst.shutdown().await;
            {
                let mut guard = self.health_records.lock().unwrap();
                let rec = guard.entry(id.clone()).or_default();
                rec.pid = None;
                rec.alive = false;
                rec.health_state = PluginWorkerHealthState::Hibernated;
                if let Some(p) = peak {
                    rec.peak_memory_bytes = Some(rec.peak_memory_bytes.unwrap_or(0).max(p));
                }
            }
            self.emit_runtime_event(&id, "hibernated", None, None);
            hibernated.push(id);
        }
        hibernated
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
            lifecycle: Mutex::new(()),
            management: Mutex::new(()),
            shutting_down: AtomicBool::new(false),
            active_runtimes: Arc::new(Mutex::new(BTreeMap::new())),
            account_calls: Mutex::new(BTreeMap::new()),
            coordinators: Arc::new(RwLock::new(BTreeMap::new())),
            health_records: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
            wallpaper_catalog: Arc::new(std::sync::Mutex::new(None)),
            official_tickets: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
            isolation_mode: Arc::new(std::sync::Mutex::new(PluginIsolationMode::Auto)),
            worker_exe_override: Arc::new(std::sync::Mutex::new(None)),
            next_generation: AtomicU64::new(1),
            runtime_revision: AtomicU64::new(1),
            runtime_events_tx,
            provider_index: Arc::new(RwLock::new(BTreeMap::new())),
            provider_epoch: AtomicU64::new(1),
            provider_generations: RwLock::new(BTreeMap::new()),
            provider_order: Arc::new(RwLock::new(Vec::new())),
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

    pub async fn worker_diagnostics(
        &self,
        plugin_id: Option<&str>,
    ) -> Vec<PluginWorkerDiagnostics> {
        let installed_ids: Vec<String> = if let Some(pid) = plugin_id {
            vec![pid.to_string()]
        } else {
            let mut ids: Vec<String> = self.inner.installed.read().await.keys().cloned().collect();
            for k in self.inner.health_records.lock().unwrap().keys() {
                if !ids.contains(k) {
                    ids.push(k.clone());
                }
            }
            ids
        };

        let active_snapshot: HashMap<String, (Option<u32>, bool, Option<u64>, String)> = {
            let active = self.inner.active_runtimes.lock().await;
            active
                .iter()
                .map(|(k, r)| {
                    let mode = match &r.kind {
                        ActiveRuntimeKind::Worker(_) => "subprocess".to_string(),
                        ActiveRuntimeKind::InProcess(_) => "in-process".to_string(),
                    };
                    (k.clone(), (r.pid(), r.is_alive(), r.peak_memory_bytes(), mode))
                })
                .collect()
        };

        let coords: HashMap<String, PluginRpcCoordinator> =
            self.inner.coordinators.read().await.clone().into_iter().collect();

        let mut out = Vec::with_capacity(installed_ids.len());
        for pid in installed_ids {
            let rec = self
                .inner
                .health_records
                .lock()
                .unwrap()
                .get(&pid)
                .cloned()
                .unwrap_or_default();
            let active_info = active_snapshot.get(&pid);
            let snap = if let Some(c) = coords.get(&pid) {
                Some(c.snapshot().await)
            } else {
                None
            };
            let (pid_num, alive, peak_mem, mode_str) = match active_info {
                Some((p, al, pk, m)) => (*p, *al, pk.or(rec.peak_memory_bytes), m.clone()),
                None => (
                    rec.pid,
                    false,
                    rec.peak_memory_bytes,
                    if rec.isolation_mode.is_empty() {
                        "stopped".to_string()
                    } else {
                        rec.isolation_mode.clone()
                    },
                ),
            };
            out.push(PluginWorkerDiagnostics {
                plugin_id: pid,
                isolation_mode: mode_str,
                health_state: rec.health_state,
                pid: pid_num,
                alive,
                crash_count: rec.crash_count,
                restart_count: rec.restart_count,
                last_exit_code: rec.last_exit_code,
                last_error: rec.last_error,
                last_crashed_at: rec.last_crashed_at,
                peak_memory_bytes: peak_mem,
                memory_limit_bytes: if rec.memory_limit_bytes == 0 {
                    DEFAULT_JS_MEMORY_LIMIT_BYTES
                } else {
                    rec.memory_limit_bytes
                },
                circuit_open: snap.as_ref().is_some_and(|s| s.open) || rec.crash_loop_tripped,
                circuit_remaining_ms: snap.as_ref().map_or(0, |s| s.open_remaining_ms),
                in_flight_rpcs: snap.as_ref().map_or(0, |s| s.in_flight),
                queued_rpcs: snap.as_ref().map_or(0, |s| s.queued),
                crash_loop_tripped: rec.crash_loop_tripped,
            });
        }
        out
    }

    pub async fn reset_plugin_circuit(&self, plugin_id: &str) -> Result<()> {
        if !self.inner.installed.read().await.contains_key(plugin_id) {
            return Err(PluginError::NotFound(format!(
                "plugin `{plugin_id}` is not installed"
            )));
        }
        {
            let mut guard = self.inner.health_records.lock().unwrap();
            if let Some(rec) = guard.get_mut(plugin_id) {
                rec.crash_loop_tripped = false;
                rec.recent_crash_instants.clear();
                rec.last_error = None;
                if matches!(
                    rec.health_state,
                    PluginWorkerHealthState::CrashLoop | PluginWorkerHealthState::Crashed
                ) {
                    rec.health_state = PluginWorkerHealthState::Stopped;
                }
            }
        }
        if let Some(coord) = self.inner.coordinators.read().await.get(plugin_id).cloned() {
            coord.reset_circuit().await;
        }
        let cleared = {
            let mut guard = self.inner.installed.write().await;
            guard
                .get_mut(plugin_id)
                .is_some_and(|entry| entry.state.last_error.take().is_some())
        };
        if cleared {
            let _ = self.inner.persist_states().await;
        }
        self.inner
            .emit_runtime_event(plugin_id, "circuit-reset", None, None);
        Ok(())
    }

    pub async fn restart_plugin(&self, plugin_id: &str) -> Result<TwilightPluginDescriptor> {
        let enabled = self
            .inner
            .installed
            .read()
            .await
            .get(plugin_id)
            .map(|e| e.state.enabled)
            .ok_or_else(|| PluginError::NotFound(format!("plugin `{plugin_id}` is not installed")))?;
        if !enabled {
            return Err(PluginError::InvalidInput(format!(
                "plugin `{plugin_id}` is disabled"
            )));
        }
        self.reset_plugin_circuit(plugin_id).await?;
        self.deactivate_plugin(plugin_id).await;
        self.ensure_plugin_active(plugin_id).await?;
        {
            let mut guard = self.inner.health_records.lock().unwrap();
            let rec = guard.entry(plugin_id.to_string()).or_default();
            rec.restart_count = rec.restart_count.saturating_add(1);
        }
        let pid = self
            .inner
            .active_runtimes
            .lock()
            .await
            .get(plugin_id)
            .and_then(ActivePluginRuntime::pid);
        self.inner
            .emit_runtime_event(plugin_id, "restarted", pid, None);
        self.list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == plugin_id)
            .ok_or_else(|| PluginError::NotFound(format!("plugin `{plugin_id}` is not installed")))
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

    /// Scans user & bundled plugin directories, validates manifests, and plans startup order.
    pub async fn discover_plugins(&self) -> Result<PluginStartupPlan> {
        let persisted = self.inner.state_store.load()?;
        let mut found = BTreeMap::new();

        if let Some(bundled) = &self.inner.config.bundled_plugins_dir
            && bundled.is_dir()
        {
            scan_plugins_dir(
                bundled,
                &self.inner.config.data_root,
                &persisted,
                true,
                TwilightPluginSource::Bundled,
                &mut found,
            )?;
        }

        if self.inner.config.plugins_dir.is_dir() {
            scan_plugins_dir(
                &self.inner.config.plugins_dir,
                &self.inner.config.data_root,
                &persisted,
                false,
                TwilightPluginSource::Directory,
                &mut found,
            )?;
        }

        let dep_records: Vec<PluginDependencyRecord> = found
            .values()
            .map(|e| PluginDependencyRecord {
                id: e.manifest.id.clone(),
                name: e.manifest.name.clone(),
                version: e.manifest.version.clone(),
                enabled: e.state.enabled,
                status: if e.state.last_error.is_some() {
                    TwilightPluginStatus::Failed
                } else if e.state.enabled {
                    TwilightPluginStatus::Enabled
                } else {
                    TwilightPluginStatus::Disabled
                },
                dependencies: e.manifest.dependencies.clone().unwrap_or_default(),
            })
            .collect();

        let plan = plan_plugin_startup(&dep_records);
        let mut exp_map = BTreeMap::new();
        for (id, entry) in &found {
            if let Ok(exps) = normalize_experiences(
                entry.manifest.api_version,
                &entry.manifest.plugin_type,
                &entry.manifest.permissions,
                entry.manifest.contributes.as_ref(),
            ) && !exps.is_empty()
            {
                exp_map.insert(id.clone(), exps);
            }
        }
        *self.inner.experiences_index.write().await = exp_map;
        *self.inner.installed.write().await = found;
        self.inner.provider_epoch.fetch_add(1, Ordering::Release);
        Ok(plan)
    }

    /// Ensures all dependency plugins and `plugin_id` itself are active (lazy / on-demand wake from hibernation).
    pub async fn ensure_plugin_active(&self, plugin_id: &str) -> Result<()> {
        let _guard = self.inner.lifecycle.lock().await;
        {
            let mut active = self.inner.active_runtimes.lock().await;
            if let Some(rt) = active.get(plugin_id) {
                if rt.is_alive()
                    && self
                        .inner
                        .installed
                        .read()
                        .await
                        .get(plugin_id)
                        .is_some_and(|e| e.state.enabled)
                {
                    return Ok(());
                }
                active.remove(plugin_id);
            }
        }
        if let Some(rec) = self.inner.health_records.lock().unwrap().get(plugin_id)
            && rec.crash_loop_tripped
        {
            return Err(PluginError::CircuitOpen(format!(
                "plugin `{plugin_id}` paused after repeated crashes (restart required)"
            )));
        }
        // A cold start, including a wake from hibernation, uses the same validated
        // dependency order as desktop startup rather than recursing into an invalid cycle.
        let records = self
            .inner
            .installed
            .read()
            .await
            .values()
            .map(|e| PluginDependencyRecord {
                id: e.manifest.id.clone(),
                name: e.manifest.name.clone(),
                version: e.manifest.version.clone(),
                enabled: e.state.enabled,
                status: if e.state.enabled {
                    TwilightPluginStatus::Enabled
                } else {
                    TwilightPluginStatus::Disabled
                },
                dependencies: e.manifest.dependencies.clone().unwrap_or_default(),
            })
            .collect::<Vec<_>>();
        if let Some(failure) = plan_plugin_startup(&records).failures.get(plugin_id) {
            return Err(PluginError::InvalidInput(failure.clone()));
        }
        self.activate_dependencies(plugin_id).await
    }

    async fn activate_dependencies(&self, plugin_id: &str) -> Result<()> {
        let entry = self
            .inner
            .installed
            .read()
            .await
            .get(plugin_id)
            .cloned()
            .ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;

        if !entry.state.enabled {
            return Err(PluginError::InvalidInput(format!(
                "plugin `{plugin_id}` is disabled"
            )));
        }

        {
            let mut active = self.inner.active_runtimes.lock().await;
            if let Some(rt) = active.get(plugin_id) {
                if rt.is_alive() {
                    return Ok(());
                }
                active.remove(plugin_id);
            }
        }
        if let Some(rec) = self.inner.health_records.lock().unwrap().get(plugin_id)
            && rec.crash_loop_tripped
        {
            return Err(PluginError::CircuitOpen(format!(
                "plugin `{plugin_id}` paused after repeated crashes (restart required)"
            )));
        }

        let deps: Vec<String> = entry
            .manifest
            .dependencies
            .as_ref()
            .map(|d| d.keys().cloned().collect())
            .unwrap_or_default();
        for dep_id in deps {
            Box::pin(self.activate_dependencies(&dep_id)).await?;
        }

        let mode = self.inner.effective_isolation_mode();
        let host_exe = match mode {
            PluginIsolationMode::InProcess => None,
            PluginIsolationMode::StrictWorker => Some(self.inner.resolve_worker_exe().ok_or_else(|| {
                PluginError::Runtime(
                    "twilight-plugin-host executable not found in StrictWorker isolation mode"
                        .into(),
                )
            })?),
            PluginIsolationMode::Auto => {
                let exe = self.inner.resolve_worker_exe();
                if exe.is_none() {
                    tracing::warn!(
                        plugin_id,
                        "twilight-plugin-host executable not found; falling back to in-process QuickJS runtime"
                    );
                }
                exe
            }
        };

        let coordinator = self.inner.get_or_create_coordinator(plugin_id).await;
        let generation = self.inner.next_generation.fetch_add(1, Ordering::AcqRel);
        let was_crashed = self
            .inner
            .health_records
            .lock()
            .unwrap()
            .get(plugin_id)
            .is_some_and(|r| {
                matches!(
                    r.health_state,
                    PluginWorkerHealthState::Crashed
                        | PluginWorkerHealthState::CrashLoop
                        | PluginWorkerHealthState::Hibernated
                )
            });

        let (runtime, regs, health_state, mode_label) = if let Some(exe_path) = host_exe {
            let adapted_provider = match entry.manifest.id.as_str() {
                "com.twilightecho.provider.bilibili" => {
                    super::official_bili::entry(&entry.manifest, &entry.root_dir)?
                        .map(|e| e.provider)
                }
                "com.twilightecho.provider.qqmusic" => {
                    super::official_qq::entry(&entry.manifest, &entry.root_dir)?
                        .map(|e| e.provider)
                }
                "com.twilightecho.provider.ytmusic" => {
                    super::official_youtube::entry(&entry.manifest, &entry.root_dir)?
                        .map(|e| e.provider)
                }
                "com.twilightecho.provider.kugou" => {
                    super::official_kugou::entry(&entry.manifest, &entry.root_dir)?
                        .map(|e| e.provider)
                }
                _ => None,
            };
            let wallpaper_active =
                super::wallpaper::entry(&entry.manifest, &entry.root_dir)?.is_some();
            let playlist_bridge = if super::playlist_bridge::entry(&entry.manifest, &entry.root_dir)?.is_some() {
                Some(super::playlist_bridge::Filesystem::from_settings(&self.inner.settings_repo)?)
            } else { None };
            let wp_catalog = wallpaper_active.then(|| {
                super::wallpaper::Catalog::with_runtime(
                    self.inner.http.uses_offline_fixtures(),
                    &entry.data_dir,
                    &entry.root_dir,
                )
            });
            let tickets = adapted_provider.map(|_| super::official_bili::Tickets::default());
            if let Some(ref cat) = wp_catalog {
                *self.inner.wallpaper_catalog.lock().unwrap() = Some(cat.clone());
            }
            if let Some(ref tk) = tickets {
                self.inner
                    .official_tickets
                    .lock()
                    .unwrap()
                    .insert(plugin_id.to_string(), tk.clone());
            }

            let scoped_http = if let Some(p) = adapted_provider {
                self.inner.http.clone().with_provider_scope(p)
            } else {
                self.inner.http.clone()
            };

            #[cfg(any(test,feature="provider-fixtures"))]
            let scoped_http=if plugin_id==crate::types::QISHUI_PLUGIN_ID && scoped_http.uses_offline_fixtures(){scoped_http.for_offline_qishui()}else{scoped_http};
            let inner_for_regs = Arc::downgrade(&self.inner);
            let pid_for_regs = plugin_id.to_string();
            let on_registrations: Arc<dyn Fn(PluginRuntimeRegistrations) + Send + Sync> =
                Arc::new(move |regs| {
                    if let Some(strong) = inner_for_regs.upgrade() {
                        let pid = pid_for_regs.clone();
                        tokio::spawn(async move {
                            let _ = strong.apply_registrations(&pid, regs).await;
                        });
                    }
                });

            let inner_for_crash = Arc::downgrade(&self.inner);
            let on_crash: Arc<dyn Fn(WorkerCrashInfo) + Send + Sync> = Arc::new(move |info| {
                if let Some(strong) = inner_for_crash.upgrade() {
                    let (crash_loop_tripped, redacted) = strong.record_crash_sync(&info);
                    tokio::spawn(async move {
                        strong
                            .finalize_crash_cleanup(info, crash_loop_tripped, redacted)
                            .await;
                    });
                }
            });

            let init = WorkerInitConfig {
                ephemeral: false,
                manifest: entry.manifest.clone(),
                plugin_root: entry.root_dir.clone(),
                data_dir: entry.data_dir.clone(),
                log_path: Some(entry.log_path.clone()),
                allow_loopback_http: self.inner.config.allow_loopback_http,
                official_ncm_login_available: self.inner.config.official_ncm_login_available,
                external_qishui_qr_backend: self.inner.qishui_auth.has_external_qr_backend(),
                enable_qqmusic_official_login: self
                    .inner
                    .qishui_auth
                    .has_qqmusic_official_sign_in()
                    || self.inner.host_services.official_qqmusic_login_available(),
                memory_limit_bytes: DEFAULT_JS_MEMORY_LIMIT_BYTES,
                max_stack_size_bytes: DEFAULT_JS_STACK_SIZE_BYTES,
                activation_timeout_ms: DEFAULT_ACTIVATION_TIMEOUT_MS,
                rpc_timeout_ms: DEFAULT_RPC_TIMEOUT_MS,
            };
            let selfhost=super::selfhost::Server::verified(&entry.manifest,&entry.root_dir)?.map(|k|self.inner.selfhost.bind(k));
            let ctx = WorkerReverseHostContext {
                selfhost:selfhost.clone(),
                playlist_bridge: playlist_bridge.clone(),
                manifest: entry.manifest.clone(),
                permissions: Arc::new(entry.manifest.permissions.iter().copied().collect()),
                declared_secret_keys: Arc::new(collect_declared_secret_keys(&entry.manifest)),
                plugin_root: entry.root_dir.clone(),
                data_dir: entry.data_dir.clone(),
                allow_loopback_http: self.inner.config.allow_loopback_http,
                official_ncm_login_available: self.inner.config.official_ncm_login_available,
                settings_repo: self.inner.settings_repo.clone(),
                http: scoped_http,
                provider_scope: adapted_provider,
                ncm_gateway: self.inner.ncm_gateway.clone(),
                qishui_auth: self.inner.qishui_auth.clone(),
                host_services: self.inner.host_services.clone(),
                official_tickets: tickets,
                wallpaper: wp_catalog,
                on_registrations: Some(on_registrations),
                on_crash: Some(on_crash),
            };

            let worker = match IsolatedPluginWorker::spawn(
                &exe_path,
                init,
                ctx,
                coordinator.clone(),
                generation,
            )
            .await
            {
                Ok(w) => w,
                Err(err) => {
                    if wallpaper_active {
                        *self.inner.wallpaper_catalog.lock().unwrap() = None;
                    }
                    self.inner.official_tickets.lock().unwrap().remove(plugin_id);
                    return Err(err);
                }
            };
            let regs = worker.registrations().await;
            (
                ActivePluginRuntime {
                    selfhost,
                    playlist_bridge,
                    generation,
                    kind: ActiveRuntimeKind::Worker(worker),
                },
                regs,
                PluginWorkerHealthState::Running,
                "subprocess",
            )
        } else {
            let launch_cfg = SandboxLaunchConfig {
                manifest: entry.manifest.clone(),
                plugin_root: entry.root_dir.clone(),
                data_dir: entry.data_dir.clone(),
                settings_repo: self.inner.settings_repo.clone(),
                http: self.inner.http.clone(),
                ncm_gateway: Some(self.inner.ncm_gateway.clone()),
                official_ncm_login_available: self.inner.config.official_ncm_login_available,
                qishui_auth: self.inner.qishui_auth.clone(),
                host_services: self.inner.host_services.clone(),
                allow_loopback_http: self.inner.config.allow_loopback_http,
                memory_limit_bytes: DEFAULT_JS_MEMORY_LIMIT_BYTES,
                max_stack_size_bytes: DEFAULT_JS_STACK_SIZE_BYTES,
                activation_timeout: Duration::from_millis(DEFAULT_ACTIVATION_TIMEOUT_MS),
                rpc_timeout: Duration::from_millis(DEFAULT_RPC_TIMEOUT_MS),
            };

            let mut instance = SandboxedPluginInstance::start_and_activate_with_log_path(
                launch_cfg,
                Some(entry.log_path.clone()),
            )
            .await?;
            instance.coordinator = coordinator.clone();
            if let Some(ref cat) = instance.wallpaper {
                *self.inner.wallpaper_catalog.lock().unwrap() = Some(cat.clone());
            }
            if let Some(ref tk) = instance.official_tickets {
                self.inner
                    .official_tickets
                    .lock()
                    .unwrap()
                    .insert(plugin_id.to_string(), tk.clone());
            }
            let regs = instance.registrations().await;
            let (st, label) = if mode == PluginIsolationMode::Auto {
                (PluginWorkerHealthState::InProcessFallback, "in-process-fallback")
            } else {
                (PluginWorkerHealthState::InProcess, "in-process")
            };
            (
                ActivePluginRuntime {
                    selfhost:None,
                    playlist_bridge: None,
                    generation,
                    kind: ActiveRuntimeKind::InProcess(Arc::new(instance)),
                },
                regs,
                st,
                label,
            )
        };

        if let Err(err) = self.inner.apply_registrations(plugin_id, regs).await {
            runtime.shutdown().await;
            if plugin_id == super::wallpaper::ID {
                *self.inner.wallpaper_catalog.lock().unwrap() = None;
            }
            self.inner.official_tickets.lock().unwrap().remove(plugin_id);
            return Err(err);
        }

        let pid_opt = runtime.pid();
        self.inner
            .active_runtimes
            .lock()
            .await
            .insert(plugin_id.to_string(), runtime);

        {
            let mut guard = self.inner.health_records.lock().unwrap();
            let rec = guard.entry(plugin_id.to_string()).or_default();
            rec.isolation_mode = mode_label.to_string();
            rec.health_state = health_state;
            rec.pid = pid_opt;
            rec.alive = true;
            rec.memory_limit_bytes = DEFAULT_JS_MEMORY_LIMIT_BYTES;
            rec.last_error = None;
            if was_crashed {
                rec.restart_count = rec.restart_count.saturating_add(1);
            }
        }
        let cleared = {
            let mut guard = self.inner.installed.write().await;
            guard
                .get_mut(plugin_id)
                .is_some_and(|entry_mut| entry_mut.state.last_error.take().is_some())
        };
        if cleared {
            let _ = self.inner.persist_states().await;
        }
        self.inner
            .emit_runtime_event(plugin_id, "started", pid_opt, None);
        Ok(())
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

    /// Returns the active in-process sandboxed runtime instance for `plugin_id` (if running in-process).
    pub async fn get_active_instance(&self, plugin_id: &str) -> Result<Arc<SandboxedPluginInstance>> {
        let rt = self.get_active_runtime(plugin_id).await?;
        match rt.kind {
            ActiveRuntimeKind::InProcess(i) => Ok(i),
            ActiveRuntimeKind::Worker(_) => Err(PluginError::Runtime(format!(
                "plugin `{plugin_id}` is running in out-of-process worker isolation"
            ))),
        }
    }

    /// Invokes a command registered via `commands.register` / `ui.onCommand` on the unified runtime instance.
    pub async fn invoke_command(
        &self,
        plugin_id: &str,
        command_id: &str,
        args: &[Value],
    ) -> Result<Value> {
        if command_id == "we.settings.save"
            && let Some(dir) = args.first().and_then(|v| v["extraDir"].as_str())
        {
            // Ensure active first so wallpaper_catalog is initialized, then authorize on parent Catalog.
            let rt = self.get_active_runtime(plugin_id).await?;
            if let Some(cat) = self.inner.wallpaper_catalog.lock().unwrap().as_ref() {
                cat.authorize(dir)?;
            }
            return rt.invoke_command(command_id, args).await;
        }
        let rt = self.get_active_runtime(plugin_id).await?;
        rt.invoke_command(command_id, args).await
    }

    /// Delivers a declarative GPUI UI interaction back to `onExperienceAction` on the unified runtime instance.
    pub async fn dispatch_experience_action(
        &self,
        plugin_id: &str,
        event: &ExperienceActionEvent,
    ) -> Result<Value> {
        let rt = self.get_active_runtime(plugin_id).await?;
        rt.dispatch_experience_action(event).await
    }

    /// Delivers an experience bridge RPC request to `twilight.experience.onRequest` on the unified runtime instance.
    pub async fn invoke_experience_request(
        &self,
        plugin_id: &str,
        request: &Value,
    ) -> Result<Value> {
        let rt = self.get_active_runtime(plugin_id).await?;
        rt.invoke_experience_request(request).await
    }

    /// Evaluates JS inside an active plugin's isolated worker (or fallback in-process context).
    pub async fn eval_plugin_js(
        &self,
        plugin_id: &str,
        source: &str,
        timeout: Option<Duration>,
    ) -> Result<Value> {
        let rt = self.get_active_runtime(plugin_id).await?;
        let to = timeout.unwrap_or(Duration::from_millis(DEFAULT_RPC_TIMEOUT_MS));
        rt.eval_js(source, to).await
    }

    /// Evaluates a standalone JS snippet (e.g. YTM/KuGou helper) inside an ephemeral isolated worker
    /// with zero filesystem/HostServices privileges, enforced timeout, and memory cap.
    pub async fn eval_ephemeral_js(
        &self,
        scope_id: &str,
        source: &str,
        timeout: Duration,
    ) -> Result<Value> {
        let mode = self.inner.effective_isolation_mode();
        let host_exe = match mode {
            PluginIsolationMode::InProcess => None,
            PluginIsolationMode::StrictWorker => Some(self.inner.resolve_worker_exe().ok_or_else(|| {
                PluginError::Runtime(
                    "twilight-plugin-host executable not found in StrictWorker isolation mode"
                        .into(),
                )
            })?),
            PluginIsolationMode::Auto => self.inner.resolve_worker_exe(),
        };
        if let Some(exe) = host_exe {
            evaluate_ephemeral_js_in_worker(
                &exe,
                scope_id,
                source,
                timeout,
                DEFAULT_JS_MEMORY_LIMIT_BYTES,
                DEFAULT_JS_STACK_SIZE_BYTES,
            )
            .await
        } else {
            eval_ephemeral_js_in_process(
                scope_id,
                source,
                timeout,
                DEFAULT_JS_MEMORY_LIMIT_BYTES,
                DEFAULT_JS_STACK_SIZE_BYTES,
            )
            .await
        }
    }

    /// Deactivates ANY plugin type (`Provider`, `Ui`, `Tool`, `Theme`, `Dsp`), calling JS `deactivate()`
    /// with bounded timeout and removing its runtime, provider registrations, and UI contributions.
    pub async fn deactivate_plugin(&self, id: &str) {
        let _guard = self.inner.lifecycle.lock().await;
        let instance = self.inner.active_runtimes.lock().await.remove(id);
        if id == super::wallpaper::ID {
            *self.inner.wallpaper_catalog.lock().unwrap() = None;
        }
        self.inner.official_tickets.lock().unwrap().remove(id);
        self.inner.clear_plugin_registrations(id).await;
        if let Some(i) = instance {
            i.shutdown().await;
        }
        {
            let mut guard = self.inner.health_records.lock().unwrap();
            if let Some(rec) = guard.get_mut(id) {
                rec.pid = None;
                rec.alive = false;
                if !rec.crash_loop_tripped {
                    rec.health_state = PluginWorkerHealthState::Stopped;
                }
            }
        }
        self.inner.emit_runtime_event(id, "stopped", None, None);
    }

    /// Withdraw actual contributions as well as the persisted switch. Other providers stay live.
    pub async fn deactivate_provider_plugin(&self, id: &str) {
        self.deactivate_plugin(id).await;
    }

    /// Persists enable/disable state for ANY plugin type and starts or stops its sandboxed runtime cleanly.
    pub async fn set_plugin_enabled(
        &self,
        plugin_id: &str,
        enabled: bool,
    ) -> Result<TwilightPluginDescriptor> {
        let _guard = self.inner.management.lock().await;
        self.set_plugin_enabled_unlocked(plugin_id, enabled).await
    }

    async fn set_plugin_enabled_unlocked(&self, plugin_id: &str, enabled: bool) -> Result<TwilightPluginDescriptor> {
        let now = chrono::Utc::now().to_rfc3339();
        let has_main = {
            let mut installed = self.inner.installed.write().await;
            let entry = installed.get_mut(plugin_id).ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;
            entry.state.enabled = enabled;
            entry.state.updated_at = now;
            if !enabled {
                entry.state.last_error = None;
            }
            entry.manifest.main.is_some()
        };
        self.inner.persist_states().await?;

        if enabled {
            if let Some(rec) = self
                .inner
                .health_records
                .lock()
                .unwrap()
                .get_mut(plugin_id)
            {
                rec.crash_loop_tripped = false;
                rec.recent_crash_instants.clear();
            }
            if has_main {
                if let Err(err) = self.ensure_plugin_active(plugin_id).await {
                    let msg = redact_sensitive_text(&err.to_string());
                    if let Some(entry) = self.inner.installed.write().await.get_mut(plugin_id) {
                        entry.state.last_error = Some(msg);
                    }
                    let _ = self.inner.persist_states().await;
                    return Err(err);
                }
            }
            let cleared = {
                let mut guard = self.inner.installed.write().await;
                guard
                    .get_mut(plugin_id)
                    .is_some_and(|entry| entry.state.last_error.take().is_some())
            };
            if cleared {
                let _ = self.inner.persist_states().await;
            }
        } else {
            self.deactivate_plugin(plugin_id).await;
        }

        self.list_descriptors()
            .await
            .into_iter()
            .find(|d| d.manifest.id == plugin_id)
            .ok_or_else(|| PluginError::NotFound(format!("plugin `{plugin_id}` is not installed")))
    }

    /// Lists all active UI contributions registered via `twilight.ui.register(...)` across enabled plugins.
    pub async fn list_ui_contributions(&self) -> Vec<TwilightUiContribution> {
        let installed = self.inner.installed.read().await;
        let contribs = self.inner.ui_contributions.read().await;
        let mut out = Vec::new();
        for (pid, items) in contribs.iter() {
            if installed.get(pid).is_some_and(|e| e.state.enabled) {
                out.extend(items.iter().cloned());
            }
        }
        out
    }

    /// Lists all manifest-declared `contributes.experiences` across installed plugins (including `main: None`).
    pub async fn list_experiences(&self) -> Vec<(String, PluginExperience)> {
        let exps = self.inner.experiences_index.read().await;
        let mut out = Vec::new();
        for (pid, items) in exps.iter() {
            for exp in items {
                out.push((pid.clone(), exp.clone()));
            }
        }
        out
    }

    /// Reads the tail (default 20 KiB) of `plugin_id`'s persistent rotating log file.
    pub async fn read_plugin_logs(
        &self,
        plugin_id: &str,
        max_bytes: Option<usize>,
    ) -> Result<(PathBuf, String)> {
        let log_path = self
            .inner
            .installed
            .read()
            .await
            .get(plugin_id)
            .map(|e| e.log_path.clone())
            .ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;
        let text =
            read_plugin_log_tail(&log_path, max_bytes.unwrap_or(PLUGIN_LOG_DEFAULT_TAIL_BYTES))?;
        Ok((log_path, text))
    }

    /// Clears `plugin_id`'s rotating log file and `.log.1` archive.
    pub async fn clear_plugin_logs(&self, plugin_id: &str) -> Result<()> {
        let log_path = self
            .inner
            .installed
            .read()
            .await
            .get(plugin_id)
            .map(|e| e.log_path.clone())
            .ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;
        clear_plugin_log(&log_path)
    }

    /// Inspects a local `.tep` package without committing it, returning full trust/permission preview evidence.
    pub async fn preview_tep_install(&self, tep_path: &Path) -> Result<TwilightPluginInstallPreview> {
        self.preview_tep_candidate(tep_path).await.map(|(preview,_)|preview)
    }

    /// One bounded archive inspection supplies both the review receipt and full manifest.
    pub async fn preview_tep_candidate(&self, tep_path:&Path)->Result<(TwilightPluginInstallPreview,TwilightPluginManifest)>{
        let staging_root = self
            .inner
            .config
            .data_root
            .join("staging")
            .join(format!("preview-{}", uuid::Uuid::new_v4()));
        let path=tep_path.to_path_buf();
        let (manifest,sha256)=tokio::task::spawn_blocking(move||{
            let bytes=crate::package::read_tep_bytes(&path)?;
            let sha256=hex_sha256(&bytes);
            let extracted=crate::package::extract_tep_bytes(&bytes,&staging_root);
            let _=fs::remove_dir_all(&staging_root);
            Ok::<_,PluginError>((extracted?.manifest,sha256))
        }).await.map_err(|e|PluginError::Runtime(e.to_string()))??;
        let preview=self.build_install_preview(
            &manifest,
            "tep",
            tep_path.to_string_lossy().into_owned(),
            Some(sha256),
            "local-unsigned".to_string(),
            None,
            None,
            false,
            Some(tep_path.to_path_buf()),
        )
        .await?;
        Ok((preview,manifest))
    }

    /// Inspects an unpacked development plugin directory without committing it.
    pub async fn preview_dev_dir_install(&self, dir: &Path) -> Result<TwilightPluginInstallPreview> {
        if !dir.is_dir() {
            return Err(PluginError::InvalidInput(format!(
                "开发插件目录不存在：{}",
                dir.display()
            )));
        }
        let manifest_path = dir.join("plugin.json");
        if !manifest_path.is_file() {
            return Err(PluginError::InvalidInput(format!(
                "所选目录缺少 plugin.json：{}",
                dir.display()
            )));
        }
        let raw = fs::read_to_string(&manifest_path)?;
        let val: Value = serde_json::from_str(&raw)?;
        let manifest = validate_plugin_manifest(&val)?;
        self.build_install_preview(
            &manifest,
            "directory",
            dir.to_string_lossy().into_owned(),
            None,
            "dev-directory".to_string(),
            None,
            None,
            false,
            Some(dir.to_path_buf()),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn build_install_preview(
        &self,
        manifest: &TwilightPluginManifest,
        source_kind: &str,
        source_location: String,
        sha256: Option<String>,
        signature_status: String,
        publisher: Option<String>,
        key_fingerprint_sha256: Option<String>,
        official: bool,
        staged_path: Option<PathBuf>,
    ) -> Result<TwilightPluginInstallPreview> {
        let installed = self.inner.installed.read().await;
        let existing = installed.get(&manifest.id);
        let built_in_blocked = manifest.id == crate::types::INTERNAL_NCM_PLUGIN_ID
            || existing.is_some_and(|e| e.built_in);
        let already_installed_version = existing.map(|e| e.manifest.version.clone());

        let mut risk_warnings = Vec::new();
        if built_in_blocked {
            risk_warnings.push("该 ID 属于系统内置扩展，禁止外部覆盖安装。".into());
        }
        if !official {
            match source_kind {
                "directory" => risk_warnings.push(
                    "来自本地未打包开发目录：仅在开发者模式或明确信任代码来源时安装。".into(),
                ),
                "tep" => risk_warnings.push(
                    "本地 .tep 安装包未经过官方 Ed25519 索引签名核验，请确认包来源可信。".into(),
                ),
                _ => {
                    if signature_status != "valid" {
                        risk_warnings.push(format!(
                            "发布者签名状态为 `{signature_status}`，请谨慎核对 SHA-256 与权限列表。"
                        ));
                    }
                }
            }
        }
        if !crate::version::is_compatible_version_range(
            &manifest.engines.twilight_echo,
            &self.inner.config.host_version,
            true,
        ) {
            risk_warnings.push(format!(
                "插件声明兼容范围 `{}`，当前宿主版本为 `{}`。",
                manifest.engines.twilight_echo, self.inner.config.host_version
            ));
        }
        let compatibility_note = inspect_official_plugin_compatibility(&manifest.id)
            .map(|(badge, note)| format!("{badge}：{note}"));

        Ok(TwilightPluginInstallPreview {
            plugin_id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            author: manifest.author.clone(),
            description: manifest.description.clone(),
            source_kind: source_kind.to_string(),
            source_location,
            sha256,
            signature_status,
            publisher,
            key_fingerprint_sha256,
            official,
            permissions: manifest
                .permissions
                .iter()
                .map(|p| p.as_str().to_string())
                .collect(),
            risk_warnings,
            already_installed_version,
            built_in_blocked,
            compatibility_note,
            staged_path,
        })
    }

    /// Installs an unpacked development plugin directory into `<plugins_dir>/<id>/<version>/`.
    pub async fn install_dev_directory(
        &self,
        dir: &Path,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let _guard = self.inner.management.lock().await;
        if !dir.is_dir() {
            return Err(PluginError::InvalidInput(format!(
                "开发插件目录不存在：{}",
                dir.display()
            )));
        }
        let manifest_path = dir.join("plugin.json");
        if !manifest_path.is_file() {
            return Err(PluginError::InvalidInput(format!(
                "所选目录缺少 plugin.json：{}",
                dir.display()
            )));
        }
        let raw = fs::read_to_string(&manifest_path)?;
        let val: Value = serde_json::from_str(&raw)?;
        let validated = validate_plugin_manifest(&val)?;
        let plugin_id = validated.id.clone();

        if plugin_id == crate::types::INTERNAL_NCM_PLUGIN_ID
            || self
                .inner
                .installed
                .read()
                .await
                .get(&plugin_id)
                .is_some_and(|p| p.built_in)
        {
            return Err(PluginError::InvalidInput(
                "自带插件不能被覆盖安装".into(),
            ));
        }

        let staging_root = self
            .inner
            .config
            .data_root
            .join("staging")
            .join(format!("dev-{}", uuid::Uuid::new_v4()));
        copy_dir_recursive(dir, &staging_root)?;

        let container_dir = self.inner.config.plugins_dir.join(&plugin_id);
        let target_version_dir = container_dir.join(&validated.version);
        self.deactivate_plugin(&plugin_id).await;

        let manifest =
            trial_staged_plugin_candidate(&staging_root, &target_version_dir, |live_dir| {
                let raw = fs::read_to_string(live_dir.join("plugin.json"))?;
                let val: Value = serde_json::from_str(&raw)?;
                validate_plugin_manifest(&val)
            })?;
        let _ = fs::remove_dir_all(&staging_root);
        prune_superseded_versions(&container_dir, &manifest.version);

        self.finalize_installed_entry(
            manifest,
            container_dir,
            target_version_dir,
            TwilightPluginSource::Directory,
            enable_after_install,
        )
        .await
    }

    /// Uninstalls a user plugin cleanly: blocks bundled plugins, stops active runtime (`deactivate()`),
    /// removes `<plugins_dir>/<id>`, optionally removes private data (`remove_data`), and updates state file.
    pub async fn uninstall_plugin(&self, plugin_id: &str, remove_data: bool) -> Result<()> {
        let _guard = self.inner.management.lock().await;
        self.uninstall_plugin_unlocked(plugin_id, remove_data).await
    }

    async fn uninstall_plugin_unlocked(&self, plugin_id: &str, remove_data: bool) -> Result<()> {
        let entry = self
            .inner
            .installed
            .read()
            .await
            .get(plugin_id)
            .cloned()
            .ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;
        if entry.built_in || plugin_id == crate::types::INTERNAL_NCM_PLUGIN_ID {
            return Err(PluginError::InvalidInput(
                "自带插件不能卸载；如需关闭，请在插件页停用".into(),
            ));
        }

        self.deactivate_plugin(plugin_id).await;

        if entry.container_dir.exists() {
            fs::remove_dir_all(&entry.container_dir)?;
        } else if entry.root_dir.exists() {
            fs::remove_dir_all(&entry.root_dir)?;
        }

        if remove_data {
            if entry.data_dir.exists() {
                let _ = fs::remove_dir_all(&entry.data_dir);
            }
            let _ = self.inner.settings_repo.delete_all_for_plugin(plugin_id);
            let _ = clear_plugin_log(&entry.log_path);
            let _ = fs::remove_file(&entry.log_path);
        }

        self.inner.installed.write().await.remove(plugin_id);
        self.inner.experiences_index.write().await.remove(plugin_id);
        self.inner.ui_contributions.write().await.remove(plugin_id);
        self.inner.health_records.lock().unwrap().remove(plugin_id);
        self.inner.persist_states().await?;
        self.inner.provider_epoch.fetch_add(1, Ordering::Release);
        Ok(())
    }

    /// Invokes any mediaProvider method cleanly, transparently waking the plugin if hibernated.
    /// Releases `active_runtimes` mutex before awaiting execution so concurrent slots and plugins proceed freely.
    pub async fn invoke_provider(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
        idempotency_key: Option<&str>,
    ) -> Result<Value> {
        self.invoke_provider_with_options(
            plugin_id,
            provider_id,
            method,
            args,
            ProviderCallOptions {
                idempotency_key: idempotency_key.map(ToString::to_string),
                ..Default::default()
            },
        )
        .await
    }

    async fn account_call_gate(&self,plugin:&str,provider:&str)->Arc<RwLock<()>> {
        self.inner.account_calls.lock().await.entry((plugin.into(),provider.into()))
            .or_insert_with(||Arc::new(RwLock::new(()))).clone()
    }

    /// Keep the captured account stable while this call waits for an RPC slot and executes.
    /// Account changes take the exclusive side of the same gate before entering the plugin.
    pub async fn invoke_account_provider(
        &self, plugin:&str, provider:&str, generation:u64, method:&str,args:&[Value],
    )->Result<Value> {
        let gate=self.account_call_gate(plugin,provider).await;
        let _account=gate.read().await;
        if self.account_generation(plugin,provider).await!=Some(generation) {
            return Err(PluginError::InvalidInput("音源或账号已变化，请重新打开歌单".into()));
        }
        self.provider_call_with_options(plugin,provider,method,args,None,ProviderCall::Regular,None).await
    }

    /// This operation is called only by the desktop account form. An ordinary
    /// plugin invocation or a value written by a plugin cannot authorize a server.
    pub async fn login_with_server_account(&self,plugin:&str,provider:&str,args:&[Value])->Result<Value>{
        let Some(kind)=super::selfhost::Server::pair(plugin,provider) else{return self.invoke_provider(plugin,provider,"loginWithServer",args,None).await};
        self.ensure_plugin_active(plugin).await?;
        let gate=self.account_call_gate(plugin,provider).await;let _account=gate.write().await;
        let binding=self.inner.active_runtimes.lock().await.get(plugin).and_then(|r|r.selfhost.clone()).filter(|b|b.kind==kind);
        let Some(binding)=binding else{return self.invoke_provider_after_account_gate(plugin,provider,"loginWithServer",args,Default::default()).await;};
        let attempt=binding.begin(args.first().and_then(Value::as_str).ok_or_else(||PluginError::InvalidInput("缺少服务器地址".into()))?)?;
        let val=self.invoke_provider_after_account_gate(plugin,provider,"loginWithServer",args,Default::default()).await?;
        if val["loggedIn"]==true {attempt.commit()?;}
        Ok(val)
    }
    /// Invokes a mediaProvider method with explicit priority, timeout override, and cancellation options.
    pub async fn invoke_provider_with_options(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
        options: ProviderCallOptions,
    ) -> Result<Value> {
        let gate=self.account_call_gate(plugin_id,provider_id).await;
        let account_change=method=="logout" || method.starts_with("login") || matches!(method,"openOfficialLogin"|"checkQrLogin");
        let _account=if account_change {Some(gate.write().await)}else{None};
        if method=="logout" && let Some(k)=super::selfhost::Server::pair(plugin_id,provider_id){self.inner.selfhost.bind(k).revoke()?;}
        self.invoke_provider_after_account_gate(plugin_id,provider_id,method,args,options).await
    }
    async fn invoke_provider_after_account_gate(&self,plugin_id:&str,provider_id:&str,method:&str,args:&[Value],options:ProviderCallOptions)->Result<Value>{
        let value = self
            .provider_call_with_options(
                plugin_id,
                provider_id,
                method,
                args,
                options.idempotency_key.as_deref(),
                if options.metadata_signal { ProviderCall::Cancellable } else { ProviderCall::Regular },
                options.timeout_override,
            )
            .await?;
        let signed_in_by_qr = if method == "checkQrLogin" {
            let expected = self
                .inner
                .provider_index
                .read()
                .await
                .get(provider_id)
                .and_then(|p| p.ui.as_ref()?.qr_status_codes.as_ref())
                .map_or(803, |c| c.success);
            value["code"].as_i64() == Some(expected)
        } else {
            false
        };
        if method == "logout"
            || method.starts_with("login")
            || method == "openOfficialLogin"
            || signed_in_by_qr
        {
            if let Some(stamp) = self
                .inner
                .provider_generations
                .write()
                .await
                .get_mut(provider_id)
            {
                *stamp = self.inner.provider_epoch.fetch_add(1, Ordering::AcqRel) + 1;
            }
        }
        Ok(value)
    }

    /// Resolve one logical recording just before playback. Local audio is only
    /// accepted from the bundled NetEase cache service and validated by its host.
    pub async fn resolve_recording(
        &self,
        plugin: &str,
        provider: &str,
        track: &Value,
        quality: &str,
        force: bool,
    ) -> Result<crate::mv_media::RecordingSource> {
        let registration = self
            .list_providers_in_registration_order()
            .await
            .into_iter()
            .find(|p| {
                p.plugin_id == plugin
                    && p.id == provider
                    && p.supported_methods.iter().any(|m| m == "getPlaybackUrl")
                    && p.health.as_ref().is_none_or(|h| h["available"] != false)
            })
            .ok_or_else(|| PluginError::NotFound("音源未安装、未启用或不可用".into()))?;
        let raw = self
            .invoke_provider(
                &registration.plugin_id,
                &registration.id,
                "getPlaybackUrl",
                &[
                    track.clone(),
                    serde_json::json!({"quality":quality,"force":force,"_twilightSourceIdentity":true}),
                ],
                None,
            )
            .await?;
        let src = raw["streamUrl"]
            .as_str()
            .or_else(|| raw["url"].as_str())
            .or_else(|| raw.as_str())
            .ok_or_else(|| PluginError::InvalidInput("音源未返回播放地址".into()))?;
        let expiry = raw["providerSource"]["expiresAt"]
            .as_i64()
            .or_else(|| raw["expiresAt"].as_i64());
        if let Some(k)=super::selfhost::Server::pair(plugin,provider){
            if let Some(binding)=self.inner.active_runtimes.lock().await.get(plugin).and_then(|r|r.selfhost.clone()).filter(|b|b.kind==k) {
                let (url,permit)=binding.resolve_ticket(src)?;
                return Ok(crate::mv_media::RecordingSource::Remote{media:crate::mv_media::GrantedMedia::selfhost(&self.inner.http,url,permit),expires_at:expiry});
            }
        }
        if super::official_bili::is_ticket(src) {
            let media = self
                .inner
                .official_tickets
                .lock()
                .unwrap()
                .get(plugin)
                .and_then(|t| t.resolve(src))
                .ok_or_else(|| PluginError::Security("本次音源会话的媒体授权已失效".into()))?;
            return Ok(crate::mv_media::RecordingSource::Remote {
                media,
                expires_at: expiry,
            });
        }
        if let Some(media) =
            crate::mv_media::GrantedMedia::song(&self.inner.http, src, raw["referer"].as_str())
        {
            return Ok(crate::mv_media::RecordingSource::Remote {
                media,
                expires_at: expiry,
            });
        }
        if plugin == crate::types::INTERNAL_NCM_PLUGIN_ID && std::path::Path::new(src).is_absolute()
        {
            return Ok(crate::mv_media::RecordingSource::ManagedCache(
                std::path::PathBuf::from(src),
            ));
        }
        Err(PluginError::Security("音源返回的播放地址未获授权".into()))
    }

    pub(crate) async fn search_movie_songs(
        &self, plugin: &str, provider: &str, args: &[Value],
    ) -> Result<Value> {
        self.provider_call_with_options(
            plugin, provider, "searchSongs", args, None, ProviderCall::MovieSearch, None,
        ).await
    }

    /// Resolve a movie through an enabled provider and return host-owned media capabilities.
    /// The provider URL and optional CDN Referer never enter a core snapshot or renderer DTO.
    pub async fn resolve_provider_movie(
        &self,
        plugin_id: &str,
        provider_id: &str,
        track: &Value,
        quality: &str,
        force: bool,
    ) -> Result<Option<crate::mv_media::ProviderMovie>> {
        let raw = self
            .invoke_provider(
                plugin_id,
                provider_id,
                "getTrackMv",
                &[
                    track.clone(),
                    serde_json::json!({"quality":quality,"force":force}),
                ],
                None,
            )
            .await?;
        Ok(crate::mv_media::protect(&raw, provider_id, &self.inner.http))
    }

    /// An extra login action is declared by the active provider. Dropping the future
    /// cancels this invocation via its API v4 request context, not the entire plugin.
    pub async fn invoke_login_action(
        &self,
        plugin: &str,
        provider: &str,
        method: &str,
    ) -> Result<Value> {
        let allowed = self
            .list_providers_in_registration_order()
            .await
            .into_iter()
            .any(|p| {
                p.plugin_id == plugin
                    && p.id == provider
                    && p.supported_methods.iter().any(|m| m == method)
                    && p.ui
                        .as_ref()
                        .and_then(|ui| ui.login_extra_actions.as_ref())
                        .is_some_and(|a| a.iter().any(|a| a.method == method))
            });
        if !allowed {
            return Err(PluginError::InvalidInput("当前平台未提供此登录方式".into()));
        }
        let gate=self.account_call_gate(plugin,provider).await;
        let _account=gate.write().await;
        let value = self
            .provider_call_with_options(plugin, provider, method, &[], None, ProviderCall::Cancellable, None)
            .await?;
        if value["loggedIn"] != false
            && let Some(stamp) = self
                .inner
                .provider_generations
                .write()
                .await
                .get_mut(provider)
        {
            *stamp = self.inner.provider_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        }
        Ok(value)
    }

    /// Run a personal-cloud RPC with the invocation signal so cancelling an upload
    /// also cancels its pending upstream authorization/import, not just the desktop future.
    pub async fn cloud_transfer_call(
        &self,
        method: &str,
        args: &[Value],
        key: Option<&str>,
    ) -> Result<Value> {
        if !matches!(
            method,
            "prepareCloudUpload" | "completeCloudUpload" | "getCloudDownloadUrl"
        ) {
            return Err(PluginError::InvalidInput("无效云盘操作".into()));
        }
        self.provider_call_with_options(
            crate::INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            method,
            args,
            key,
            ProviderCall::Cancellable,
            None,
        )
        .await
    }

    /// First-party identification/enrichment calls also receive the API v4 invocation signal.
    pub async fn invoke_metadata_provider(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
    ) -> Result<Value> {
        self.provider_call_with_options(plugin_id, provider_id, method, args, None, ProviderCall::Metadata, None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn provider_call_with_options(
        &self,
        plugin_id: &str,
        provider_id: &str,
        method: &str,
        args: &[Value],
        key: Option<&str>,
        invocation: ProviderCall,
        timeout_override: Option<Duration>,
    ) -> Result<Value> {
        self.inner.idle_tracker.lock().unwrap().begin_rpc(
            plugin_id,
            chrono::Utc::now().timestamp_millis().max(0) as u64,
        );
        let _call = ActiveCall(&self.inner.idle_tracker, plugin_id);
        let rt = self.get_active_runtime(plugin_id).await?;
        let timeout = provider_timeout_for_method(
            method,
            Duration::from_millis(DEFAULT_RPC_TIMEOUT_MS),
            timeout_override,
        );
        let scope=rt.selfhost.as_ref().map(|b|b.generation()).transpose()?;
        if method=="getPlaybackUrl" && let (Some(b),Some(t))=(&rt.selfhost,args.first()){b.check_record_origin(t)?;}
        let call=rt.provider_call(provider_id,method,args,key,invocation,timeout).await;
        #[cfg(feature="provider-fixtures")] if plugin_id=="com.twilightecho.provider.qqmusic" && call.is_err(){self.inner.http.qq_fixture_record(method);}
        let mut result=call?;
        if let (Some(g),Some(b))=(scope,&rt.selfhost) && b.generation()?!=g{return Err(PluginError::Security("自建服务器授权已变化".into()));}
        if method=="getPlaybackUrl" && let Some(binding)=&rt.selfhost{
            let src=result.as_str().or_else(||result["streamUrl"].as_str()).or_else(||result["url"].as_str()).ok_or_else(||PluginError::InvalidInput("音源未返回播放地址".into()))?;
            let ticket=binding.ticket(src)?;
            if Some(binding.generation()?)!=scope{return Err(PluginError::Security("自建服务器授权已变化".into()));}
            return Ok(Value::String(ticket));
        }
        if let Some(binding)=&rt.selfhost {binding.protect_covers(&mut result);if Some(binding.generation()?)!=scope{return Err(PluginError::Security("自建服务器授权已变化".into()));}}
        Ok(result)
    }

    /// Test-only mobile responses; this handle is absent from production builds and plugin APIs.
    #[cfg(feature="provider-fixtures")]
    pub fn fixture_qishui_phone(&self,action:&str)->Result<()>{self.inner.http.fixture_qishui_phone(action)}
    #[cfg(feature="provider-fixtures")]
    pub fn fixture_qq_phone(&self,action:&str)->Result<()>{self.inner.http.fixture_qq_phone(action)}
    #[cfg(feature="provider-fixtures")]
    pub fn fixture_qq_calls(&self)->Vec<String>{self.inner.http.qq_fixture_calls()}
    pub fn selfhost_image_active(&self,id:&str)->bool{self.inner.selfhost.image_active(id)}
    pub async fn fetch_selfhost_image(&self,id:&str)->Result<crate::mv_media::cover::ImageResponse>{self.inner.selfhost.fetch_image(id,&self.inner.http).await}

    /// Updates the host's active playback URL for the idle hibernation loopback playback guard.
    pub async fn set_active_playback_url(&self, url: Option<String>) {
        let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
        self.inner
            .idle_tracker
            .lock()
            .unwrap()
            .set_active_playback_url(url, now_ms);
    }

    /// Hibernates any active plugin whose idle timeout elapsed AND has no RPC or loopback playback guard.
    pub async fn hibernate_idle_plugins(&self, now_ms: u64) -> Vec<String> {
        self.inner.hibernate_idle_plugins_internal(now_ms).await
    }

    /// Installs or atomically upgrades a `.tep` archive into `<plugins_dir>/<id>/<ver>/`
    /// cleanly using `trial_staged_plugin_candidate`.
    pub async fn install_tep_package(
        &self,
        tep_path: &Path,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        self.install_tep_package_with_source(
            tep_path,
            TwilightPluginSource::Tep,
            enable_after_install,
        )
        .await
    }

    /// Installs a `.tep` package recording its origin (`Tep` or `Index`).
    pub async fn install_tep_package_with_source(
        &self,
        tep_path: &Path,
        source: TwilightPluginSource,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let bytes = crate::package::read_tep_bytes(tep_path)?;
        self.install_tep_bytes(&bytes, source, enable_after_install)
            .await
    }

    /// Install only bytes that match the manifest and trust receipt shown to the user.
    pub async fn install_previewed_tep(
        &self,
        preview: &TwilightPluginInstallPreview,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        if preview.source_kind != "tep" || preview.built_in_blocked {
            return Err(PluginError::InvalidInput("扩展包预览无效".into()));
        }
        let bytes = crate::package::read_tep_bytes(Path::new(&preview.source_location))?;
        if preview.sha256.as_deref() != Some(hex_sha256(&bytes).as_str()) {
            return Err(PluginError::Security(
                "扩展包在预览后发生变化，请重新选择并确认".into(),
            ));
        }
        self.install_tep_bytes(&bytes, TwilightPluginSource::Tep, enable_after_install)
            .await
    }

    async fn install_tep_bytes(
        &self,
        bytes: &[u8],
        source: TwilightPluginSource,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let _guard = self.inner.management.lock().await;
        self.install_tep_bytes_unlocked(bytes, source, enable_after_install).await
    }

    async fn install_tep_bytes_unlocked(&self, bytes: &[u8], source: TwilightPluginSource, enable_after_install: bool) -> Result<TwilightPluginManifest> {
        let staging_root = self
            .inner
            .config
            .data_root
            .join("staging")
            .join(uuid::Uuid::new_v4().to_string());
        let candidate=bytes.to_vec();let staging=staging_root.clone();
        let extraction=tokio::task::spawn_blocking(move||crate::package::extract_tep_bytes(&candidate,&staging)).await.map_err(|e|PluginError::Runtime(e.to_string()))?;
        let extracted = match extraction {
            Ok(p) => p,
            Err(e) => {
                let _ = fs::remove_dir_all(&staging_root);
                return Err(e);
            }
        };
        let plugin_id = extracted.manifest.id.clone();
        if plugin_id == crate::types::INTERNAL_NCM_PLUGIN_ID
            || self
                .inner
                .installed
                .read()
                .await
                .get(&plugin_id)
                .is_some_and(|p| p.built_in)
        {
            let _ = fs::remove_dir_all(&staging_root);
            return Err(PluginError::InvalidInput(
                "自带插件不能被覆盖安装".into(),
            ));
        }

        let container_dir = self.inner.config.plugins_dir.join(&plugin_id);
        let target_version_dir = container_dir.join(&extracted.manifest.version);
        self.deactivate_plugin(&plugin_id).await;

        let package_dir = extracted.package_root.clone();
        let manifest =
            trial_staged_plugin_candidate(&package_dir, &target_version_dir, |live_dir| {
                let raw = fs::read_to_string(live_dir.join("plugin.json"))?;
                let val: Value = serde_json::from_str(&raw)?;
                validate_plugin_manifest(&val)
            })?;
        let _ = fs::remove_dir_all(&staging_root);
        prune_superseded_versions(&container_dir, &manifest.version);

        self.finalize_installed_entry(
            manifest,
            container_dir,
            target_version_dir,
            source,
            enable_after_install,
        )
        .await
    }

    async fn finalize_installed_entry(
        &self,
        manifest: TwilightPluginManifest,
        container_dir: PathBuf,
        version_root: PathBuf,
        source: TwilightPluginSource,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let plugin_id = manifest.id.clone();
        let now = chrono::Utc::now().to_rfc3339();
        let prev_installed_at = self
            .inner
            .installed
            .read()
            .await
            .get(&plugin_id)
            .map(|e| e.state.installed_at.clone());
        let data_dir = self.inner.config.data_root.join("storage").join(&plugin_id);
        let log_path = resolve_plugin_log_path(&self.inner.config.data_root, &plugin_id);
        let state = TwilightPluginStateRecord {
            enabled: enable_after_install,
            installed_at: prev_installed_at.unwrap_or_else(|| now.clone()),
            updated_at: now,
            source,
            active_version: Some(manifest.version.clone()),
            last_error: None,
            native_dsp_parameters: None,
        };

        let exps = normalize_experiences(
            manifest.api_version,
            &manifest.plugin_type,
            &manifest.permissions,
            manifest.contributes.as_ref(),
        )
        .unwrap_or_default();
        if exps.is_empty() {
            self.inner.experiences_index.write().await.remove(&plugin_id);
        } else {
            self.inner
                .experiences_index
                .write()
                .await
                .insert(plugin_id.clone(), exps);
        }

        let has_main = manifest.main.is_some();
        self.inner.installed.write().await.insert(
            plugin_id.clone(),
            InstalledPluginEntry {
                manifest: manifest.clone(),
                container_dir,
                root_dir: version_root,
                data_dir,
                log_path,
                state,
                built_in: false,
            },
        );
        self.inner.persist_states().await?;
        self.inner.provider_epoch.fetch_add(1, Ordering::Release);

        if enable_after_install && has_main {
            if let Err(err) = self.ensure_plugin_active(&plugin_id).await {
                if let Some(entry) = self.inner.installed.write().await.get_mut(&plugin_id) {
                    entry.state.last_error = Some(redact_sensitive_text(&err.to_string()));
                }
                let _ = self.inner.persist_states().await;
            }
        }
        Ok(manifest)
    }

    pub async fn list_descriptors(&self) -> Vec<TwilightPluginDescriptor> {
        let installed = self.inner.installed.read().await;
        let active = self.inner.active_runtimes.lock().await;
        let mut out = Vec::with_capacity(installed.len());
        for (id, entry) in installed.iter() {
            let is_running = active.get(id).is_some_and(ActivePluginRuntime::is_alive);
            let status = if entry.state.last_error.is_some() {
                TwilightPluginStatus::Failed
            } else if entry.state.enabled || is_running {
                TwilightPluginStatus::Enabled
            } else {
                TwilightPluginStatus::Disabled
            };
            out.push(TwilightPluginDescriptor {
                manifest: entry.manifest.clone(),
                status,
                enabled: entry.state.enabled,
                requested_enabled: Some(entry.state.enabled),
                built_in: entry.built_in,
                error: entry.state.last_error.clone(),
                is_dsp: entry
                    .manifest
                    .plugin_type
                    .contains(&TwilightPluginType::Dsp),
                source: format!("{:?}", entry.state.source).to_lowercase(),
                installed_at: Some(entry.state.installed_at.clone()),
                updated_at: Some(entry.state.updated_at.clone()),
                paths: crate::types::TwilightPluginPaths {
                    root: entry.container_dir.clone(),
                    version_root: entry.root_dir.clone(),
                    manifest_path: entry.root_dir.join("plugin.json"),
                    data_dir: entry.data_dir.clone(),
                    log_path: entry.log_path.clone(),
                },
            });
        }
        out
    }

    /// Identity of the enabled contributor and its stored account/configuration epoch.
    /// Only file metadata is needed; no settings or credentials cross this boundary.
    pub async fn browse_identity(
        &self,
        provider: &str,
    ) -> Result<Option<(TwilightMediaProviderRegistration, String)>> {
        let Some(p) = self
            .list_providers_in_registration_order()
            .await
            .into_iter()
            .find(|p| p.id == provider)
        else {
            return Ok(None);
        };
        let installed = self.inner.installed.read().await;
        let Some(owner) = installed.get(&p.plugin_id).filter(|v| v.state.enabled) else {
            return Ok(None);
        };
        let Some(revision) = self
            .inner
            .provider_generations
            .read()
            .await
            .get(provider)
            .copied()
        else {
            return Ok(None);
        };
        let stamp = serde_json::json!([
            p.plugin_id,
            owner.manifest.version,
            revision,
            self.inner.settings_repo.metadata_storage_epoch(&p.plugin_id)?
        ])
        .to_string();
        Ok(Some((p, stamp)))
    }

    /// Account-bound jobs must survive unrelated settings writes (e.g. the provider's
    /// persisted idempotency receipt after publishing a cloud song).
    pub async fn account_generation(&self, plugin: &str, provider: &str) -> Option<u64> {
        let regs = self.inner.provider_index.read().await;
        let p = regs.get(provider)?;
        if p.plugin_id != plugin
            || p.health.as_ref().is_some_and(|h| h["available"] == false)
        {
            return None;
        }
        self.inner
            .provider_generations
            .read()
            .await
            .get(provider)
            .copied()
    }

    pub fn provider_epoch(&self) -> u64 {
        self.inner.provider_epoch.load(Ordering::Acquire)
    }

    pub async fn list_registered_providers(&self) -> Vec<TwilightMediaProviderRegistration> {
        self.inner
            .provider_index
            .read()
            .await
            .values()
            .cloned()
            .collect()
    }

    /// Source-prefix collection pagination preserves provider registration order.
    pub async fn list_providers_in_registration_order(
        &self,
    ) -> Vec<TwilightMediaProviderRegistration> {
        let index = self.inner.provider_index.read().await;
        let order = self.inner.provider_order.read().await;
        let installed = self.inner.installed.read().await;
        order
            .iter()
            .filter_map(|id| index.get(id))
            .filter(|p| {
                installed
                    .get(&p.plugin_id)
                    .is_some_and(|entry| entry.state.enabled)
            })
            .cloned()
            .collect()
    }

    pub async fn shutdown_all(&self) {
        self.inner.shutting_down.store(true, Ordering::Release);
        if let Some(h) = self.idle_task.lock().unwrap().take() {
            h.abort();
        }
        let instances: Vec<ActivePluginRuntime> = {
            let mut active = self.inner.active_runtimes.lock().await;
            let mut list = Vec::with_capacity(active.len());
            let keys: Vec<String> = active.keys().cloned().collect();
            for k in keys {
                if let Some(inst) = active.remove(&k) {
                    list.push(inst);
                }
            }
            list
        };
        *self.inner.wallpaper_catalog.lock().unwrap() = None;
        self.inner.official_tickets.lock().unwrap().clear();
        for inst in instances {
            inst.shutdown().await;
        }
        let _ = self.inner.qishui_auth.clear(None).await;
    }
}

fn resolve_plugin_log_path(data_root: &Path, plugin_id: &str) -> PathBuf {
    let base = if data_root
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "plugin-data")
    {
        data_root.parent().unwrap_or(data_root)
    } else {
        data_root
    };
    base.join("logs")
        .join("plugins")
        .join(format!("{plugin_id}.log"))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    let canon_src = fs::canonicalize(src)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            return Err(PluginError::Security(format!(
                "dev plugin directory must not contain symlinks: {}",
                path.display()
            )));
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            let canon_child = fs::canonicalize(&path)?;
            if !canon_child.starts_with(&canon_src) {
                return Err(PluginError::Security(format!(
                    "dev plugin directory escaped root: {}",
                    path.display()
                )));
            }
            copy_dir_recursive(&path, &target)?;
        } else if file_type.is_file() {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn prune_superseded_versions(container_dir: &Path, active_version: &str) {
    let Ok(entries) = fs::read_dir(container_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == active_version || name_str.contains(".rollback-") {
            continue;
        }
        let p = entry.path();
        if p.is_dir() {
            let _ = fs::remove_dir_all(p);
        } else if p.is_file() {
            let _ = fs::remove_file(p);
        }
    }
}

fn resolve_plugin_version_root(
    container_dir: &Path,
    persisted: &BTreeMap<String, TwilightPluginStateRecord>,
) -> Option<PathBuf> {
    if container_dir.join("plugin.json").is_file() {
        return Some(container_dir.to_path_buf());
    }
    let dir_name = container_dir.file_name()?.to_string_lossy();
    if let Some(active_ver) = persisted
        .get(dir_name.as_ref())
        .and_then(|s| s.active_version.as_deref())
    {
        let candidate = container_dir.join(active_ver);
        if candidate.join("plugin.json").is_file() {
            return Some(candidate);
        }
    }
    let mut candidates: Vec<(String, PathBuf)> = fs::read_dir(container_dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_dir() && path.join("plugin.json").is_file() {
                Some((entry.file_name().to_string_lossy().into_owned(), path))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by(|a, b| {
        crate::version::compare_semver(&a.0, &b.0).unwrap_or_else(|_| a.0.cmp(&b.0))
    });
    candidates.pop().map(|(_, p)| p)
}

fn scan_plugins_dir(
    dir: &Path,
    data_root: &Path,
    persisted: &BTreeMap<String, TwilightPluginStateRecord>,
    built_in: bool,
    default_source: TwilightPluginSource,
    out: &mut BTreeMap<String, InstalledPluginEntry>,
) -> Result<()> {
    for item in fs::read_dir(dir)? {
        let item = item?;
        let container_dir = item.path();
        if !container_dir.is_dir() {
            continue;
        }
        let Some(version_root) = resolve_plugin_version_root(&container_dir, persisted) else {
            continue;
        };
        let manifest_path = version_root.join("plugin.json");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            tracing::warn!("ignoring invalid JSON in {}", manifest_path.display());
            continue;
        };
        let manifest = match validate_plugin_manifest(&val) {
            Ok(m) => m,
            Err(err) => {
                tracing::warn!(
                    "ignoring invalid plugin manifest {}: {err}",
                    manifest_path.display()
                );
                continue;
            }
        };
        if !built_in
            && (manifest.id == crate::types::INTERNAL_NCM_PLUGIN_ID
                || out.get(&manifest.id).is_some_and(|p| p.built_in))
        {
            continue;
        }
        let now = chrono::Utc::now().to_rfc3339();
        let state = persisted
            .get(&manifest.id)
            .cloned()
            .unwrap_or(TwilightPluginStateRecord {
                enabled: built_in,
                installed_at: now.clone(),
                updated_at: now,
                source: default_source,
                active_version: Some(manifest.version.clone()),
                last_error: None,
                native_dsp_parameters: None,
            });
        let data_dir = data_root.join("storage").join(&manifest.id);
        let log_path = resolve_plugin_log_path(data_root, &manifest.id);
        out.insert(
            manifest.id.clone(),
            InstalledPluginEntry {
                manifest,
                container_dir,
                root_dir: version_root,
                data_dir,
                log_path,
                state,
                built_in,
            },
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
