//! Unified sandboxed plugin host (`PluginManager` + `SandboxedPluginInstance`):
//! manages on-demand `rquickjs` lifetimes, dependency DAG planning, lazy wakeups,
//! idle hibernation with loopback playback protection, `.tep` transactional installs, and RPC dispatch.

use crate::error::{PluginError, Result};
use crate::experience::ExperienceActionEvent;
use crate::manifest::validate_plugin_manifest;
use crate::ncm::gateway::PureRustNcmGateway;
use crate::package::{
    PluginSettingsRepository, PluginStatePersistence, extract_tep_package,
    trial_staged_plugin_candidate,
};
use crate::proxy::ProxyAwareHttpClient;
use crate::runtime::coordinator::{
    DEFAULT_HOST_IDLE_HIBERNATE_MS, PluginHostIdleTracker, PluginRpcCoordinator,
};
use crate::runtime::host_api::async_trait_shim::{HostServices, NoopHostServices};
use crate::runtime::host_api::{
    HostApiDeps, PluginRuntimeRegistrations, install_twilight_host_api,
};
use crate::runtime::polyfills::{
    PluginModuleLoader, PluginModuleResolver, SandboxHostShared, install_runtime_polyfills,
};
use crate::runtime::qishui::QishuiAuthBridge;
use crate::types::{
    TwilightMediaProviderRegistration, TwilightPluginDescriptor, TwilightPluginManifest,
    TwilightPluginSource, TwilightPluginStateRecord, TwilightPluginStatus, TwilightPluginType,
};
use crate::version::{PluginDependencyRecord, PluginStartupPlan, plan_plugin_startup};
use rquickjs::{AsyncContext, AsyncRuntime, Ctx, Function, Module, Value as JsValue};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, RwLock, oneshot};
use tokio::task::JoinHandle;

