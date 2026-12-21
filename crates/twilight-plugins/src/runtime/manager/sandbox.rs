use super::*;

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
            "com.twilightecho.provider.bilibili" => {
                crate::runtime::official_bili::entry(&cfg.manifest, &cfg.plugin_root)?
            }
            "com.twilightecho.provider.qqmusic" => {
                crate::runtime::official_qq::entry(&cfg.manifest, &cfg.plugin_root)?
            }
            "com.twilightecho.provider.ytmusic" => {
                crate::runtime::official_youtube::entry(&cfg.manifest, &cfg.plugin_root)?
            }
            "com.twilightecho.provider.kugou" => {
                crate::runtime::official_kugou::entry(&cfg.manifest, &cfg.plugin_root)?
            }
            _ => None,
        };
        loader.wallpaper_entry = crate::runtime::wallpaper::entry(&cfg.manifest, &cfg.plugin_root)?;
        loader.playlist_bridge_entry =
            crate::runtime::playlist_bridge::entry(&cfg.manifest, &cfg.plugin_root)?;
        let has_playlist_bridge = loader.playlist_bridge_entry.is_some();
        let playlist_bridge = if has_playlist_bridge && worker_bridge.is_none() {
            Some(crate::runtime::playlist_bridge::Filesystem::from_settings(
                &cfg.settings_repo,
            )?)
        } else {
            None
        };
        let wallpaper = if worker_bridge.is_some() {
            None
        } else {
            loader.wallpaper_entry.as_ref().map(|_| {
                crate::runtime::wallpaper::Catalog::with_runtime(
                    cfg.http.uses_offline_fixtures(),
                    &cfg.data_dir,
                    &cfg.plugin_root,
                )
            })
        };
        let has_wallpaper = loader.wallpaper_entry.is_some();
        let provider_scope = loader.adapted_entry.as_ref().map(|e| e.provider);
        let official_tickets = if worker_bridge.is_some() {
            None
        } else {
            loader
                .adapted_entry
                .as_ref()
                .map(|_| crate::runtime::official_bili::Tickets::default())
        };
        let has_tickets = loader.adapted_entry.is_some();
        rt.set_loader(resolver, loader).await;

        let ctx = AsyncContext::full(&rt)
            .await
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let drive_task = tokio::spawn(rt.drive());

        let registrations = Arc::new(Mutex::new(PluginRuntimeRegistrations::default()));
        #[cfg(any(test, feature = "provider-fixtures"))]
        let offline_qishui =
            cfg.manifest.id == crate::types::QISHUI_PLUGIN_ID && cfg.http.uses_offline_fixtures();
        let shared = SandboxHostShared {
            plugin_id: cfg.manifest.id.clone(),
            plugin_root: cfg.plugin_root.clone(),
            log_path,
            log_write_lock: Arc::new(std::sync::Mutex::new(())),
            permissions: Arc::new(cfg.manifest.permissions.iter().copied().collect()),
            http: {
                let http = cfg.http;
                #[cfg(any(test, feature = "provider-fixtures"))]
                let http = if offline_qishui {
                    http.for_offline_qishui()
                } else {
                    http
                };
                if let Some(p) = provider_scope {
                    http.with_provider_scope(p)
                } else {
                    http
                }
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
                    && p == crate::runtime::official_transport::Provider::QqMusic
                {
                    crate::runtime::official_qq::install(&c)?;
                } else if worker_bridge.is_some()
                    && provider_scope == Some(crate::runtime::official_transport::Provider::Kugou)
                {
                    crate::runtime::official_kugou::install(&c)?;
                } else if worker_bridge.is_some()
                    && provider_scope
                        == Some(crate::runtime::official_transport::Provider::YoutubeMusic)
                {
                    crate::runtime::official_youtube::install(&c)?;
                } else if worker_bridge.is_some()
                    && let Some(p) = provider_scope
                    && p == crate::runtime::official_transport::Provider::Bilibili
                {
                    // Re-use Tickets::install on a dummy local Tickets just to install `__twilight_bili_image`,
                    // then override `__twilight_issue_provider_audio` right below.
                    crate::runtime::official_bili::Tickets::default().install(
                        &c,
                        shared.http.clone(),
                        p,
                    )?;
                }
                if let Some(w) = &wallpaper {
                    w.install(&c)?;
                }
                if let Some(filesystem) = &playlist_bridge {
                    filesystem.install(&c)?;
                } else if has_playlist_bridge {
                    crate::runtime::playlist_bridge::install_codecs(&c)?;
                }
                if worker_bridge.is_none()
                    && provider_scope == Some(crate::runtime::official_transport::Provider::Kugou)
                {
                    crate::runtime::official_kugou::external::install(
                        &c,
                        shared.clone(),
                        host_deps.settings_repo.clone(),
                    )?;
                }
                install_twilight_host_api(&c, shared.clone(), host_deps)?;
                if let Some(ref bridge) = worker_bridge {
                    install_worker_ipc_overrides(
                        &c,
                        bridge,
                        has_tickets,
                        has_wallpaper,
                        has_playlist_bridge,
                        provider_scope == Some(crate::runtime::official_transport::Provider::Kugou),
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

    pub(super) async fn clone_async_ctx(&self) -> Result<AsyncContext> {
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
