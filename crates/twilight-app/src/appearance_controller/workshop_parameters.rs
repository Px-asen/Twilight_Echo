//! Workshop input checkpoints: source-compatible debounce and one snapshot per drag.
use super::*;

#[derive(Default)]
pub(super) struct ParameterHistory {
    pub(super) gesture: Option<AppearanceSnapshot>,
    continuous: bool,
    last_input: Option<std::time::Instant>,
}

impl ParameterHistory {
    pub(super) fn continuous(&mut self) {
        self.continuous = true;
    }
    pub(super) fn clear_input(&mut self) {
        self.continuous = false;
        self.last_input = None;
    }
    pub(super) fn checkpoint(&mut self) -> bool {
        let continuous = std::mem::take(&mut self.continuous);
        if self.gesture.is_some() {
            return false;
        }
        if continuous {
            let now = std::time::Instant::now();
            let checkpoint = self.last_input.is_none_or(|previous| {
                now.duration_since(previous) >= std::time::Duration::from_millis(300)
            });
            self.last_input = Some(now);
            checkpoint
        } else {
            self.last_input = None;
            true
        }
    }
}

impl TwilightDesktopApp {
    pub(super) fn clear_workshop_parameter_notice(&mut self, event: &Event) {
        // These are the source editor's run(async operation) entries. Autosave,
        // undo, simple edits and group resets retain the existing status text.
        if matches!(
            event,
            Event::SelectSource(_)
                | Event::WorkshopTemplate(_)
                | Event::WorkshopImport
                | Event::WorkshopExportTep
                | Event::WorkshopPickAsset(_)
                | Event::WorkshopPickImage(_, _)
                | Event::WorkshopBoundAssetPicked(_, _, _, _)
                | Event::WorkshopToggleLivePreview(_)
                | Event::WorkshopSaveNow
                | Event::WorkshopDuplicate
                | Event::WorkshopConfirmDelete(true)
                | Event::WorkshopRestoreApplied
                | Event::WorkshopApply
                | Event::WorkshopExportProject
                | Event::WorkshopUpdateBase
        ) && let Ok(mut g) = self.shared.lock()
        {
            g.appearance_workspace.workshop_notice.clear();
        }
    }

    pub(super) fn copy_workshop_parameter_project(
        &mut self,
        project: WorkshopProject,
        tone: ThemeTone,
        cx: &mut Context<Self>,
    ) {
        if self
            .shared
            .lock()
            .is_ok_and(|g| g.appearance_workspace.workshop.project.id == project.id)
        {
            self.mutate_appearance_with_undo(cx, |m, _| {
                m.workshop.project = project;
                m.workshop.recompute_diagnostics();
                m.workshop_notice = format!(
                    "已将当前分组从{}，可撤销",
                    if tone == ThemeTone::Dark {
                        "深色复制到浅色"
                    } else {
                        "浅色复制到深色"
                    }
                );
            });
        }
    }

    pub(super) fn workshop_parameter_gesture(&mut self, phase: &str, cx: &mut Context<Self>) {
        if phase == "begin" {
            if self.appearance_domain.parameter_history.gesture.is_none()
                && let Ok(g) = self.shared.lock()
                && g.appearance_workspace.active_tab == AppearanceWorkspaceTab::Workshop
            {
                self.appearance_domain.parameter_history.clear_input();
                self.appearance_domain.parameter_history.gesture =
                    Some(DomainState::capture_snapshot(&g.appearance_workspace));
                self.appearance_domain.workshop_save_generation = self
                    .appearance_domain
                    .workshop_save_generation
                    .wrapping_add(1);
            }
            return;
        }
        let Some(baseline) = self.appearance_domain.parameter_history.gesture.take() else {
            return;
        };
        self.appearance_domain.parameter_history.clear_input();
        if let Ok(mut g) = self.shared.lock() {
            let m = &mut g.appearance_workspace;
            if m.workshop.project.id != baseline.workshop_project.id {
                return;
            }
            if phase == "cancel" {
                let revision = m.workshop.project.revision;
                let updated_at = m.workshop.project.updated_at.clone();
                DomainState::apply_snapshot(&baseline, m);
                m.workshop.project.revision = revision;
                m.workshop.project.updated_at = updated_at;
            } else if !workshop_store::content_equal(
                &m.workshop.project,
                &baseline.workshop_project,
            ) {
                if self.appearance_domain.undo_stack.len() >= MAX_UNDO_HISTORY {
                    self.appearance_domain.undo_stack.remove(0);
                }
                self.appearance_domain.undo_stack.push(baseline);
                self.appearance_domain.redo_stack.clear();
            }
            m.can_undo = !self.appearance_domain.undo_stack.is_empty();
            m.can_redo = !self.appearance_domain.redo_stack.is_empty();
            m.dirty = self.appearance_domain.draft_differs(m);
            recompute_contrast_and_summaries(m, &self.appearance_domain);
        }
        self.schedule_workshop_save(cx);
        self.sync_active_theme_from_workspace(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parameter_history_debounces_continuous_input_and_resets_on_discrete_edits() {
        let mut history = ParameterHistory::default();
        history.continuous();
        assert!(history.checkpoint());
        history.continuous();
        assert!(!history.checkpoint());
        assert!(history.checkpoint());
        history.continuous();
        assert!(history.checkpoint());
        history.clear_input();
        history.continuous();
        assert!(history.checkpoint());
    }
}
