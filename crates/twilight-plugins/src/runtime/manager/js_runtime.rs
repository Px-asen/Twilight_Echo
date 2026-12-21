use super::*;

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

impl PluginManager {
    /// Evaluates a standalone JS snippet (e.g. YTM/KuGou helper) inside an ephemeral isolated worker
    /// with zero filesystem/HostServices privileges, enforced timeout, and memory cap.
    pub async fn eval_ephemeral_js(
        &self,
        scope_id: &str,
        source: &str,
        timeout: Duration,
    ) -> Result<Value> {
        let mode = self.inner.effective_isolation_mode();
        let host_exe = self.inner.worker_for(mode)?;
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
}