pub const DEFAULT_JS_MEMORY_LIMIT_BYTES: usize = 128 * 1024 * 1024;
pub const DEFAULT_JS_STACK_SIZE_BYTES: usize = 2 * 1024 * 1024;
pub const DEFAULT_ACTIVATION_TIMEOUT_MS: u64 = 15_000;
pub const DEFAULT_RPC_TIMEOUT_MS: u64 = 30_000;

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
struct InterruptWatchdog {
    cancel: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl InterruptWatchdog {
    fn arm(
        interrupt_flag: Arc<AtomicBool>,
        shutting_down: Arc<AtomicBool>,
        timeout: Duration,
    ) -> Self {
        if !shutting_down.load(Ordering::SeqCst) {
            interrupt_flag.store(false, Ordering::SeqCst);
        }
        let cancel = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let cancel_bg = cancel.clone();
        let handle = std::thread::spawn(move || {
            let (lock, cv) = &*cancel_bg;
            let Ok(mut done) = lock.lock() else {
                return;
            };
            let deadline = std::time::Instant::now() + timeout;
            while !*done {
                let rem = deadline.saturating_duration_since(std::time::Instant::now());
                if rem.is_zero() {
                    interrupt_flag.store(true, Ordering::SeqCst);
                    break;
                }
                let Ok((guard, wait_res)) = cv.wait_timeout(done, rem) else {
                    break;
                };
                done = guard;
                if wait_res.timed_out() && !*done {
                    interrupt_flag.store(true, Ordering::SeqCst);
                    break;
                }
            }
        });
        Self {
            cancel,
            handle: Some(handle),
        }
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

/// Live sandboxed `rquickjs` instance for a single active plugin.
pub struct SandboxedPluginInstance {
    manifest: TwilightPluginManifest,
    shared: SandboxHostShared,
    coordinator: PluginRpcCoordinator,
    registrations: Arc<Mutex<PluginRuntimeRegistrations>>,
    rpc_timeout: Duration,
    interrupt_flag: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
    runtime_handles: tokio::sync::RwLock<Option<RuntimeHandles>>,
}

impl SandboxedPluginInstance {
    /// Spawns an isolated `rquickjs` runtime, injects Twilight v4 host APIs + polyfills,
    /// loads the plugin's ESM or CJS entrypoint, and awaits `activate(context)`.
    pub async fn start_and_activate(cfg: SandboxLaunchConfig) -> Result<Self> {
        let rt = AsyncRuntime::new().map_err(|e| PluginError::Runtime(e.to_string()))?;
        rt.set_memory_limit(cfg.memory_limit_bytes).await;
        rt.set_max_stack_size(cfg.max_stack_size_bytes).await;

        let interrupt_flag = Arc::new(AtomicBool::new(false));
        let shutting_down = Arc::new(AtomicBool::new(false));
        let flag_for_qjs = interrupt_flag.clone();
        rt.set_interrupt_handler(Some(Box::new(move || flag_for_qjs.load(Ordering::Relaxed))))
            .await;

        let resolver = PluginModuleResolver::new(cfg.plugin_root.clone())?;
        let loader = PluginModuleLoader::new(cfg.plugin_root.clone())?;
        rt.set_loader(resolver, loader).await;

        let ctx = AsyncContext::full(&rt)
            .await
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let drive_task = tokio::spawn(rt.drive());

        let registrations = Arc::new(Mutex::new(PluginRuntimeRegistrations::default()));
        let shared = SandboxHostShared {
            plugin_id: cfg.manifest.id.clone(),
            plugin_root: cfg.plugin_root.clone(),
            permissions: Arc::new(cfg.manifest.permissions.iter().copied().collect()),
            http: cfg.http,
            allow_loopback_http: cfg.allow_loopback_http,
            next_id: Arc::new(AtomicU64::new(1)),
            timer_tasks: Arc::new(Mutex::new(Default::default())),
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
                install_twilight_host_api(&c, shared.clone(), host_deps)?;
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
            .execute(idempotency_key, || async {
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

    async fn call_js_bridge(&self, bridge_fn_name: &str, params_arr: Value) -> Result<Value> {
        let ctx = self.clone_async_ctx().await?;
        let rpc_id = self
            .shared
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.shared.pending_rpcs.lock().await.insert(rpc_id, tx);

        let _watchdog = if !self.shutting_down.load(Ordering::SeqCst) {
            Some(InterruptWatchdog::arm(
                self.interrupt_flag.clone(),
                self.shutting_down.clone(),
                self.rpc_timeout,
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

        let dispatch_res: Result<()> = ctx
            .with(|c| {
                let internal: rquickjs::Object = c
                    .globals()
                    .get("__twilight_internal")
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
                let bridge_fn: Function = internal
                    .get(fn_name.as_str())
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
                if let Some(third) = a2 {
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
            if self.interrupt_flag.load(Ordering::SeqCst) {
                return Err(PluginError::Timeout(format!(
                    "plugin `{}` RPC `{bridge_fn_name}` exceeded {}ms CPU/wall timeout (interrupted)",
                    self.manifest.id,
                    self.rpc_timeout.as_millis()
                )));
            }
            return Err(err);
        }

        let raw_json = tokio::time::timeout(self.rpc_timeout, rx)
            .await
            .map_err(|_| {
                self.interrupt_flag.store(true, Ordering::SeqCst);
                PluginError::Timeout(format!(
                    "plugin `{}` RPC `{bridge_fn_name}` timed out after {}ms",
                    self.manifest.id,
                    self.rpc_timeout.as_millis()
                ))
            })?
            .map_err(|_| PluginError::Runtime("RPC response channel closed".into()))??;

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

fn format_js_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> String {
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

/// Top-level Zero-WebView2 plugin host orchestrator owning discovery, DAG startup,
/// lazy on-demand `rquickjs` runtimes, idle hibernation, NCM gateway, and `.tep` updates.
pub struct PluginManager {
    config: PluginManagerConfig,
    http: ProxyAwareHttpClient,
    ncm_gateway: PureRustNcmGateway,
    qishui_auth: QishuiAuthBridge,
    settings_repo: PluginSettingsRepository,
    state_store: PluginStatePersistence,
    host_services: Arc<dyn HostServices>,
    installed: Arc<RwLock<BTreeMap<String, InstalledPluginEntry>>>,
    active_runtimes: Arc<Mutex<BTreeMap<String, Arc<SandboxedPluginInstance>>>>,
    provider_index: Arc<RwLock<BTreeMap<String, TwilightMediaProviderRegistration>>>,
    idle_tracker: Arc<Mutex<PluginHostIdleTracker>>,
}

impl PluginManager {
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

        Self {
            config,
            http,
            ncm_gateway,
            qishui_auth: QishuiAuthBridge::new(),
            settings_repo,
            state_store,
            host_services: host_services.unwrap_or_else(|| Arc::new(NoopHostServices)),
            installed: Arc::new(RwLock::new(BTreeMap::new())),
            active_runtimes: Arc::new(Mutex::new(BTreeMap::new())),
            provider_index: Arc::new(RwLock::new(BTreeMap::new())),
            idle_tracker: Arc::new(Mutex::new(idle_tracker)),
        }
    }

    pub fn ncm_gateway(&self) -> &PureRustNcmGateway {
        &self.ncm_gateway
    }

    pub fn settings_repository(&self) -> &PluginSettingsRepository {
        &self.settings_repo
    }

    pub fn qishui_auth(&self) -> &QishuiAuthBridge {
        &self.qishui_auth
    }

    /// Scans user & bundled plugin directories, validates manifests, and plans startup order.
    pub async fn discover_plugins(&self) -> Result<PluginStartupPlan> {
        let persisted = self.state_store.load()?;
        let mut found = BTreeMap::new();

        if let Some(bundled) = &self.config.bundled_plugins_dir
            && bundled.is_dir()
        {
            scan_plugins_dir(
                bundled,
                &self.config.data_root,
                &persisted,
                true,
                TwilightPluginSource::Bundled,
                &mut found,
            )?;
        }

        if self.config.plugins_dir.is_dir() {
            scan_plugins_dir(
                &self.config.plugins_dir,
                &self.config.data_root,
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
        *self.installed.write().await = found;
        Ok(plan)
    }

    /// Ensures all dependency plugins and `plugin_id` itself are active (lazy / on-demand wake from hibernation).
    pub async fn ensure_plugin_active(&self, plugin_id: &str) -> Result<()> {
        if self.active_runtimes.lock().await.contains_key(plugin_id) {
            return Ok(());
        }

        let entry = self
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

        let deps: Vec<String> = entry
            .manifest
            .dependencies
            .as_ref()
            .map(|d| d.keys().cloned().collect())
            .unwrap_or_default();
        for dep_id in deps {
            Box::pin(self.ensure_plugin_active(&dep_id)).await?;
        }

        let launch_cfg = SandboxLaunchConfig {
            manifest: entry.manifest.clone(),
            plugin_root: entry.root_dir.clone(),
            data_dir: entry.data_dir.clone(),
            settings_repo: self.settings_repo.clone(),
            http: self.http.clone(),
            ncm_gateway: Some(self.ncm_gateway.clone()),
            official_ncm_login_available: self.config.official_ncm_login_available,
            qishui_auth: self.qishui_auth.clone(),
            host_services: self.host_services.clone(),
            allow_loopback_http: self.config.allow_loopback_http,
            memory_limit_bytes: DEFAULT_JS_MEMORY_LIMIT_BYTES,
            max_stack_size_bytes: DEFAULT_JS_STACK_SIZE_BYTES,
            activation_timeout: Duration::from_millis(DEFAULT_ACTIVATION_TIMEOUT_MS),
            rpc_timeout: Duration::from_millis(DEFAULT_RPC_TIMEOUT_MS),
        };

        let instance = SandboxedPluginInstance::start_and_activate(launch_cfg).await?;
        let regs = instance.registrations().await;
        {
            let mut idx = self.provider_index.write().await;
            for (pid, reg) in regs.providers {
                idx.insert(pid, reg);
            }
        }
        self.active_runtimes
            .lock()
            .await
            .insert(plugin_id.to_string(), Arc::new(instance));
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
        let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
        self.idle_tracker.lock().await.begin_rpc(plugin_id, now_ms);
        let ensure_res = self.ensure_plugin_active(plugin_id).await;
        if let Err(err) = ensure_res {
            self.idle_tracker.lock().await.end_rpc(plugin_id, now_ms);
            return Err(err);
        }

        let inst_opt = {
            let runtimes = self.active_runtimes.lock().await;
            runtimes.get(plugin_id).cloned()
        };
        let Some(inst) = inst_opt else {
            self.idle_tracker.lock().await.end_rpc(plugin_id, now_ms);
            return Err(PluginError::Runtime(format!(
                "plugin `{plugin_id}` missing after activation"
            )));
        };

        let res = inst
            .invoke_provider_method(provider_id, method, args, idempotency_key)
            .await;

        let finish_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
        self.idle_tracker.lock().await.end_rpc(plugin_id, finish_ms);
        res
    }

    /// Updates the host's active playback URL for the idle hibernation loopback playback guard.
    pub async fn set_active_playback_url(&self, url: Option<String>) {
        let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
        self.idle_tracker
            .lock()
            .await
            .set_active_playback_url(url, now_ms);
    }

    /// Hibernates any active plugin whose idle timeout elapsed AND has no RPC or loopback playback guard.
    pub async fn hibernate_idle_plugins(&self, now_ms: u64) -> Vec<String> {
        let candidate_ids: Vec<String> = {
            let runtimes = self.active_runtimes.lock().await;
            let tracker = self.idle_tracker.lock().await;
            runtimes
                .keys()
                .filter(|id| tracker.should_hibernate(id, now_ms))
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
            inst.shutdown().await;
            hibernated.push(id);
        }
        hibernated
    }

    /// Installs or atomically upgrades a `.tep` archive cleanly using `trial_staged_plugin_candidate`.
    pub async fn install_tep_package(
        &self,
        tep_path: &Path,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let staging_root = self
            .config
            .data_root
            .join("staging")
            .join(uuid::Uuid::new_v4().to_string());
        let extracted = extract_tep_package(tep_path, &staging_root)?;
        let plugin_id = extracted.manifest.id.clone();
        let target_dir = self.config.plugins_dir.join(&plugin_id);

        let running_opt = self.active_runtimes.lock().await.remove(&plugin_id);
        if let Some(running) = running_opt {
            running.shutdown().await;
        }

        let package_dir = extracted.package_root.clone();
        let manifest = trial_staged_plugin_candidate(&package_dir, &target_dir, |live_dir| {
            let raw = fs::read_to_string(live_dir.join("plugin.json"))?;
            let val: Value = serde_json::from_str(&raw)?;
            validate_plugin_manifest(&val)
        })?;
        let _ = fs::remove_dir_all(&staging_root);

        let now = chrono::Utc::now().to_rfc3339();
        let data_dir = self.config.data_root.join("storage").join(&plugin_id);
        let log_path = self
            .config
            .data_root
            .join("logs")
            .join(format!("{plugin_id}.log"));
        let state = TwilightPluginStateRecord {
            enabled: enable_after_install,
            installed_at: now.clone(),
            updated_at: now,
            source: TwilightPluginSource::Tep,
            active_version: Some(manifest.version.clone()),
            last_error: None,
            native_dsp_parameters: None,
        };

        self.installed.write().await.insert(
            plugin_id.clone(),
            InstalledPluginEntry {
                manifest: manifest.clone(),
                root_dir: target_dir,
                data_dir,
                log_path,
                state,
                built_in: false,
            },
        );
        self.persist_states().await?;
        Ok(manifest)
    }

    pub async fn list_descriptors(&self) -> Vec<TwilightPluginDescriptor> {
        let installed = self.installed.read().await;
        let active = self.active_runtimes.lock().await;
        let mut out = Vec::with_capacity(installed.len());
        for (id, entry) in installed.iter() {
            let is_running = active.contains_key(id);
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
                    root: entry.root_dir.clone(),
                    version_root: entry.root_dir.clone(),
                    manifest_path: entry.root_dir.join("plugin.json"),
                    data_dir: entry.data_dir.clone(),
                    log_path: entry.log_path.clone(),
                },
            });
        }
        out
    }

    pub async fn list_registered_providers(&self) -> Vec<TwilightMediaProviderRegistration> {
        self.provider_index.read().await.values().cloned().collect()
    }

    pub async fn shutdown_all(&self) {
        let instances: Vec<Arc<SandboxedPluginInstance>> = {
            let mut active = self.active_runtimes.lock().await;
            let mut list = Vec::with_capacity(active.len());
            let keys: Vec<String> = active.keys().cloned().collect();
            for k in keys {
                if let Some(inst) = active.remove(&k) {
                    list.push(inst);
                }
            }
            list
        };
        for inst in instances {
            inst.shutdown().await;
        }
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
        let root = item.path();
        if !root.is_dir() {
            continue;
        }
        let manifest_path = root.join("plugin.json");
        if !manifest_path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&manifest_path)?;
        let val: Value = serde_json::from_str(&raw)?;
        let manifest = validate_plugin_manifest(&val)?;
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
        let log_path = data_root.join("logs").join(format!("{}.log", manifest.id));
        out.insert(
            manifest.id.clone(),
            InstalledPluginEntry {
                manifest,
                root_dir: root,
                data_dir,
                log_path,
                state,
                built_in,
            },
        );
    }
    Ok(())
}
