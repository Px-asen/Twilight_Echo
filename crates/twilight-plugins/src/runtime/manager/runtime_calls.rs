use super::*;

impl ActivePluginRuntime {
    pub(super) async fn decoder_call(
        &self,
        decoder_id: &str,
        method: &str,
        args: &[Value],
        timeout: Duration,
    ) -> Result<Value> {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => {
                let args_json = serde_json::to_string(args)?;
                w.coordinator()
                    .execute_scoped(RpcCircuit::Plugin, None, || {
                        w.call_js_bridge(
                            "__invokeDecoder",
                            json!([decoder_id, method, args_json]),
                            Some(timeout),
                        )
                    })
                    .await
            }
            ActiveRuntimeKind::InProcess(i) => i.invoke_decoder_method(decoder_id, method, args).await,
        }
    }

    pub(super) fn is_alive(&self) -> bool {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => w.is_alive(),
            ActiveRuntimeKind::InProcess(_) => true,
        }
    }

    pub(super) fn pid(&self) -> Option<u32> {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => Some(w.pid()),
            ActiveRuntimeKind::InProcess(_) => None,
        }
    }

    pub(super) fn peak_memory_bytes(&self) -> Option<u64> {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => w.peak_memory_bytes(),
            ActiveRuntimeKind::InProcess(_) => None,
        }
    }

    async fn invoke_command(&self, command_id: &str, args: &[Value]) -> Result<Value> {
        if command_id == "plfile.settings"
            && let Some(filesystem) = &self.playlist_bridge
        {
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
                        w.call_js_bridge("__invokeExperienceAction", json!([exp_id, ev_json]), None)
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
                        w.call_js_bridge("__invokeExperienceRequest", json!(["", req_json]), None)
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

    pub(super) fn rpc_coordinator(&self) -> &PluginRpcCoordinator {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => w.coordinator(),
            ActiveRuntimeKind::InProcess(i) => &i.coordinator,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn provider_call(
        &self,
        provider_id: &str,
        method: &str,
        args: &[Value],
        idempotency_key: Option<&str>,
        call: ProviderCall,
        priority: RpcPriority,
        timeout: Duration,
    ) -> Result<Value> {
        let args_json = serde_json::to_string(args)?;
        let circuit = call.circuit(method);
        let (bridge, input) = if matches!(call, ProviderCall::Cancellable | ProviderCall::Metadata)
        {
            (
                "__invokeMetadataProvider",
                json!([provider_id, method, args_json, idempotency_key]),
            )
        } else {
            ("__invokeProvider", json!([provider_id, method, args_json]))
        };
        self.rpc_coordinator()
            .schedule(circuit, idempotency_key, priority, || async {
                match &self.kind {
                    ActiveRuntimeKind::Worker(w) => w.call_js_bridge(bridge, input, Some(timeout)).await,
                    ActiveRuntimeKind::InProcess(i) => i.call_js_bridge_inner(None, bridge, input, Some(timeout)).await,
                }
            })
            .await
    }

    pub(super) async fn shutdown(&self) {
        match &self.kind {
            ActiveRuntimeKind::Worker(w) => w.shutdown().await,
            ActiveRuntimeKind::InProcess(i) => i.shutdown().await,
        }
    }
}

impl PluginManager {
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
}
