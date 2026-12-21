//! Advanced projects auto-save locally; Apply is a separate installation transaction.
use super::*;

impl TwilightDesktopApp {
    pub(super) fn in_advanced_workshop(&self) -> bool {
        self.appearance_domain.session_active
            && self.shared.lock().is_ok_and(|shared| {
                shared.appearance_workspace.active_tab == AppearanceWorkspaceTab::Workshop
            })
    }
    pub(super) fn schedule_workshop_save(&mut self, cx: &mut Context<Self>) {
        let workshop = self.shared.lock().is_ok_and(|shared| {
            shared.appearance_workspace.active_tab == AppearanceWorkspaceTab::Workshop
        });
        if !workshop {
            return;
        }
        self.appearance_domain.workshop_save_generation = self
            .appearance_domain
            .workshop_save_generation
            .wrapping_add(1);
        let generation = self.appearance_domain.workshop_save_generation;
        if let Ok(mut shared) = self.shared.lock() {
            shared.appearance_workspace.workshop_save_state = "pending".into();
        }
        if self.appearance_domain.parameter_history.gesture.is_some() {
            return;
        }
        let queue = self.event_queue.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            push_event(
                &queue,
                AppEvent::AppearanceDomainEvent(Event::WorkshopSaveDraft(generation)),
            );
        })
        .detach();
    }

    pub(super) fn persist_workshop_draft(&mut self, cx: &mut Context<Self>) -> bool {
        if let Ok(mut shared) = self.shared.lock() {
            if !shared.appearance_workspace.workshop.invalid_meta.is_empty() {
                shared.appearance_workspace.source_error =
                    "补全名称和版本后才能保存或切换项目。".into();
                cx.notify();
                return false;
            }
        }
        if self.appearance_domain.parameter_history.gesture.is_some() {
            return true;
        }
        self.appearance_domain.parameter_history.clear_input();
        self.appearance_domain.workshop_save_generation = self
            .appearance_domain
            .workshop_save_generation
            .wrapping_add(1);
        let Some(runtime) = self.runtime.clone() else {
            return false;
        };
        let Some(mut project) = self
            .shared
            .lock()
            .ok()
            .map(|shared| shared.appearance_workspace.workshop.project.clone())
        else {
            return false;
        };
        let previous = self
            .appearance_domain
            .workshop_projects
            .iter()
            .find(|saved| saved.id == project.id);
        if previous.is_some_and(|previous| workshop_store::content_equal(previous, &project)) {
            if let Ok(mut shared) = self.shared.lock() {
                if shared.appearance_workspace.workshop_save_state == "failed"
                    || shared
                        .appearance_workspace
                        .source_error
                        .starts_with("保存项目失败：")
                {
                    shared.appearance_workspace.source_error.clear();
                }
                shared.appearance_workspace.workshop_save_state = "saved".into();
            }
            return true;
        }
        if let Some(previous) = previous {
            project.revision = previous.revision;
        }
        match workshop_store::save_draft(&runtime.app().paths().data_dir, &project) {
            Ok(project) => {
                if let Some(previous) = self
                    .appearance_domain
                    .workshop_projects
                    .iter_mut()
                    .find(|saved| saved.id == project.id)
                {
                    *previous = project.clone();
                } else {
                    self.appearance_domain
                        .workshop_projects
                        .insert(0, project.clone());
                }
                if let Ok(mut shared) = self.shared.lock() {
                    let model = &mut shared.appearance_workspace;
                    model.workshop.project.revision = project.revision;
                    model.workshop.project.updated_at = project.updated_at;
                    model.workshop_save_state = "saved".into();
                    model.source_error.clear();
                    recompute_contrast_and_summaries(model, &self.appearance_domain);
                }
                cx.notify();
                true
            }
            Err(error) => {
                if let Ok(mut shared) = self.shared.lock() {
                    shared.appearance_workspace.workshop_save_state = "failed".into();
                    shared.appearance_workspace.source_error = format!("保存项目失败：{error}");
                }
                self.save_appearance_recovery(cx);
                cx.notify();
                false
            }
        }
    }

    pub(super) fn adopt_workshop_project(
        &mut self,
        project: WorkshopProject,
        cx: &mut Context<Self>,
    ) {
        self.appearance_domain.base_update.cancel();
        self.appearance_domain.parameter_history = Default::default();
        self.appearance_domain.workshop_save_generation = self
            .appearance_domain
            .workshop_save_generation
            .wrapping_add(1);
        self.appearance_domain.undo_stack.clear();
        self.appearance_domain.redo_stack.clear();
        let dirty = self
            .appearance_domain
            .applied_workshop
            .as_ref()
            .is_none_or(|applied| !workshop_store::content_equal(applied, &project));
        if let Some(existing) = self
            .appearance_domain
            .workshop_projects
            .iter_mut()
            .find(|existing| existing.id == project.id)
        {
            *existing = project.clone();
        } else {
            self.appearance_domain
                .workshop_projects
                .insert(0, project.clone());
        }
        if let Ok(mut shared) = self.shared.lock() {
            let model = &mut shared.appearance_workspace;
            model.selected_preset_id = format!("workshop:{}", project.id);
            if let Some(layers) = workshop_store::load_project_layers(&project) {
                model.layers = layers;
            }
            model.workshop.project = project;
            model.workshop.candidate = None;
            model.workshop.checking_base = false;
            model.workshop.invalid_meta.clear();
            model.workshop.recompute_diagnostics();
            model.active_tab = AppearanceWorkspaceTab::Workshop;
            model.active_part = AppearancePartId::Overview;
            model.workshop_context_visible = true;
            model.workshop_part_focus = false;
            model.workshop_context_color = "token:color.primary.500".into();
            model.can_undo = false;
            model.can_redo = false;
            model.dirty = dirty;
            model.workshop_live_preview = false;
            model.workshop_save_state = "saved".into();
            model.source_error.clear();
            model.open_dropdown = None;
            recompute_contrast_and_summaries(model, &self.appearance_domain);
        }
        self.accept_appearance_baseline();
        self.sync_active_theme_from_workspace(cx);
        cx.notify();
    }

    pub(super) fn import_workshop_project(
        &mut self,
        mut project: WorkshopProject,
        cx: &mut Context<Self>,
    ) {
        if self.in_advanced_workshop() && !self.persist_workshop_draft(cx) {
            return;
        }
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        project.id = format!("ws-{}", uuid::Uuid::new_v4());
        project.revision = 0;
        project.last_applied = None;
        match workshop_store::save_draft(&runtime.app().paths().data_dir, &project) {
            Ok(saved) => {
                let notice = format!("正在预览：{}", saved.name);
                self.adopt_workshop_project(saved, cx);
                if let Ok(mut shared) = self.shared.lock() {
                    shared.appearance_workspace.source_notice = notice;
                }
            }
            Err(error) => {
                if let Ok(mut shared) = self.shared.lock() {
                    shared.appearance_workspace.source_error = format!("导入项目失败：{error}");
                }
                cx.notify();
            }
        }
    }

    pub(super) fn create_workshop_from_template(&mut self, template: &str, cx: &mut Context<Self>) {
        if !self.persist_workshop_draft(cx) {
            return;
        }
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        let created = twilight_theme::create_workshop_template(
            format!("ws-{}", uuid::Uuid::new_v4()),
            template,
        )
        .map_err(anyhow::Error::from)
        .and_then(|project| workshop_store::save_draft(&runtime.app().paths().data_dir, &project));
        match created {
            Ok(saved) => self.adopt_workshop_project(saved, cx),
            Err(error) => {
                if let Ok(mut shared) = self.shared.lock() {
                    shared.appearance_workspace.source_error = format!("创建项目失败：{error}");
                }
                cx.notify();
            }
        }
    }

    pub(super) fn duplicate_workshop_project(&mut self, cx: &mut Context<Self>) {
        if !self.persist_workshop_draft(cx) {
            return;
        }
        let Some(mut project) = self
            .shared
            .lock()
            .ok()
            .map(|shared| shared.appearance_workspace.workshop.project.clone())
        else {
            return;
        };
        project.name = format!(
            "{} 副本",
            project.name.chars().take(155).collect::<String>()
        );
        self.import_workshop_project(project, cx);
    }

    pub(super) fn request_workshop_delete(&mut self, cx: &mut Context<Self>) {
        if !self.in_advanced_workshop() || !self.persist_workshop_draft(cx) {
            return;
        }
        if let Ok(mut shared) = self.shared.lock() {
            let m = &mut shared.appearance_workspace;
            m.workshop_delete = Some((
                m.workshop.project.id.clone(),
                m.workshop.project.revision,
                m.workshop.project.name.clone(),
            ));
            m.open_dropdown = None;
        }
        cx.notify();
    }

    pub(super) fn resolve_workshop_delete(&mut self, confirm: bool, cx: &mut Context<Self>) {
        let Some((id, revision, _)) = self
            .shared
            .lock()
            .ok()
            .and_then(|mut s| s.appearance_workspace.workshop_delete.take())
        else {
            return;
        };
        if !confirm {
            cx.notify();
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let selected = self
            .shared
            .lock()
            .ok()
            .map(|g| g.appearance_workspace.workshop.project.clone());
        let Some(p) = selected.filter(|p| p.id == id && p.revision == revision) else {
            return;
        };
        let installed = self
            .appearance_domain
            .applied_workshop
            .as_ref()
            .is_some_and(|p| p.id == id);
        if let Err(e) = workshop_store::delete_draft(&rt.app().paths().data_dir, &p, installed) {
            if let Ok(mut g) = self.shared.lock() {
                g.appearance_workspace.source_error = format!("删除项目失败：{e}");
            }
            cx.notify();
            return;
        }
        self.appearance_domain.workshop_save_generation = self
            .appearance_domain
            .workshop_save_generation
            .wrapping_add(1);
        self.appearance_domain
            .workshop_projects
            .retain(|p| p.id != id);
        self.appearance_domain
            .workshop_projects
            .sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        if let Some(next) = self.appearance_domain.workshop_projects.first().cloned() {
            self.adopt_workshop_project(next, cx);
        } else {
            self.reload_confirmed_appearance_editor(cx);
            if let Ok(mut g) = self.shared.lock() {
                g.appearance_workspace.active_tab = AppearanceWorkspaceTab::Studio;
                g.appearance_workspace.workshop_tool = None;
            }
        }
        cx.notify();
    }

    pub(super) fn restore_applied_workshop_project(&mut self, cx: &mut Context<Self>) {
        if !self.persist_workshop_draft(cx) {
            return;
        }
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        let Some(current) = self
            .shared
            .lock()
            .ok()
            .map(|shared| shared.appearance_workspace.workshop.project.clone())
        else {
            return;
        };
        let path = runtime
            .app()
            .paths()
            .data_dir
            .join("theme-workshop/projects")
            .join(format!("{}.applied.json", sanitize_id(&current.id)));
        let result = (|| -> anyhow::Result<WorkshopProject> {
            let mut saved: Box<WorkshopProject> = serde_json::from_slice(&std::fs::read(path)?)?;
            saved.revision = current.revision;
            workshop_store::save_draft(&runtime.app().paths().data_dir, &saved)
        })();
        match result {
            Ok(saved) => self.adopt_workshop_project(saved, cx),
            Err(error) => {
                if let Ok(mut shared) = self.shared.lock() {
                    shared.appearance_workspace.source_error = format!("恢复应用版本失败：{error}");
                }
                cx.notify();
            }
        }
    }
}
