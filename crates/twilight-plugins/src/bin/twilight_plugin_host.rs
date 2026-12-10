//! Out-of-process QuickJS plugin worker host (`twilight-plugin-host`).
//! Receives `ParentToChild` commands over Windows Named Pipes (or Unix socket on non-Windows)
//! and executes a single `SandboxedPluginInstance` (or ephemeral JS evaluation scope) in isolation.

use rquickjs::{AsyncContext, AsyncRuntime, Function};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, RwLock, mpsc, oneshot};
use twilight_plugins::PluginError;
use twilight_plugins::package::PluginSettingsRepository;
use twilight_plugins::proxy::ProxyAwareHttpClient;
use twilight_plugins::runtime::manager::{
    MAX_SAFE_JS_STACK_SIZE_BYTES, SandboxLaunchConfig, SandboxedPluginInstance,
};
use twilight_plugins::runtime::qishui::QishuiAuthBridge;
use twilight_plugins::runtime::worker_host::{IpcHostServices, WorkerReverseBridge, win32};
use twilight_plugins::runtime::worker_protocol::{
    ChildToParent, MAX_LARGE_FRAME_BYTES, ParentToChild, PluginRuntimeRegistrationsSnapshot,
    WireError, WorkerInitConfig, read_framed_json, write_framed_json,
};

struct LocalInterruptWatchdog {
    cancel: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    timed_out: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LocalInterruptWatchdog {
    fn arm_deferred_clear(
        interrupt_flag: Arc<AtomicBool>,
        shutting_down: Arc<AtomicBool>,
        timeout: Duration,
    ) -> Self {
        let _ = shutting_down;
        let cancel = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let timed_out = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let timed_out_bg = Arc::clone(&timed_out);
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

    fn is_timed_out(&self) -> bool {
        self.timed_out.load(Ordering::SeqCst)
    }
}

impl Drop for LocalInterruptWatchdog {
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
struct CancelledRpcSet {
    order: VecDeque<u64>,
    set: HashSet<u64>,
}

impl CancelledRpcSet {
    fn record(&mut self, id: u64) {
        if self.set.insert(id) {
            self.order.push_back(id);
            while self.order.len() > 1024 {
                if let Some(old) = self.order.pop_front() {
                    self.set.remove(&old);
                }
            }
        }
    }

    fn take(&mut self, id: u64) -> bool {
        self.set.remove(&id)
    }
}

#[derive(Default)]
struct EphemeralCancelState {
    early: CancelledRpcSet,
    in_flight: HashMap<u64, Arc<AtomicBool>>,
    current_ctx_rpc: Option<u64>,
}

struct EphemeralInFlightGuard<'a> {
    state: &'a std::sync::Mutex<EphemeralCancelState>,
    id: u64,
}

impl Drop for EphemeralInFlightGuard<'_> {
    fn drop(&mut self) {
        self.state.lock().unwrap().in_flight.remove(&self.id);
    }
}

struct ActiveEphemeralCtxGuard<'a> {
    state: &'a std::sync::Mutex<EphemeralCancelState>,
    id: u64,
    interrupt_flag: &'a AtomicBool,
    shutting_down: &'a AtomicBool,
}

impl Drop for ActiveEphemeralCtxGuard<'_> {
    fn drop(&mut self) {
        {
            let mut st = self.state.lock().unwrap();
            if st.current_ctx_rpc == Some(self.id) {
                st.current_ctx_rpc = None;
            }
        }
        if !self.shutting_down.load(Ordering::SeqCst) {
            self.interrupt_flag.store(false, Ordering::SeqCst);
        }
    }
}

#[derive(Clone)]
enum WorkerRunner {
    Plugin(Arc<SandboxedPluginInstance>),
    Ephemeral(Arc<EphemeralJsRunner>),
}

struct EphemeralJsRunner {
    ctx: AsyncContext,
    rt: AsyncRuntime,
    drive_task: tokio::task::JoinHandle<()>,
    interrupt_flag: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<std::result::Result<String, String>>>>>,
    cancelled: std::sync::Mutex<EphemeralCancelState>,
}

