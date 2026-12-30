use super::*;

impl PluginManagerInner {
    pub(super) async fn hibernate_idle_plugins_internal(&self, now_ms: u64) -> Vec<String> {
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
                        && !(*id == crate::runtime::wallpaper::ID && wp_clip_active)
                })
                .cloned()
                .collect()
        };

        let mut hibernated = Vec::new();
        for id in candidate_ids {
            // A plugin that is being started or used right now is not idle; try again next round.
            let lock = self.lifecycle_lock(&id);
            let Ok(_guard) = lock.try_lock() else {
                continue;
            };
            if !self.idle_tracker.lock().unwrap().should_hibernate(&id, now_ms) {
                continue;
            }
            let Some(inst) = self.active_runtimes.lock().await.remove(&id) else {
                continue;
            };
            if id == crate::runtime::wallpaper::ID {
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

impl PluginManager {
    /// Deactivates ANY plugin type (`Provider`, `Ui`, `Tool`, `Theme`, `Dsp`), calling JS `deactivate()`
    /// with bounded timeout and removing its runtime, provider registrations, and UI contributions.
    pub async fn deactivate_plugin(&self, id: &str) {
        let lock = self.inner.lifecycle_lock(id);
        let _guard = lock.lock().await;
        let instance = self.inner.active_runtimes.lock().await.remove(id);
        if id == crate::runtime::wallpaper::ID {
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

    pub(super) async fn set_plugin_enabled_unlocked(
        &self,
        plugin_id: &str,
        enabled: bool,
    ) -> Result<TwilightPluginDescriptor> {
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
            if let Some(rec) = self.inner.health_records.lock().unwrap().get_mut(plugin_id) {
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
        self.inner.decoder_index.write().unwrap().clear();
        for inst in instances {
            inst.shutdown().await;
        }
        let _ = self.inner.qishui_auth.clear(None).await;
    }
}
