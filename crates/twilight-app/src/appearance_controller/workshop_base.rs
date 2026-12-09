//! Installed-source candidates belong to the preview until the user adopts them.
use super::*;
use twilight_theme::WorkshopBase;

#[derive(Default)]
pub(super) struct BaseUpdate {
    generation: u64,
    pending: Option<(String, u64)>,
}
impl BaseUpdate {
    fn begin(&mut self, project: &str) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.pending = Some((project.into(), self.generation));
        self.generation
    }
    fn finish(&mut self, project: &str, generation: u64, current: &str) -> bool {
        if self
            .pending
            .as_ref()
            .is_none_or(|p| p.0 != project || p.1 != generation)
        {
            return false;
        }
        self.pending = None;
        project == current
    }
    pub(super) fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = None;
    }
}

impl TwilightDesktopApp {
    pub(super) fn update_workshop_meta_field(
        &mut self,
        field: String,
        value: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .shared
            .lock()
            .is_ok_and(|g| g.appearance_workspace.workshop.checking_base)
        {
            return;
        }
        let valid = match field.as_str() {
            "name" => !value.trim().is_empty() && value.encode_utf16().count() <= 160,
            "version" => valid_project_version(&value),
            "author" | "description" => true,
            _ => return,
        };
        if !valid {
            if let Ok(mut g) = self.shared.lock() {
                g.appearance_workspace
                    .workshop
                    .invalid_meta
                    .insert(field, value);
            }
            self.save_appearance_recovery(cx);
            cx.notify();
            return;
        }
        self.appearance_domain.parameter_history.continuous();
        self.mutate_appearance_with_undo(cx, |m, _| {
            m.workshop.invalid_meta.remove(&field);
            let p = &mut m.workshop.project;
            match field.as_str() {
                "name" => p.name = value,
                "author" => p.author = value,
                "version" => p.version = value,
                _ => p.description = value,
            }
            m.workshop.recompute_diagnostics();
        });
    }
    pub(super) fn block_workshop_candidate_finish(&mut self, cx: &mut Context<Self>) -> bool {
        let mut blocked = false;
        if let Ok(mut g) = self.shared.lock() {
            let m = &mut g.appearance_workspace;
            if m.active_tab == AppearanceWorkspaceTab::Workshop
                && (m.workshop.candidate.is_some() || m.workshop.checking_base)
            {
                m.source_error = "请先采用或取消基础主题候选版本".into();
                blocked = true;
            }
        }
        if blocked {
            cx.notify();
        }
        blocked
    }
    pub(super) fn check_workshop_base(&mut self, cx: &mut Context<Self>) {
        if !self.persist_workshop_draft(cx) {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(project) = self
            .shared
            .lock()
            .ok()
            .map(|g| g.appearance_workspace.workshop.project.clone())
        else {
            return;
        };
        let (Some(plugin), Some(theme)) = (
            project.base.plugin_id.clone(),
            project.base.theme_id.clone(),
        ) else {
            if let Ok(mut g) = self.shared.lock() {
                g.appearance_workspace.source_error = "该项目没有来源插件".into();
            }
            return;
        };
        let generation = self.appearance_domain.base_update.begin(&project.id);
        if let Ok(mut g) = self.shared.lock() {
            g.appearance_workspace.workshop.checking_base = true;
            g.appearance_workspace.workshop_live_preview = false;
            g.appearance_workspace.source_error.clear();
        }
        self.sync_active_theme_from_workspace(cx);
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = async {
                let descriptor = rt
                    .plugin_manager()
                    .list_descriptors()
                    .await
                    .into_iter()
                    .find(|p| p.manifest.id == plugin)
                    .ok_or_else(|| "来源主题插件已卸载".to_string())?;
                if !descriptor.enabled {
                    return Err("请先启用来源主题插件".to_string());
                }
                let manifest =
                    serde_json::to_value(descriptor.manifest).map_err(|e| e.to_string())?;
                tokio::task::spawn_blocking(move || {
                    twilight_theme::workshop_base::snapshot(
                        &descriptor.paths.version_root,
                        &manifest,
                        &theme,
                    )
                    .map(Box::new)
                    .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())?
            }
            .await;
            push_event(
                &q,
                AppEvent::AppearanceDomainEvent(Event::WorkshopBaseLoaded(
                    project.id, generation, result,
                )),
            );
        })
        .detach();
    }
    pub(super) fn accept_workshop_base(
        &mut self,
        project: &str,
        generation: u64,
        result: Result<Box<WorkshopBase>, String>,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .shared
            .lock()
            .ok()
            .map(|g| g.appearance_workspace.workshop.project.id.clone())
            .unwrap_or_default();
        if !self
            .appearance_domain
            .base_update
            .finish(project, generation, &current)
        {
            return;
        }
        if let Ok(mut g) = self.shared.lock() {
            let m = &mut g.appearance_workspace;
            m.workshop.checking_base = false;
            match result {
                Ok(base) => {
                    m.workshop.candidate = Some(*base);
                    m.workshop.recompute_diagnostics();
                    m.source_error.clear();
                }
                Err(e) => m.source_error = e,
            }
        }
        self.sync_active_theme_from_workspace(cx);
        self.save_appearance_recovery(cx);
        cx.notify();
    }
    pub(super) fn adopt_workshop_base(&mut self, cx: &mut Context<Self>) {
        let base = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.appearance_workspace.workshop.candidate.clone());
        if let Some(base) = base {
            self.appearance_domain.base_update.cancel();
            self.mutate_appearance_with_undo(cx, move |m, _| {
                m.workshop.project.base = base;
                m.workshop.candidate = None;
                m.workshop.checking_base = false;
                m.workshop.recompute_diagnostics();
            });
        }
    }
    pub(super) fn cancel_workshop_base(&mut self, cx: &mut Context<Self>) {
        self.appearance_domain.base_update.cancel();
        if let Ok(mut g) = self.shared.lock() {
            let m = &mut g.appearance_workspace;
            m.workshop.candidate = None;
            m.workshop.checking_base = false;
            m.workshop.recompute_diagnostics();
        }
        self.sync_active_theme_from_workspace(cx);
        self.save_appearance_recovery(cx);
        cx.notify();
    }
}

fn valid_project_version(value: &str) -> bool {
    let (core, pre) = value
        .split_once('-')
        .map_or((value, None), |(core, pre)| (core, Some(pre)));
    let parts: Vec<_> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
        && pre.is_none_or(|pre| {
            !pre.is_empty()
                && pre
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
        })
}

#[cfg(test)]
mod tests {
    use super::{BaseUpdate, valid_project_version};
    #[test]
    fn workshop_metadata_version_matches_original_input_contract() {
        for v in ["1.0.0", "12.4.2-beta.1", "01.0.0", "1.2.3-test_1"] {
            assert!(valid_project_version(v), "{v}");
        }
        for v in ["1.0", "1.0.0+build", "1.0.0-", " 1.0.0", "v1.2.3"] {
            assert!(!valid_project_version(v), "{v}");
        }
    }
    #[test]
    fn workshop_base_generation_rejects_late_and_other_project_results() {
        let mut state = BaseUpdate::default();
        let first = state.begin("a");
        let second = state.begin("a");
        assert!(!state.finish("a", first, "a"));
        assert!(state.finish("a", second, "a"));
        let next = state.begin("a");
        assert!(!state.finish("a", next, "b"));
        let next = state.begin("a");
        state.cancel();
        assert!(!state.finish("a", next, "a"));
    }
}