impl EphemeralJsRunner {
    async fn start(memory_limit_bytes: usize, max_stack_size_bytes: usize) -> Result<Arc<Self>, String> {
        let rt = AsyncRuntime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(memory_limit_bytes).await;
        rt.set_max_stack_size(max_stack_size_bytes.clamp(64 * 1024, MAX_SAFE_JS_STACK_SIZE_BYTES))
            .await;

        let interrupt_flag = Arc::new(AtomicBool::new(false));
        let shutting_down = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&interrupt_flag);
        rt.set_interrupt_handler(Some(Box::new(move || flag.load(Ordering::Relaxed))))
            .await;

        let ctx = AsyncContext::full(&rt).await.map_err(|e| e.to_string())?;
        let drive_task = tokio::spawn(rt.drive());
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<std::result::Result<String, String>>>>> =
            Arc::new(Mutex::new(HashMap::new()));

        let pending_res = Arc::clone(&pending);
        let pending_rej = Arc::clone(&pending);
        let init_res: Result<(), String> = ctx
            .with(|c| {
                let globals = c.globals();
                let p_res = Arc::clone(&pending_res);
                globals
                    .set(
                        "__twilight_rpc_resolve",
                        Function::new(c.clone(), move |id: u64, payload: String| {
                            let p = Arc::clone(&p_res);
                            tokio::spawn(async move {
                                if let Some(tx) = p.lock().await.remove(&id) {
                                    let _ = tx.send(Ok(payload));
                                }
                            });
                        })
                        .map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| e.to_string())?;
                let p_rej = Arc::clone(&pending_rej);
                globals
                    .set(
                        "__twilight_rpc_reject",
                        Function::new(c.clone(), move |id: u64, err: String| {
                            let p = Arc::clone(&p_rej);
                            tokio::spawn(async move {
                                if let Some(tx) = p.lock().await.remove(&id) {
                                    let _ = tx.send(Err(err));
                                }
                            });
                        })
                        .map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| e.to_string())?;
                Ok(())
            })
            .await;

        if let Err(err) = init_res {
            shutting_down.store(true, Ordering::SeqCst);
            interrupt_flag.store(true, Ordering::SeqCst);
            drop(ctx);
            rt.idle().await;
            drop(rt);
            drive_task.abort();
            return Err(err);
        }

