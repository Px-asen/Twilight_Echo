use super::*;

struct StartedPlugin {
    runtime: ActivePluginRuntime,
    regs: PluginRuntimeRegistrations,
    health_state: PluginWorkerHealthState,
    mode_label: &'static str,
}

impl PluginManagerInner {
    async fn get_or_create_coordinator(&self, plugin_id: &str) -> PluginRpcCoordinator {
        if let Some(existing) = self.coordinators.read().await.get(plugin_id).cloned() {
            return existing;
        }
        let mut map = self.coordinators.write().await;
        map.entry(plugin_id.to_string())
            .or_insert_with(|| PluginRpcCoordinator::new(plugin_id))
            .clone()
    }
}

impl PluginManager {
    /// Ensures all dependency plugins and `plugin_id` itself are active (lazy / on-demand wake from hibernation).
    pub async fn ensure_plugin_active(&self, plugin_id: &str) -> Result<()> {
        let lock = self.inner.lifecycle_lock(plugin_id);
        let _guard = lock.lock().await;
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

    /// The caller holds the lifecycle lock of `plugin_id`. Dependencies are locked on the way down;
    /// the validated startup plan has no cycles, so two starts cannot wait for each other.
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
            let lock = self.inner.lifecycle_lock(&dep_id);
            let _guard = lock.lock().await;
            Box::pin(self.activate_dependencies(&dep_id)).await?;
        }

        let mode = self.inner.effective_isolation_mode();
        let host_exe = self.inner.worker_for(mode).inspect_err(|err| {
            let mut health = self.inner.health_records.lock().unwrap();
            let record = health.entry(plugin_id.to_string()).or_default();
            record.last_error = Some(err.to_string());
            record.health_state = PluginWorkerHealthState::Stopped;
        })?;
        if mode == PluginIsolationMode::Auto && host_exe.is_none() {
            tracing::warn!(
                plugin_id,
                "twilight-plugin-host executable not found; falling back to in-process QuickJS runtime"
            );
        }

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

        let StartedPlugin {
            runtime,
            mut regs,
            health_state,
            mode_label,
        } = match host_exe {
            Some(exe) => {
                self.start_worker(plugin_id, &entry, &coordinator, generation, &exe)
                    .await?
            }
            None => {
                self.start_in_process(plugin_id, &entry, &coordinator, generation, mode)
                    .await?
            }
        };

        let decoders = sanitize_registrations_for_manifest(&entry.manifest, PluginRuntimeRegistrations {
            decoders: std::mem::take(&mut regs.decoders),
            ..Default::default()
        }).0.decoders;
        if let Err(err) = self.inner.apply_registrations(plugin_id, regs).await {
            runtime.shutdown().await;
            if plugin_id == crate::runtime::wallpaper::ID {
                *self.inner.wallpaper_catalog.lock().unwrap() = None;
            }
            self.inner
                .official_tickets
                .lock()
                .unwrap()
                .remove(plugin_id);
            return Err(err);
        }

