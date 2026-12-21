use super::*;

impl PluginManager {
    /// Inspects a local `.tep` package without committing it, returning full trust/permission preview evidence.
    pub async fn preview_tep_install(
        &self,
        tep_path: &Path,
    ) -> Result<TwilightPluginInstallPreview> {
        self.preview_tep_candidate(tep_path)
            .await
            .map(|(preview, _)| preview)
    }

    /// One bounded archive inspection supplies both the review receipt and full manifest.
    pub async fn preview_tep_candidate(
        &self,
        tep_path: &Path,
    ) -> Result<(TwilightPluginInstallPreview, TwilightPluginManifest)> {
        let staging_root = self
            .inner
            .config
            .data_root
            .join("staging")
            .join(format!("preview-{}", uuid::Uuid::new_v4()));
        let path = tep_path.to_path_buf();
        let (manifest, sha256) = tokio::task::spawn_blocking(move || {
            let bytes = crate::package::read_tep_bytes(&path)?;
            let sha256 = hex_sha256(&bytes);
            let extracted = crate::package::extract_tep_bytes(&bytes, &staging_root);
            let _ = fs::remove_dir_all(&staging_root);
            Ok::<_, PluginError>((extracted?.manifest, sha256))
        })
        .await
        .map_err(|e| PluginError::Runtime(e.to_string()))??;
        let preview = self
            .build_install_preview(
                &manifest,
                "tep",
                tep_path.to_string_lossy().into_owned(),
                Some(sha256),
                "local-unsigned".to_string(),
                None,
                None,
                false,
                Some(tep_path.to_path_buf()),
            )
            .await?;
        Ok((preview, manifest))
    }