        Ok(Arc::new(Self {
            ctx,
            rt,
            drive_task,
            interrupt_flag,
            shutting_down,
            pending,
            cancelled: std::sync::Mutex::new(EphemeralCancelState::default()),
        }))
    }

    fn mark_cancelled(&self, id: u64) {
        let mut st = self.cancelled.lock().unwrap();
        if let Some(flag) = st.in_flight.get(&id).cloned() {
            flag.store(true, Ordering::SeqCst);
            if st.current_ctx_rpc == Some(id) {
                self.interrupt_flag.store(true, Ordering::SeqCst);
            }
        } else {
            st.early.record(id);
        }
    }

    async fn eval_js(&self, id: u64, source: &str, timeout: Duration) -> Result<Value, PluginError> {
        let call_cancelled = Arc::new(AtomicBool::new(false));
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let early_cancelled = {
            let mut st = self.cancelled.lock().unwrap();
            if st.early.take(id) {
                true
            } else {
                st.in_flight.insert(id, Arc::clone(&call_cancelled));
                false
            }
        };
        if early_cancelled {
            self.pending.lock().await.remove(&id);
            return Err(PluginError::Aborted("RPC cancelled by host".into()));
        }
        let _in_flight_guard = EphemeralInFlightGuard {
            state: &self.cancelled,
            id,
        };

        let wd = LocalInterruptWatchdog::arm_deferred_clear(
            Arc::clone(&self.interrupt_flag),
            Arc::clone(&self.shutting_down),
            timeout,
        );

        let src_json = serde_json::to_string(source)?;
        let script = format!(
            "(function() {{\n\
                const __reject = (e) => {{\n\
                    try {{\n\
                        globalThis.__twilight_rpc_reject({id}, e && e.stack ? e.stack : String(e));\n\
                    }} catch (_) {{\n\
                        globalThis.__twilight_rpc_reject({id}, 'JS evaluation failed');\n\
                    }}\n\
                }};\n\
                try {{\n\
                    const __val = (0, eval)({src_json});\n\
                    Promise.resolve(__val).then((v) => {{\n\
                        const __json = JSON.stringify({{ value: v === undefined ? null : v }});\n\
                        globalThis.__twilight_rpc_resolve({id}, __json);\n\
                    }}).catch(__reject);\n\
                }} catch (e) {{\n\
                    __reject(e);\n\
                }}\n\
            }})();"
        );

        let sync_res: Result<(), PluginError> = self
            .ctx
            .with(|c| {
                {
                    let mut st = self.cancelled.lock().unwrap();
                    if call_cancelled.load(Ordering::SeqCst) {
                        return Err(PluginError::Aborted("RPC cancelled by host".into()));
                    }
                    st.current_ctx_rpc = Some(id);
                }
                let _ctx_guard = ActiveEphemeralCtxGuard {
                    state: &self.cancelled,
                    id,
                    interrupt_flag: &self.interrupt_flag,
                    shutting_down: &self.shutting_down,
                };
                if !self.shutting_down.load(Ordering::SeqCst) {
                    self.interrupt_flag.store(false, Ordering::SeqCst);
                }
                if call_cancelled.load(Ordering::SeqCst) {
                    return Err(PluginError::Aborted("RPC cancelled by host".into()));
                }
                if wd.is_timed_out() {
                    return Err(PluginError::Timeout(format!(
                        "ephemeral JS evaluation exceeded {}ms CPU timeout",
                        timeout.as_millis()
                    )));
                }
                let res: std::result::Result<(), rquickjs::Error> = c.eval(script);
                if let Err(e) = res {
                    return Err(PluginError::Runtime(e.to_string()));
                }
                while c.execute_pending_job() {}
                Ok(())
            })
            .await;

        if let Err(err) = sync_res {
            self.pending.lock().await.remove(&id);
            if call_cancelled.load(Ordering::SeqCst) {
                return Err(PluginError::Aborted("RPC cancelled by host".into()));
            }
            if wd.is_timed_out() || self.interrupt_flag.load(Ordering::SeqCst) {
                return Err(PluginError::Timeout(format!(
                    "ephemeral JS evaluation exceeded {}ms CPU timeout",
                    timeout.as_millis()
                )));
            }
            return Err(err);
        }

        let timed = tokio::time::timeout(timeout, rx).await;
        if call_cancelled.load(Ordering::SeqCst) {
            return Err(PluginError::Aborted("RPC cancelled by host".into()));
        }
        let raw_res = timed
            .map_err(|_| {
                self.interrupt_flag.store(true, Ordering::SeqCst);
                PluginError::Timeout(format!(
                    "ephemeral JS evaluation timed out after {}ms",
                    timeout.as_millis()
                ))
            })?
            .map_err(|_| PluginError::Runtime("ephemeral eval channel closed".into()))?;

        match raw_res {
            Ok(json_str) => {
                let wrapper: Value = serde_json::from_str(&json_str)?;
                Ok(wrapper.get("value").cloned().unwrap_or(Value::Null))
            }
            Err(err_msg) => {
                if call_cancelled.load(Ordering::SeqCst) {
                    Err(PluginError::Aborted("RPC cancelled by host".into()))
                } else if wd.is_timed_out() || self.interrupt_flag.load(Ordering::SeqCst) {
                    Err(PluginError::Timeout(format!(
                        "ephemeral JS evaluation interrupted after {}ms",
                        timeout.as_millis()
                    )))
                } else {
                    Err(PluginError::Runtime(err_msg))
                }
            }
        }
    }

    async fn cancel(&self, id: u64) {
        self.mark_cancelled(id);
        if let Some(tx) = self.pending.lock().await.remove(&id) {
            let _ = tx.send(Err("RPC cancelled by host".into()));
        }
    }

    async fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.interrupt_flag.store(true, Ordering::SeqCst);
        for (_, tx) in self.pending.lock().await.drain() {
            let _ = tx.send(Err("ephemeral worker stopped".into()));
        }
        self.rt.idle().await;
        self.drive_task.abort();
    }
}

fn parse_args() -> Result<(String, Option<u32>), String> {
    let mut pipe_name: Option<String> = None;
    let mut parent_pid: Option<u32> = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--pipe" => {
                pipe_name = args.next();
            }
            "--parent-pid" => {
                parent_pid = args.next().and_then(|s| s.parse::<u32>().ok());
            }
            _ => {}
        }
    }
    let pipe = pipe_name.ok_or_else(|| "missing --pipe argument".to_string())?;
    Ok((pipe, parent_pid))
}

