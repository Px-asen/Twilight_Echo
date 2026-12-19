use super::*;

const CRASH_LOOP_WINDOW: Duration = Duration::from_secs(60);
const CRASH_LOOP_THRESHOLD: usize = 3;

impl PluginManagerInner {
    pub(super) fn record_crash_sync(&self, info: &WorkerCrashInfo) -> (bool, String) {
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
        rec.recent_crash_instants.push_back(now_inst);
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

    pub(super) async fn finalize_crash_cleanup(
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
        if info.plugin_id == crate::runtime::wallpaper::ID {
            *self.wallpaper_catalog.lock().unwrap() = None;
        }
        self.official_tickets
            .lock()
            .unwrap()
            .remove(&info.plugin_id);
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
}

impl PluginManager {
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
                    (
                        k.clone(),
                        (r.pid(), r.is_alive(), r.peak_memory_bytes(), mode),
                    )
                })
                .collect()
        };

        let coords: HashMap<String, PluginRpcCoordinator> = self
            .inner
            .coordinators
            .read()
            .await
            .clone()
            .into_iter()
            .collect();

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
            .ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;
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
}