    /// Inspects an unpacked development plugin directory without committing it.
    pub async fn preview_dev_dir_install(
        &self,
        dir: &Path,
    ) -> Result<TwilightPluginInstallPreview> {
        if !dir.is_dir() {
            return Err(PluginError::InvalidInput(format!(
                "开发插件目录不存在：{}",
                dir.display()
            )));
        }
        let manifest_path = dir.join("plugin.json");
        if !manifest_path.is_file() {
            return Err(PluginError::InvalidInput(format!(
                "所选目录缺少 plugin.json：{}",
                dir.display()
            )));
        }
        let raw = fs::read_to_string(&manifest_path)?;
        let val: Value = serde_json::from_str(&raw)?;
        let manifest = validate_plugin_manifest(&val)?;
        self.build_install_preview(
            &manifest,
            "directory",
            dir.to_string_lossy().into_owned(),
            None,
            "dev-directory".to_string(),
            None,
            None,
            false,
            Some(dir.to_path_buf()),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn build_install_preview(
        &self,
        manifest: &TwilightPluginManifest,
        source_kind: &str,
        source_location: String,
        sha256: Option<String>,
        signature_status: String,
        publisher: Option<String>,
        key_fingerprint_sha256: Option<String>,
        official: bool,
        staged_path: Option<PathBuf>,
    ) -> Result<TwilightPluginInstallPreview> {
        let installed = self.inner.installed.read().await;
        let existing = installed.get(&manifest.id);
        let built_in_blocked = manifest.id == crate::types::INTERNAL_NCM_PLUGIN_ID
            || existing.is_some_and(|e| e.built_in);
        let already_installed_version = existing.map(|e| e.manifest.version.clone());

        let mut risk_warnings = Vec::new();
        if built_in_blocked {
            risk_warnings.push("该 ID 属于系统内置扩展，禁止外部覆盖安装。".into());
        }
        if !official {
            match source_kind {
                "directory" => risk_warnings.push(
                    "来自本地未打包开发目录：仅在开发者模式或明确信任代码来源时安装。".into(),
                ),
                "tep" => risk_warnings.push(
                    "本地 .tep 安装包未经过官方 Ed25519 索引签名核验，请确认包来源可信。".into(),
                ),
                _ => {
                    if signature_status != "valid" {
                        risk_warnings.push(format!(
                            "发布者签名状态为 `{signature_status}`，请谨慎核对 SHA-256 与权限列表。"
                        ));
                    }
                }
            }
        }
        if !crate::version::is_compatible_version_range(
            &manifest.engines.twilight_echo,
            &self.inner.config.host_version,
            true,
        ) {
            risk_warnings.push(format!(
                "插件声明兼容范围 `{}`，当前宿主版本为 `{}`。",
                manifest.engines.twilight_echo, self.inner.config.host_version
            ));
        }
        let compatibility_note = inspect_official_plugin_compatibility(&manifest.id)
            .map(|(badge, note)| format!("{badge}：{note}"));

        Ok(TwilightPluginInstallPreview {
            plugin_id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            author: manifest.author.clone(),
            description: manifest.description.clone(),
            source_kind: source_kind.to_string(),
            source_location,
            sha256,
            signature_status,
            publisher,
            key_fingerprint_sha256,
            official,
            permissions: manifest
                .permissions
                .iter()
                .map(|p| p.as_str().to_string())
                .collect(),
            risk_warnings,
            already_installed_version,
            built_in_blocked,
            compatibility_note,
            staged_path,
        })
    }

    /// Installs an unpacked development plugin directory into `<plugins_dir>/<id>/<version>/`.
    pub async fn install_dev_directory(
        &self,
        dir: &Path,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let _guard = self.inner.management.lock().await;
        if !dir.is_dir() {
            return Err(PluginError::InvalidInput(format!(
                "开发插件目录不存在：{}",
                dir.display()
            )));
        }
        let manifest_path = dir.join("plugin.json");
        if !manifest_path.is_file() {
            return Err(PluginError::InvalidInput(format!(
                "所选目录缺少 plugin.json：{}",
                dir.display()
            )));
        }
        let raw = fs::read_to_string(&manifest_path)?;
        let val: Value = serde_json::from_str(&raw)?;
        let validated = validate_plugin_manifest(&val)?;
        let plugin_id = validated.id.clone();

        if plugin_id == crate::types::INTERNAL_NCM_PLUGIN_ID
            || self
                .inner
                .installed
                .read()
                .await
                .get(&plugin_id)
                .is_some_and(|p| p.built_in)
        {
            return Err(PluginError::InvalidInput("自带插件不能被覆盖安装".into()));
        }

        let staging_root = self
            .inner
            .config
            .data_root
            .join("staging")
            .join(format!("dev-{}", uuid::Uuid::new_v4()));
        copy_dir_recursive(dir, &staging_root)?;

        let container_dir = self.inner.config.plugins_dir.join(&plugin_id);
        let target_version_dir = container_dir.join(&validated.version);
        self.deactivate_plugin(&plugin_id).await;

        let manifest =
            trial_staged_plugin_candidate(&staging_root, &target_version_dir, |live_dir| {
                let raw = fs::read_to_string(live_dir.join("plugin.json"))?;
                let val: Value = serde_json::from_str(&raw)?;
                validate_plugin_manifest(&val)
            })?;
        let _ = fs::remove_dir_all(&staging_root);
        prune_superseded_versions(&container_dir, &manifest.version);

        self.finalize_installed_entry(
            manifest,
            container_dir,
            target_version_dir,
            TwilightPluginSource::Directory,
            enable_after_install,
        )
        .await
    }

    /// Uninstalls a user plugin cleanly: blocks bundled plugins, stops active runtime (`deactivate()`),
    /// removes `<plugins_dir>/<id>`, optionally removes private data (`remove_data`), and updates state file.
    pub async fn uninstall_plugin(&self, plugin_id: &str, remove_data: bool) -> Result<()> {
        let _guard = self.inner.management.lock().await;
        self.uninstall_plugin_unlocked(plugin_id, remove_data).await
    }

    pub(super) async fn uninstall_plugin_unlocked(
        &self,
        plugin_id: &str,
        remove_data: bool,
    ) -> Result<()> {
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
        if entry.built_in || plugin_id == crate::types::INTERNAL_NCM_PLUGIN_ID {
            return Err(PluginError::InvalidInput(
                "自带插件不能卸载；如需关闭，请在插件页停用".into(),
            ));
        }

        self.deactivate_plugin(plugin_id).await;

        if entry.container_dir.exists() {
            fs::remove_dir_all(&entry.container_dir)?;
        } else if entry.root_dir.exists() {
            fs::remove_dir_all(&entry.root_dir)?;
        }

        if remove_data {
            if entry.data_dir.exists() {
                let _ = fs::remove_dir_all(&entry.data_dir);
            }
            let _ = self.inner.settings_repo.delete_all_for_plugin(plugin_id);
            let _ = clear_plugin_log(&entry.log_path);
            let _ = fs::remove_file(&entry.log_path);
        }

        self.inner.installed.write().await.remove(plugin_id);
        self.inner.experiences_index.write().await.remove(plugin_id);
        self.inner.ui_contributions.write().await.remove(plugin_id);
        self.inner.health_records.lock().unwrap().remove(plugin_id);
        self.inner.persist_states().await?;
        self.inner.provider_epoch.fetch_add(1, Ordering::Release);
        Ok(())
    }

    /// Installs or atomically upgrades a `.tep` archive into `<plugins_dir>/<id>/<ver>/`
    /// cleanly using `trial_staged_plugin_candidate`.
    pub async fn install_tep_package(
        &self,
        tep_path: &Path,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        self.install_tep_package_with_source(
            tep_path,
            TwilightPluginSource::Tep,
            enable_after_install,
        )
        .await
    }

    /// Installs a `.tep` package recording its origin (`Tep` or `Index`).
    pub async fn install_tep_package_with_source(
        &self,
        tep_path: &Path,
        source: TwilightPluginSource,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let bytes = crate::package::read_tep_bytes(tep_path)?;
        self.install_tep_bytes(&bytes, source, enable_after_install)
            .await
    }

    /// Install only bytes that match the manifest and trust receipt shown to the user.
    pub async fn install_previewed_tep(
        &self,
        preview: &TwilightPluginInstallPreview,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        if preview.source_kind != "tep" || preview.built_in_blocked {
            return Err(PluginError::InvalidInput("扩展包预览无效".into()));
        }
        let bytes = crate::package::read_tep_bytes(Path::new(&preview.source_location))?;
        if preview.sha256.as_deref() != Some(hex_sha256(&bytes).as_str()) {
            return Err(PluginError::Security(
                "扩展包在预览后发生变化，请重新选择并确认".into(),
            ));
        }
        self.install_tep_bytes(&bytes, TwilightPluginSource::Tep, enable_after_install)
            .await
    }

    async fn install_tep_bytes(
        &self,
        bytes: &[u8],
        source: TwilightPluginSource,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let _guard = self.inner.management.lock().await;
        self.install_tep_bytes_unlocked(bytes, source, enable_after_install)
            .await
    }

    pub(super) async fn install_tep_bytes_unlocked(
        &self,
        bytes: &[u8],
        source: TwilightPluginSource,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let staging_root = self
            .inner
            .config
            .data_root
            .join("staging")
            .join(uuid::Uuid::new_v4().to_string());
        let candidate = bytes.to_vec();
        let staging = staging_root.clone();
        let extraction = tokio::task::spawn_blocking(move || {
            crate::package::extract_tep_bytes(&candidate, &staging)
        })
        .await
        .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let extracted = match extraction {
            Ok(p) => p,
            Err(e) => {
                let _ = fs::remove_dir_all(&staging_root);
                return Err(e);
            }
        };
        let plugin_id = extracted.manifest.id.clone();
        if plugin_id == crate::types::INTERNAL_NCM_PLUGIN_ID
            || self
                .inner
                .installed
                .read()
                .await
                .get(&plugin_id)
                .is_some_and(|p| p.built_in)
        {
            let _ = fs::remove_dir_all(&staging_root);
            return Err(PluginError::InvalidInput("自带插件不能被覆盖安装".into()));
        }

        let container_dir = self.inner.config.plugins_dir.join(&plugin_id);
        let target_version_dir = container_dir.join(&extracted.manifest.version);
        self.deactivate_plugin(&plugin_id).await;

        let package_dir = extracted.package_root.clone();
        let manifest =
            trial_staged_plugin_candidate(&package_dir, &target_version_dir, |live_dir| {
                let raw = fs::read_to_string(live_dir.join("plugin.json"))?;
                let val: Value = serde_json::from_str(&raw)?;
                validate_plugin_manifest(&val)
            })?;
        let _ = fs::remove_dir_all(&staging_root);
        prune_superseded_versions(&container_dir, &manifest.version);

        self.finalize_installed_entry(
            manifest,
            container_dir,
            target_version_dir,
            source,
            enable_after_install,
        )
        .await
    }

    async fn finalize_installed_entry(
        &self,
        manifest: TwilightPluginManifest,
        container_dir: PathBuf,
        version_root: PathBuf,
        source: TwilightPluginSource,
        enable_after_install: bool,
    ) -> Result<TwilightPluginManifest> {
        let plugin_id = manifest.id.clone();
        let now = chrono::Utc::now().to_rfc3339();
        let prev_installed_at = self
            .inner
            .installed
            .read()
            .await
            .get(&plugin_id)
            .map(|e| e.state.installed_at.clone());
        let data_dir = self.inner.config.data_root.join("storage").join(&plugin_id);
        let log_path = resolve_plugin_log_path(&self.inner.config.data_root, &plugin_id);
        let state = TwilightPluginStateRecord {
            enabled: enable_after_install,
            installed_at: prev_installed_at.unwrap_or_else(|| now.clone()),
            updated_at: now,
            source,
            active_version: Some(manifest.version.clone()),
            last_error: None,
            native_dsp_parameters: None,
        };

        let exps = normalize_experiences(
            manifest.api_version,
            &manifest.plugin_type,
            &manifest.permissions,
            manifest.contributes.as_ref(),
        )
        .unwrap_or_default();
        if exps.is_empty() {
            self.inner
                .experiences_index
                .write()
                .await
                .remove(&plugin_id);
        } else {
            self.inner
                .experiences_index
                .write()
                .await
                .insert(plugin_id.clone(), exps);
        }

        let has_main = manifest.main.is_some();
        self.inner.installed.write().await.insert(
            plugin_id.clone(),
            InstalledPluginEntry {
                manifest: manifest.clone(),
                container_dir,
                root_dir: version_root,
                data_dir,
                log_path,
                state,
                built_in: false,
            },
        );
        self.inner.persist_states().await?;
        self.inner.provider_epoch.fetch_add(1, Ordering::Release);

        if enable_after_install && has_main {
            if let Err(err) = self.ensure_plugin_active(&plugin_id).await {
                if let Some(entry) = self.inner.installed.write().await.get_mut(&plugin_id) {
                    entry.state.last_error = Some(redact_sensitive_text(&err.to_string()));
                }
                let _ = self.inner.persist_states().await;
            }
        }
        Ok(manifest)
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    let canon_src = fs::canonicalize(src)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            return Err(PluginError::Security(format!(
                "dev plugin directory must not contain symlinks: {}",
                path.display()
            )));
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            let canon_child = fs::canonicalize(&path)?;
            if !canon_child.starts_with(&canon_src) {
                return Err(PluginError::Security(format!(
                    "dev plugin directory escaped root: {}",
                    path.display()
                )));
            }
            copy_dir_recursive(&path, &target)?;
        } else if file_type.is_file() {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn prune_superseded_versions(container_dir: &Path, active_version: &str) {
    let Ok(entries) = fs::read_dir(container_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == active_version || name_str.contains(".rollback-") {
            continue;
        }
        let p = entry.path();
        if p.is_dir() {
            let _ = fs::remove_dir_all(p);
        } else if p.is_file() {
            let _ = fs::remove_file(p);
        }
    }
}