#[cfg(windows)]
async fn connect_ipc(pipe_name: &str) -> Result<tokio::net::windows::named_pipe::NamedPipeClient, String> {
    use tokio::net::windows::named_pipe::ClientOptions;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        match ClientOptions::new().open(pipe_name) {
            Ok(client) => return Ok(client),
            Err(e) if e.raw_os_error() == Some(231) || e.raw_os_error() == Some(2) => {
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!("timed out connecting to pipe `{pipe_name}`: {e}"));
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Err(e) => return Err(format!("failed opening pipe `{pipe_name}`: {e}")),
        }
    }
}

#[cfg(not(windows))]
async fn connect_ipc(pipe_name: &str) -> Result<tokio::net::UnixStream, String> {
    tokio::net::UnixStream::connect(pipe_name)
        .await
        .map_err(|e| format!("failed connecting to unix socket `{pipe_name}`: {e}"))
}

fn main() {
    win32::disable_windows_error_dialogs();

    let (pipe_name, parent_pid) = match parse_args() {
        Ok(v) => v,
        Err(err) => {
            eprintln!("twilight-plugin-host argument error: {err}");
            std::process::exit(2);
        }
    };

    if let Some(ppid) = parent_pid {
        win32::spawn_parent_exit_watchdog(ppid, || {
            std::process::exit(0);
        });
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .thread_stack_size(4 * 1024 * 1024)
        .thread_name("twilight-plugin-worker")
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(err) => {
            eprintln!("failed building tokio runtime: {err}");
            std::process::exit(3);
        }
    };

    rt.block_on(async move {
        if let Err(err) = run_worker(pipe_name).await {
            eprintln!("twilight-plugin-host fatal error: {err}");
            std::process::exit(1);
        }
    });
}

