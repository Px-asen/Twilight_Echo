//! Workshop Apply uses the same generated TEP and plugin registry as exported themes.
use super::*;
use std::io::Write;

pub(super) fn selection(id: &str) -> ThemeSelection {
    ThemeSelection::Plugin {
        plugin_id: format!("com.twilightecho.theme.user-{id}"),
        theme_id: "custom".into(),
    }
}
pub(super) fn selected_runtime(
    project: Option<&WorkshopProject>,
    active: &ThemeSelection,
) -> Option<WorkshopRuntimeState> {
    project
        .filter(|project| *active == selection(&project.id))
        .and_then(|project| build_workshop_runtime_state(project, false))
}
pub(super) fn selected_snapshot(data: &Path, active: &ThemeSelection) -> Option<WorkshopProject> {
    let ThemeSelection::Plugin {
        plugin_id,
        theme_id,
    } = active
    else {
        return None;
    };
    if theme_id != "custom" {
        return None;
    }
    let id = plugin_id.strip_prefix("com.twilightecho.theme.user-")?;
    let path = data
        .join("theme-workshop/projects")
        .join(format!("{}.applied.json", sanitize_id(id)));
    match load_json_file_with_backup::<Box<WorkshopProject>, _>(
        &path,
        JsonFileOptions {
            label: "workshop-applied",
            max_bytes: MAX_WORKSHOP_PROJECT_BYTES,
        },
        |project| project.id == id,
    )
    .ok()?
    {
        JsonFileLoadResult::Loaded(project)
        | JsonFileLoadResult::Recovered { value: project, .. } => Some(*project),
        _ => None,
    }
}
fn same_candidate(a: &WorkshopProject, b: &WorkshopProject) -> bool {
    a.id == b.id && workshop_store::content_equal(a, b)
}
impl TwilightDesktopApp {
    pub(crate) fn workshop_package_pending(&self) -> bool {
        self.appearance_domain.installing_workshop.is_some()
            || self.appearance_domain.removing_workshop.is_some()
    }
    pub(super) fn take_prepared_workshop(&mut self, project: &WorkshopProject) -> bool {
        self.appearance_domain
            .prepared_workshop
            .take()
            .is_some_and(|prepared| same_candidate(&prepared, project))
    }

