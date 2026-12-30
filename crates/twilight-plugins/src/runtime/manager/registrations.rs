use super::*;

impl PluginManagerInner {
    pub(super) async fn apply_registrations(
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
            .ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;
        let (regs, _) = sanitize_registrations_for_manifest(&manifest, regs);
        {
            // Checked under the write lock: another plugin may be registering at the same time.
            let mut idx = self.provider_index.write().await;
            if let Some(id) = regs
                .providers
                .keys()
                .find(|p| idx.get(*p).is_some_and(|r| r.plugin_id != plugin_id))
            {
                return Err(PluginError::InvalidInput(format!(
                    "provider id {id} is already registered"
                )));
            }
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
                    let changed = *revision.get_or_insert_with(|| {
                        self.provider_epoch.fetch_add(1, Ordering::AcqRel) + 1
                    });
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

    pub(super) async fn clear_plugin_registrations(&self, id: &str) {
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
            // Started again later, it is listed last like any newly added provider.
            self.startup_order.write().await.retain(|v| v != id);
        }
        self.ui_contributions.write().await.remove(id);
        self.decoder_index.write().unwrap().retain(|d| d.plugin_id != id);
    }
}

impl PluginManager {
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
            self.inner
                .settings_repo
                .metadata_storage_epoch(&p.plugin_id)?
        ])
        .to_string();
        Ok(Some((p, stamp)))
    }

    /// Account-bound jobs must survive unrelated settings writes (e.g. the provider's
    /// persisted idempotency receipt after publishing a cloud song).
    pub async fn account_generation(&self, plugin: &str, provider: &str) -> Option<u64> {
        let regs = self.inner.provider_index.read().await;
        let p = regs.get(provider)?;
        if p.plugin_id != plugin || p.health.as_ref().is_some_and(|h| h["available"] == false) {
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
        let startup = self.inner.startup_order.read().await;
        let mut providers: Vec<TwilightMediaProviderRegistration> = order
            .iter()
            .filter_map(|id| index.get(id))
            .filter(|p| {
                installed
                    .get(&p.plugin_id)
                    .is_some_and(|entry| entry.state.enabled)
            })
            .cloned()
            .collect();
        providers.sort_by_key(|p| {
            startup.iter().position(|id| *id == p.plugin_id).unwrap_or(usize::MAX)
        });
        providers
    }
}