async fn run_worker(pipe_name: String) -> Result<(), String> {
    let stream = connect_ipc(&pipe_name).await?;
    let (mut reader, mut writer) = tokio::io::split(stream);

    let init_cfg: WorkerInitConfig = match read_framed_json::<_, ParentToChild>(
        &mut reader,
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    {
        Ok(ParentToChild::Init(cfg)) => *cfg,
        Ok(other) => {
            return Err(format!("expected Init handshake frame, got {other:?}"));
        }
        Err(e) => return Err(format!("failed reading Init frame: {e}")),
    };

    let (tx, mut rx) = mpsc::unbounded_channel::<ChildToParent>();
    let writer_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if write_framed_json(&mut writer, &msg, MAX_LARGE_FRAME_BYTES)
                .await
                .is_err()
            {
                break;
            }
        }
    });

    let bridge = WorkerReverseBridge::new(tx.clone());
    let runner_slot: Arc<RwLock<Option<WorkerRunner>>> = Arc::new(RwLock::new(None));
    let runner_sync: Arc<std::sync::Mutex<Option<WorkerRunner>>> =
        Arc::new(std::sync::Mutex::new(None));
    let cancelled_rpcs: Arc<std::sync::Mutex<CancelledRpcSet>> =
        Arc::new(std::sync::Mutex::new(CancelledRpcSet::default()));

    // Spawn activation so the pipe reader loop stays active for reverse-RPCs during `activate()`.
    let init_runner_slot = Arc::clone(&runner_slot);
    let init_runner_sync = Arc::clone(&runner_sync);
    let init_tx = tx.clone();
    let init_bridge = Arc::clone(&bridge);
    tokio::spawn(async move {
        if init_cfg.ephemeral {
            match EphemeralJsRunner::start(
                init_cfg.memory_limit_bytes,
                init_cfg.max_stack_size_bytes,
            )
            .await
            {
                Ok(runner) => {
                    let wr = WorkerRunner::Ephemeral(runner);
                    *init_runner_sync.lock().unwrap() = Some(wr.clone());
                    *init_runner_slot.write().await = Some(wr);
                    let _ = init_tx.send(ChildToParent::Ready {
                        pid: std::process::id(),
                        registrations: PluginRuntimeRegistrationsSnapshot::default(),
                    });
                }
                Err(err) => {
                    let _ = init_tx.send(ChildToParent::FatalStartup { error: err });
                }
            }
            return;
        }

        let http = match ProxyAwareHttpClient::new(Default::default()) {
            Ok(h) => h,
            Err(e) => {
                let _ = init_tx.send(ChildToParent::FatalStartup {
                    error: e.to_string(),
                });
                return;
            }
        };
        let ipc_host_services = Arc::new(IpcHostServices::new(
            Arc::clone(&init_bridge),
            init_cfg.enable_qqmusic_official_login,
        ));
        let launch_cfg = SandboxLaunchConfig {
            manifest: init_cfg.manifest,
            plugin_root: init_cfg.plugin_root,
            data_dir: init_cfg.data_dir.clone(),
            settings_repo: PluginSettingsRepository::new(
                init_cfg
                    .data_dir
                    .parent()
                    .and_then(|p| p.parent())
                    .map(|root| root.join("settings"))
                    .unwrap_or_else(|| PathBuf::from(&init_cfg.data_dir).join("settings")),
            ),
            http,
            ncm_gateway: None,
            official_ncm_login_available: init_cfg.official_ncm_login_available,
            qishui_auth: QishuiAuthBridge::for_worker(init_cfg.external_qishui_qr_backend),
            host_services: ipc_host_services,
            allow_loopback_http: init_cfg.allow_loopback_http,
            memory_limit_bytes: init_cfg.memory_limit_bytes,
            max_stack_size_bytes: init_cfg.max_stack_size_bytes,
            activation_timeout: Duration::from_millis(init_cfg.activation_timeout_ms),
            rpc_timeout: Duration::from_millis(init_cfg.rpc_timeout_ms),
        };

        match SandboxedPluginInstance::start_and_activate_for_worker(
            launch_cfg,
            init_cfg.log_path,
            init_bridge,
        )
        .await
        {
            Ok(instance) => {
                let instance = Arc::new(instance);
                let regs = instance.registrations().await;
                let snap = PluginRuntimeRegistrationsSnapshot::from(&regs);
                let wr = WorkerRunner::Plugin(instance);
                *init_runner_sync.lock().unwrap() = Some(wr.clone());
                *init_runner_slot.write().await = Some(wr);
                let _ = init_tx.send(ChildToParent::Ready {
                    pid: std::process::id(),
                    registrations: snap,
                });
            }
            Err(err) => {
                let wire_msg = match err {
                    PluginError::Timeout(msg) => format!("TIMEOUT: {msg}"),
                    other => other.to_string(),
                };
                let _ = init_tx.send(ChildToParent::FatalStartup { error: wire_msg });
            }
        }
    });

    while let Ok(msg) = read_framed_json::<_, ParentToChild>(&mut reader, MAX_LARGE_FRAME_BYTES).await
    {
        match msg {
            ParentToChild::Init(_) => {}
            ParentToChild::HostResponse { id, result } => {
                bridge.complete_host_response(id, result);
            }
            ParentToChild::Ping { id } => {
                let _ = tx.send(ChildToParent::Pong { id });
            }
            ParentToChild::CallBridge {
                id,
                bridge_fn,
                params,
                timeout_ms,
            } => {
                if cancelled_rpcs.lock().unwrap().take(id) {
                    let _ = tx.send(ChildToParent::RpcResponse {
                        id,
                        result: Err(WireError::from_plugin_error(&PluginError::Aborted(
                            "RPC cancelled by host".into(),
                        ))),
                        registrations: None,
                    });
                    continue;
                }
                let slot = Arc::clone(&runner_slot);
                let tx_out = tx.clone();
                let cancelled = Arc::clone(&cancelled_rpcs);
                tokio::spawn(async move {
                    if cancelled.lock().unwrap().take(id) {
                        let _ = tx_out.send(ChildToParent::RpcResponse {
                            id,
                            result: Err(WireError::from_plugin_error(&PluginError::Aborted(
                                "RPC cancelled by host".into(),
                            ))),
                            registrations: None,
                        });
                        return;
                    }
                    let inst = match slot.read().await.as_ref() {
                        Some(WorkerRunner::Plugin(p)) => Arc::clone(p),
                        Some(WorkerRunner::Ephemeral(_)) => {
                            let _ = tx_out.send(ChildToParent::RpcResponse {
                                id,
                                result: Err(WireError::from_plugin_error(&PluginError::InvalidInput(
                                    "CallBridge is not supported on ephemeral runner".into(),
                                ))),
                                registrations: None,
                            });
                            return;
                        }
                        None => {
                            let _ = tx_out.send(ChildToParent::RpcResponse {
                                id,
                                result: Err(WireError::from_plugin_error(&PluginError::Runtime(
                                    "plugin instance not initialized".into(),
                                ))),
                                registrations: None,
                            });
                            return;
                        }
                    };
                    let res = inst
                        .call_js_bridge_for_worker(
                            id,
                            &bridge_fn,
                            params,
                            Some(Duration::from_millis(timeout_ms)),
                        )
                        .await;
                    let regs_snap = PluginRuntimeRegistrationsSnapshot::from(&inst.registrations().await);
                    let wire_res = res.map_err(|e| WireError::from_plugin_error(&e));
                    let _ = tx_out.send(ChildToParent::RpcResponse {
                        id,
                        result: wire_res,
                        registrations: Some(regs_snap),
                    });
                });
            }
            ParentToChild::EvalJs {
                id,
                source,
                timeout_ms,
            } => {
                if cancelled_rpcs.lock().unwrap().take(id) {
                    let _ = tx.send(ChildToParent::RpcResponse {
                        id,
                        result: Err(WireError::from_plugin_error(&PluginError::Aborted(
                            "RPC cancelled by host".into(),
                        ))),
                        registrations: None,
                    });
                    continue;
                }
                let slot = Arc::clone(&runner_slot);
                let tx_out = tx.clone();
                let cancelled = Arc::clone(&cancelled_rpcs);
                tokio::spawn(async move {
                    if cancelled.lock().unwrap().take(id) {
                        let _ = tx_out.send(ChildToParent::RpcResponse {
                            id,
                            result: Err(WireError::from_plugin_error(&PluginError::Aborted(
                                "RPC cancelled by host".into(),
                            ))),
                            registrations: None,
                        });
                        return;
                    }
                    let timeout = Duration::from_millis(timeout_ms.max(50));
                    let res = match slot.read().await.as_ref() {
                        Some(WorkerRunner::Plugin(inst)) => {
                            inst.eval_js_for_worker(id, &source, timeout).await
                        }
                        Some(WorkerRunner::Ephemeral(eph)) => {
                            eph.eval_js(id, &source, timeout).await
                        }
                        None => Err(PluginError::Runtime("worker runner not initialized".into())),
                    };
                    let wire_res = res.map_err(|e| WireError::from_plugin_error(&e));
                    let _ = tx_out.send(ChildToParent::RpcResponse {
                        id,
                        result: wire_res,
                        registrations: None,
                    });
                });
            }
            ParentToChild::CancelRpc { id } => {
                cancelled_rpcs.lock().unwrap().record(id);
                if let Some(runner) = runner_sync.lock().unwrap().as_ref().cloned() {
                    match &runner {
                        WorkerRunner::Plugin(inst) => inst.mark_worker_rpc_cancelled(id),
                        WorkerRunner::Ephemeral(eph) => eph.mark_cancelled(id),
                    }
                    tokio::spawn(async move {
                        match runner {
                            WorkerRunner::Plugin(inst) => inst.cancel_rpc(id).await,
                            WorkerRunner::Ephemeral(eph) => eph.cancel(id).await,
                        }
                    });
                } else {
                    let slot = Arc::clone(&runner_slot);
                    tokio::spawn(async move {
                        match slot.read().await.as_ref() {
                            Some(WorkerRunner::Plugin(inst)) => inst.cancel_rpc(id).await,
                            Some(WorkerRunner::Ephemeral(eph)) => eph.cancel(id).await,
                            None => {}
                        }
                    });
                }
            }
            ParentToChild::EmitHostEvent { event, payload } => {
                let slot = Arc::clone(&runner_slot);
                tokio::spawn(async move {
                    if let Some(WorkerRunner::Plugin(inst)) = slot.read().await.as_ref() {
                        let _ = inst.emit_host_event(&event, &payload).await;
                    }
                });
            }
            ParentToChild::WsEvent {
                ws_id,
                kind,
                payload_json,
            } => {
                let slot = Arc::clone(&runner_slot);
                tokio::spawn(async move {
                    if let Some(WorkerRunner::Plugin(inst)) = slot.read().await.as_ref() {
                        inst.dispatch_ws_event(ws_id, &kind, &payload_json).await;
                    }
                });
            }
            ParentToChild::Shutdown => {
                bridge.fail_all("worker shutting down");
                let guard = runner_slot.write().await.take();
                match guard {
                    Some(WorkerRunner::Plugin(inst)) => {
                        let _ = tokio::time::timeout(Duration::from_secs(2), inst.shutdown()).await;
                    }
                    Some(WorkerRunner::Ephemeral(eph)) => {
                        eph.shutdown().await;
                    }
                    None => {}
                }
                break;
            }
        }
    }

    bridge.fail_all("worker IPC disconnected");
    writer_task.abort();
    Ok(())
}