    pub(super) fn install_workshop_candidate(
        &mut self,
        project: &WorkshopProject,
        cx: &mut Context<Self>,
    ) {
        if self.appearance_domain.installing_workshop.is_some()
            || self.appearance_domain.removing_workshop.is_some()
        {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let candidate = project.clone();
        self.appearance_domain.installing_workshop = Some(Box::new(candidate.clone()));
        if let Ok(mut shared) = self.shared.lock() {
            shared.appearance_workspace.source_error.clear();
            shared.appearance_workspace.source_notice = "正在安装工坊主题…".into();
            shared.appearance_workspace.workshop_installing = true;
        }
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let bytes = write_workshop_tep_archive(&candidate).map_err(|e| e.to_string())?;
            let mut archive = tempfile::Builder::new()
                .prefix("workshop-apply-")
                .suffix(".tep")
                .tempfile_in(&rt.app().paths().cache_dir)
                .map_err(|e| e.to_string())?;
            archive.write_all(&bytes).map_err(|e| e.to_string())?;
            archive.flush().map_err(|e| e.to_string())?;
            let manifest = rt
                .install_tep_package_confirmed(archive.path(), true)
                .await
                .map_err(|e| e.to_string())?;
            let ThemeSelection::Plugin { plugin_id, .. } = selection(&candidate.id) else {
                unreachable!()
            };
            if manifest.id != plugin_id {
                return Err("已安装主题的插件标识与项目不一致".into());
            }
            Ok::<_, String>(())
        });
        let queue = self.event_queue.clone();
        cx.spawn(async move |_, _| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|v| v);
            push_event(
                &queue,
                AppEvent::AppearanceDomainEvent(Event::WorkshopPackageInstalled(result)),
            );
        })
        .detach();
        cx.notify();
    }

    pub(super) fn accept_workshop_install(
        &mut self,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let Some(candidate) = self.appearance_domain.installing_workshop.take() else {
            return;
        };
        if let Ok(mut shared) = self.shared.lock() {
            shared.appearance_workspace.workshop_installing = false;
        }
        let result = result.and_then(|()| {
            let current = self.shared.lock().map_err(|e| e.to_string())?;
            let model = &current.appearance_workspace;
            if !same_candidate(&candidate, &model.workshop.project)
                || !(model.active_tab == AppearanceWorkspaceTab::Workshop
                    || model.selected_preset_id == format!("workshop:{}", candidate.id))
            {
                return Err("主题已安装，但当前草稿已变化；再次应用后才会切换外观。".into());
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.appearance_domain.prepared_workshop = Some(candidate);
                self.persist_workspace_to_runtime(cx);
                self.handle_plugins_domain_event(
                    super::super::plugins_controller::Event::HydratePlugins,
                    cx,
                );
            }
            Err(error) => {
                if let Ok(mut shared) = self.shared.lock() {
                    shared.appearance_workspace.source_error = format!("应用主题失败：{error}");
                    shared.appearance_workspace.source_notice.clear();
                    shared.appearance_workspace.dirty = true;
                }
                cx.notify();
            }
        }
    }

    pub(super) fn uninstall_workshop_package(&mut self, cx: &mut Context<Self>) {
        if self.appearance_domain.removing_workshop.is_some()
            || self.appearance_domain.installing_workshop.is_some()
        {
            return;
        }
        let (Some(rt), Some(project)) = (
            self.runtime.clone(),
            self.appearance_domain.applied_workshop.as_ref(),
        ) else {
            return;
        };
        let id = project.id.clone();
        let ThemeSelection::Plugin { plugin_id, .. } = selection(&id) else {
            unreachable!()
        };
        self.appearance_domain.removing_workshop = Some(id.clone());
        if let Ok(mut shared) = self.shared.lock() {
            shared.appearance_workspace.source_error.clear();
            shared.appearance_workspace.source_notice = "正在卸载工坊主题…".into();
        }
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            // Keep plugin data and the editable project, as in the ordinary uninstall path.
            // Older native previews saved only an applied snapshot. Those
            // projects remain removable without requiring a registry entry.
            if rt
                .plugin_manager()
                .list_descriptors()
                .await
                .iter()
                .any(|p| p.manifest.id == plugin_id)
            {
                rt.uninstall_plugin(&plugin_id, false)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Ok::<_, String>(())
        });
        let queue = self.event_queue.clone();
        cx.spawn(async move |_, _| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|v| v);
            push_event(
                &queue,
                AppEvent::AppearanceDomainEvent(Event::WorkshopPackageRemoved(id, result)),
            );
        })
        .detach();
    }

    pub(super) fn accept_workshop_removal(
        &mut self,
        id: &str,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if self.appearance_domain.removing_workshop.as_deref() != Some(id) {
            return;
        }
        self.appearance_domain.removing_workshop = None;
        let result = result.and_then(|()| {
            let rt = self
                .runtime
                .as_ref()
                .ok_or_else(|| "主题运行环境不可用".to_string())?;
            let mut library = self.appearance_domain.library.clone();
            let removed = selection(id);
            if library.active_theme == removed {
                library.active_theme = ThemeSelection::default();
            }
            persistence::persist_candidate(&rt.app().paths().data_dir, &library, None, || {
                rt.app().try_update_settings(|settings| {
                    if settings.active_theme == removed {
                        settings.active_theme = ThemeSelection::default();
                    }
                    Ok(())
                })?;
                Ok(())
            })
            .map_err(|e| e.to_string())?;
            remove_applied_workshop_snapshot(&rt.app().paths().data_dir, id)
                .map_err(|error| error.to_string())?;
            self.appearance_domain.library = library;
            Ok(())
        });
        match result {
            Ok(()) => {
                self.appearance_domain.applied_workshop = None;
                if let Ok(mut shared) = self.shared.lock() {
                    let model = &mut shared.appearance_workspace;
                    model.workshop_applied_id = None;
                    model.workshop_live_preview = false;
                    if model.selected_preset_id == selection_to_source_key(&selection(id)) {
                        model.selected_preset_id = format!("workshop:{id}");
                        model.selected_profile = None;
                    }
                    model.source_error.clear();
                    model.source_notice = "已卸载工坊主题，项目草稿已保留".into();
                    recompute_contrast_and_summaries(model, &self.appearance_domain);
                }
                self.hydrate_appearance_from_runtime(cx);
                self.handle_plugins_domain_event(
                    super::super::plugins_controller::Event::HydratePlugins,
                    cx,
                );
            }
            Err(error) => {
                if let Ok(mut shared) = self.shared.lock() {
                    shared.appearance_workspace.source_error = format!("卸载主题失败：{error}");
                }
                cx.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn applied_package_identity_matches_export_and_changed_draft_cannot_activate() {
        let project = WorkshopProject::new("apply-check", "Theme", None);
        let parsed =
            parse_tep_theme_package(&write_workshop_tep_archive(&project).unwrap()).unwrap();
        assert_eq!(
            selection(&project.id),
            ThemeSelection::Plugin {
                plugin_id: parsed.manifest.id,
                theme_id: parsed.themes[0].id.clone()
            }
        );
        let mut changed = project.clone();
        changed.css = ".home{color:red}".into();
        assert!(!same_candidate(&project, &changed));
    }

    #[test]
    fn switching_away_disables_installed_css_and_switching_back_restores_it() {
        let mut project = WorkshopProject::new("installed", "Theme", None);
        project.css = ".home{color:#123456}".into();
        let own = selection(&project.id);
        assert!(selected_runtime(Some(&project), &own).is_some());
        for other in [
            ThemeSelection::default(),
            ThemeSelection::User {
                id: "personal".into(),
            },
            selection("another-installed-theme"),
        ] {
            assert!(selected_runtime(Some(&project), &other).is_none());
        }
        let restored = selected_runtime(Some(&project), &own).unwrap();
        assert_eq!(
            restored.compiled.css,
            compile_workshop_theme(&project).unwrap().css
        );
        assert!(selected_runtime(None, &own).is_none());
    }

    #[test]
    fn installed_projects_keep_separate_snapshots_when_switching_and_uninstalling() {
        let dir = tempfile::tempdir().unwrap();
        let first = WorkshopProject::new("first", "First", None);
        let second = WorkshopProject::new("second", "Second", None);
        save_applied_workshop_snapshot(dir.path(), &first).unwrap();
        save_applied_workshop_snapshot(dir.path(), &second).unwrap();
        assert_eq!(
            selected_snapshot(dir.path(), &selection("first"))
                .unwrap()
                .id,
            "first"
        );
        assert_eq!(
            selected_snapshot(dir.path(), &selection("second"))
                .unwrap()
                .id,
            "second"
        );
        remove_applied_workshop_snapshot(dir.path(), "first").unwrap();
        assert!(selected_snapshot(dir.path(), &selection("first")).is_none());
        assert_eq!(
            selected_snapshot(dir.path(), &selection("second"))
                .unwrap()
                .id,
            "second"
        );
        assert!(
            dir.path()
                .join("theme-workshop/active-project.json")
                .is_file()
        );
        remove_applied_workshop_snapshot(dir.path(), "second").unwrap();
        assert!(
            !dir.path()
                .join("theme-workshop/active-project.json")
                .exists()
        );
    }
}
