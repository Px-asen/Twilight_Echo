use super::*;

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

#[derive(Default)]
pub(super) struct WorkerRpcState {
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

impl SandboxedPluginInstance {
    pub async fn invoke_decoder_method(
        &self,
        decoder_id: &str,
        method: &str,
        args: &[Value],
    ) -> Result<Value> {
        let decoder_owned = decoder_id.to_string();
        let method_owned = method.to_string();
        let args_json = serde_json::to_string(args)?;
        self.coordinator
            .execute_scoped(
                RpcCircuit::Plugin,
                None,
                || async {
                    self.call_js_bridge(
                        "__invokeDecoder",
                        json!([decoder_owned, method_owned, args_json]),
                    )
                    .await
                },
            )
            .await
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
            .execute_scoped(
                ProviderCall::Regular.circuit(method),
                idempotency_key,
                || async {
                    self.call_js_bridge(
                        "__invokeProvider",
                        json!([provider_owned, method_owned, args_json]),
                    )
                    .await
                },
            )
            .await
    }

    /// Invokes a plugin-registered command (`context.twilight.commands.register`).
    pub async fn invoke_command(&self, command_id: &str, args: &[Value]) -> Result<Value> {
        if command_id == "we.settings.save"
            && let Some(w) = &self.wallpaper
            && let Some(dir) = args.first().and_then(|v| v["extraDir"].as_str())
        {
            w.authorize(dir)?;
        }
        if command_id == "plfile.settings"
            && let Some(filesystem) = &self.playlist_bridge
        {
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

    pub(super) async fn call_js_bridge_inner(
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
            if bridge_fn_name == "__invokeMetadataProvider" && params_arr[1] == "openOfficialLogin"
            {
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
}