        // Only publish activation-time routes. Late worker snapshots must not
        // bring back a disabled decoder or invalidate an open stream.
        {
            let mut routes = self.inner.decoder_index.write().unwrap();
            routes.retain(|d| d.plugin_id != plugin_id);
            routes.extend(decoders.into_values());
            routes.sort_by(|a, b| b.priority.cmp(&a.priority)
                .then(a.plugin_id.cmp(&b.plugin_id)).then(a.id.cmp(&b.id)));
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
            rec.memory_limit_bytes = memory_limit_for_manifest(&entry.manifest);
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

    async fn start_worker(
        &self,
        plugin_id: &str,
        entry: &InstalledPluginEntry,
        coordinator: &PluginRpcCoordinator,
        generation: u64,
        exe_path: &Path,
    ) -> Result<StartedPlugin> {
        let adapted_provider = match entry.manifest.id.as_str() {
            "com.twilightecho.provider.bilibili" => {
                crate::runtime::official_bili::entry(&entry.manifest, &entry.root_dir)?
                    .map(|e| e.provider)
            }
            "com.twilightecho.provider.qqmusic" => {
                crate::runtime::official_qq::entry(&entry.manifest, &entry.root_dir)?
                    .map(|e| e.provider)
            }
            "com.twilightecho.provider.ytmusic" => {
                crate::runtime::official_youtube::entry(&entry.manifest, &entry.root_dir)?
                    .map(|e| e.provider)
            }
            "com.twilightecho.provider.kugou" => {
                crate::runtime::official_kugou::entry(&entry.manifest, &entry.root_dir)?
                    .map(|e| e.provider)
            }
            _ => None,
        };
        let wallpaper_active =
            crate::runtime::wallpaper::entry(&entry.manifest, &entry.root_dir)?.is_some();
        let playlist_bridge = if crate::runtime::playlist_bridge::entry(
            &entry.manifest,
            &entry.root_dir,
        )?
        .is_some()
        {
            Some(crate::runtime::playlist_bridge::Filesystem::from_settings(
                &self.inner.settings_repo,
            )?)
        } else {
            None
        };
        let wp_catalog = wallpaper_active.then(|| {
            crate::runtime::wallpaper::Catalog::with_runtime(
                self.inner.http.uses_offline_fixtures(),
                &entry.data_dir,
                &entry.root_dir,
            )
        });
        let tickets = adapted_provider.map(|_| crate::runtime::official_bili::Tickets::default());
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

        #[cfg(any(test, feature = "provider-fixtures"))]
        let scoped_http =
            if plugin_id == crate::types::QISHUI_PLUGIN_ID && scoped_http.uses_offline_fixtures() {
                scoped_http.for_offline_qishui()
            } else {
                scoped_http
            };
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
            enable_qqmusic_official_login: self.inner.qishui_auth.has_qqmusic_official_sign_in()
                || self.inner.host_services.official_qqmusic_login_available(),
            memory_limit_bytes: memory_limit_for_manifest(&entry.manifest),
            max_stack_size_bytes: DEFAULT_JS_STACK_SIZE_BYTES,
            activation_timeout_ms: DEFAULT_ACTIVATION_TIMEOUT_MS,
            rpc_timeout_ms: DEFAULT_RPC_TIMEOUT_MS,
        };
        let selfhost =
            crate::runtime::selfhost::Server::verified(&entry.manifest, &entry.root_dir)?
                .map(|k| self.inner.selfhost.bind(k));
        let ctx = WorkerReverseHostContext {
            selfhost: selfhost.clone(),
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

        let worker =
            match IsolatedPluginWorker::spawn(exe_path, init, ctx, coordinator.clone(), generation)
                .await
            {
                Ok(w) => w,
                Err(err) => {
                    if wallpaper_active {
                        *self.inner.wallpaper_catalog.lock().unwrap() = None;
                    }
                    self.inner
                        .official_tickets
                        .lock()
                        .unwrap()
                        .remove(plugin_id);
                    return Err(err);
                }
            };
        let regs = worker.registrations().await;
        Ok(StartedPlugin {
            runtime: ActivePluginRuntime {
                selfhost,
                playlist_bridge,
                generation,
                kind: ActiveRuntimeKind::Worker(worker),
            },
            regs,
            health_state: PluginWorkerHealthState::Running,
            mode_label: "subprocess",
        })
    }

    async fn start_in_process(
        &self,
        plugin_id: &str,
        entry: &InstalledPluginEntry,
        coordinator: &PluginRpcCoordinator,
        generation: u64,
        mode: PluginIsolationMode,
    ) -> Result<StartedPlugin> {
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
            memory_limit_bytes: memory_limit_for_manifest(&entry.manifest),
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
        let (health_state, mode_label) = if mode == PluginIsolationMode::Auto {
            (
                PluginWorkerHealthState::InProcessFallback,
                "in-process-fallback",
            )
        } else {
            (PluginWorkerHealthState::InProcess, "in-process")
        };
        Ok(StartedPlugin {
            runtime: ActivePluginRuntime {
                selfhost: None,
                playlist_bridge: None,
                generation,
                kind: ActiveRuntimeKind::InProcess(Arc::new(instance)),
            },
            regs,
            health_state,
            mode_label,
        })
    }

    /// Returns the active in-process sandboxed runtime instance for `plugin_id` (if running in-process).
    pub async fn get_active_instance(
        &self,
        plugin_id: &str,
    ) -> Result<Arc<SandboxedPluginInstance>> {
        let rt = self.get_active_runtime(plugin_id).await?;
        match rt.kind {
            ActiveRuntimeKind::InProcess(i) => Ok(i),
            ActiveRuntimeKind::Worker(_) => Err(PluginError::Runtime(format!(
                "plugin `{plugin_id}` is running in out-of-process worker isolation"
            ))),
        }
    }
}
