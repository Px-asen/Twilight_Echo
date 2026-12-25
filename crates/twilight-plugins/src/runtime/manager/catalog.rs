use super::*;

impl PluginManager {
    /// Scans user & bundled plugin directories, validates manifests, and plans startup order.
    pub async fn discover_plugins(&self) -> Result<PluginStartupPlan> {
        let persisted = self.inner.state_store.load()?;
        let mut found = BTreeMap::new();

        if let Some(bundled) = &self.inner.config.bundled_plugins_dir
            && bundled.is_dir()
        {
            scan_plugins_dir(
                bundled,
                &self.inner.config.data_root,
                &persisted,
                true,
                TwilightPluginSource::Bundled,
                &mut found,
            )?;
        }

        if self.inner.config.plugins_dir.is_dir() {
            scan_plugins_dir(
                &self.inner.config.plugins_dir,
                &self.inner.config.data_root,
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
        let mut exp_map = BTreeMap::new();
        for (id, entry) in &found {
            if let Ok(exps) = normalize_experiences(
                entry.manifest.api_version,
                &entry.manifest.plugin_type,
                &entry.manifest.permissions,
                entry.manifest.contributes.as_ref(),
            ) && !exps.is_empty()
            {
                exp_map.insert(id.clone(), exps);
            }
        }
        *self.inner.experiences_index.write().await = exp_map;
        *self.inner.installed.write().await = found;
        *self.inner.startup_order.write().await = plan.ordered_ids.clone();
        self.inner.provider_epoch.fetch_add(1, Ordering::Release);
        Ok(plan)
    }

    /// Reads the tail (default 20 KiB) of `plugin_id`'s persistent rotating log file.
    pub async fn read_plugin_logs(
        &self,
        plugin_id: &str,
        max_bytes: Option<usize>,
    ) -> Result<(PathBuf, String)> {
        let log_path = self
            .inner
            .installed
            .read()
            .await
            .get(plugin_id)
            .map(|e| e.log_path.clone())
            .ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;
        let text = read_plugin_log_tail(
            &log_path,
            max_bytes.unwrap_or(PLUGIN_LOG_DEFAULT_TAIL_BYTES),
        )?;
        Ok((log_path, text))
    }

    /// Clears `plugin_id`'s rotating log file and `.log.1` archive.
    pub async fn clear_plugin_logs(&self, plugin_id: &str) -> Result<()> {
        let log_path = self
            .inner
            .installed
            .read()
            .await
            .get(plugin_id)
            .map(|e| e.log_path.clone())
            .ok_or_else(|| {
                PluginError::NotFound(format!("plugin `{plugin_id}` is not installed"))
            })?;
        clear_plugin_log(&log_path)
    }

    pub async fn list_descriptors(&self) -> Vec<TwilightPluginDescriptor> {
        let installed = self.inner.installed.read().await;
        let active = self.inner.active_runtimes.lock().await;
        let mut out = Vec::with_capacity(installed.len());
        for (id, entry) in installed.iter() {
            let is_running = active.get(id).is_some_and(ActivePluginRuntime::is_alive);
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
                    root: entry.container_dir.clone(),
                    version_root: entry.root_dir.clone(),
                    manifest_path: entry.root_dir.join("plugin.json"),
                    data_dir: entry.data_dir.clone(),
                    log_path: entry.log_path.clone(),
                },
            });
        }
        out
    }
}

pub(super) fn resolve_plugin_log_path(data_root: &Path, plugin_id: &str) -> PathBuf {
    let base = if data_root
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "plugin-data")
    {
        data_root.parent().unwrap_or(data_root)
    } else {
        data_root
    };
    base.join("logs")
        .join("plugins")
        .join(format!("{plugin_id}.log"))
}

fn resolve_plugin_version_root(
    container_dir: &Path,
    persisted: &BTreeMap<String, TwilightPluginStateRecord>,
) -> Option<PathBuf> {
    if container_dir.join("plugin.json").is_file() {
        return Some(container_dir.to_path_buf());
    }
    let dir_name = container_dir.file_name()?.to_string_lossy();
    if let Some(active_ver) = persisted
        .get(dir_name.as_ref())
        .and_then(|s| s.active_version.as_deref())
    {
        let candidate = container_dir.join(active_ver);
        if candidate.join("plugin.json").is_file() {
            return Some(candidate);
        }
    }
    let mut candidates: Vec<(String, PathBuf)> = fs::read_dir(container_dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_dir() && path.join("plugin.json").is_file() {
                Some((entry.file_name().to_string_lossy().into_owned(), path))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by(|a, b| {
        crate::version::compare_semver(&a.0, &b.0).unwrap_or_else(|_| a.0.cmp(&b.0))
    });
    candidates.pop().map(|(_, p)| p)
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
        let container_dir = item.path();
        if !container_dir.is_dir() {
            continue;
        }
        let Some(version_root) = resolve_plugin_version_root(&container_dir, persisted) else {
            continue;
        };
        let manifest_path = version_root.join("plugin.json");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            tracing::warn!("ignoring invalid JSON in {}", manifest_path.display());
            continue;
        };
        let manifest = match validate_plugin_manifest(&val) {
            Ok(m) => m,
            Err(err) => {
                tracing::warn!(
                    "ignoring invalid plugin manifest {}: {err}",
                    manifest_path.display()
                );
                continue;
            }
        };
        if !built_in
            && (manifest.id == crate::types::INTERNAL_NCM_PLUGIN_ID
                || out.get(&manifest.id).is_some_and(|p| p.built_in))
        {
            continue;
        }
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
        let log_path = resolve_plugin_log_path(data_root, &manifest.id);
        out.insert(
            manifest.id.clone(),
            InstalledPluginEntry {
                manifest,
                container_dir,
                root_dir: version_root,
                data_dir,
                log_path,
                state,
                built_in,
            },
        );
    }
    Ok(())
}
