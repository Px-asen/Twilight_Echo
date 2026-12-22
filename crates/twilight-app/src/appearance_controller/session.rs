//! One draft session, isolated from the theme applied to other windows.
use super::*;

#[derive(Clone)]
pub(crate) enum AppearanceContinuation {
    Tool(Option<TitleBarTool>),
    RhinePanel(Option<super::super::rhine_console::Panel>),
    RhineExit,
    Playing(bool),
    Page { id: String, load_root: bool },
    SidebarPage(String),
    HistoryForward,
}

impl AppearanceContinuation {
    fn resume(self, app: &mut TwilightDesktopApp, cx: &mut Context<TwilightDesktopApp>) {
        match self {
            Self::Tool(tool) => app.set_active_tool(tool, cx),
            Self::RhinePanel(panel) => app.open_rhine_console(panel, cx),
            Self::RhineExit => app.request_rhine_exit(cx),
            Self::Playing(open) => app.set_playing_page_open(open, cx),
            Self::Page { id, load_root } => app.navigate_page_root(&id, load_root, cx),
            Self::SidebarPage(id) => {
                app.history_back.clear();
                app.history_forward.clear();
                app.navigate_to_page(&id, cx);
            }
            Self::HistoryForward => {
                if let Some(next) = app.history_forward.pop() {
                    let current = app.current_history_entry(cx);
                    app.history_back.push(current);
                    app.visit_history(next, true, cx);
                }
            }
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recovery {
    schema_version: u32,
    // Keep nested serde visitors small on the Windows UI thread's 1 MiB stack.
    // Box is wire-transparent; recovery files from earlier builds remain readable.
    draft: Box<AppearanceSnapshot>,
    saved_draft: Box<AppearanceSnapshot>,
    #[serde(default)]
    bar: Option<(bar_preferences::EditorValue, bar_preferences::EditorValue)>,
    #[serde(default)]
    workshop_candidate: Option<twilight_theme::WorkshopBase>,
    #[serde(default)]
    workshop_invalid_meta: std::collections::BTreeMap<String, String>,
}

fn recovery_path(rt: &TwilightRuntime) -> PathBuf {
    rt.app().paths().data_dir.join("appearance-recovery.json")
}

impl TwilightDesktopApp {
    pub(crate) fn begin_appearance_session(&mut self, cx: &mut Context<Self>) {
        if self.appearance_domain.session_active {
            return;
        }
        self.appearance_domain.session_active = true;
        self.appearance_domain.pending_leave = None;
        let recovery = self.runtime.as_ref().and_then(|rt| {
            load_json_file_with_backup::<Recovery, _>(
                &recovery_path(rt),
                JsonFileOptions {
                    label: "appearance-recovery",
                    max_bytes: MAX_WORKSHOP_PROJECT_BYTES,
                },
                |r| r.schema_version == 1,
            )
            .ok()
            .and_then(|r| match r {
                JsonFileLoadResult::Loaded(r) | JsonFileLoadResult::Recovered { value: r, .. } => {
                    Some(r)
                }
                _ => None,
            })
        });
        if let Ok(mut g) = self.shared.lock() {
            let m = &mut g.appearance_workspace;
            self.appearance_domain.baseline = Some(DomainState::capture_snapshot(m));
            m.pending_leave = false;
            m.workshop_live_preview = false;
            if let Some(recovery) = recovery {
                DomainState::apply_snapshot(&recovery.draft, m);
                m.workshop.candidate = recovery.workshop_candidate;
                m.workshop.invalid_meta = recovery.workshop_invalid_meta;
                m.workshop.recompute_diagnostics();
                m.tone = recovery.draft.tone;
                self.appearance_domain.baseline = Some(*recovery.saved_draft);
                m.dirty = true;
                m.source_notice = "已恢复尚未应用的主题草稿".into();
                recompute_contrast_and_summaries(m, &self.appearance_domain);
                if let Some((base, value)) = recovery.bar {
                    g.draft_bar.update(cx, |bar, cx| {
                        bar.base = base;
                        bar.value = value;
                        cx.notify();
                    });
                    g.bar_preview = g.draft_bar.read(cx).value.clone();
                }
            }
        }
        cx.notify();
    }

    /// Returns false while the user decides whether to abandon an edited draft.
    pub(crate) fn request_appearance_leave(
        &mut self,
        next: Option<TitleBarTool>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.request_appearance_transition(AppearanceContinuation::Tool(next), cx)
    }

    pub(crate) fn request_appearance_transition(
        &mut self,
        next: AppearanceContinuation,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.appearance_domain.session_active
            || matches!(
                next,
                AppearanceContinuation::Tool(Some(TitleBarTool::Appearance))
                    | AppearanceContinuation::Playing(false)
            )
        {
            return true;
        }
        if self.in_advanced_workshop() {
            // The screenshot tour has only a seeded, in-memory project and no store.
            if !self.is_tour_mode && !self.persist_workshop_draft(cx) {
                self.reveal_appearance_workshop(cx);
                return false;
            }
            self.end_appearance_session(cx);
            return true;
        }
        let dirty = self.shared.lock().is_ok_and(|g| {
            g.appearance_workspace.dirty || g.draft_bar.read(cx).dirty()
        });
        if dirty {
            self.appearance_domain.pending_leave = Some(next);
            self.reveal_appearance_workshop(cx);
            return false;
        }
        self.end_appearance_session(cx);
        true
    }

    // The workshop owns the draft prompt and save errors. Neither the Nova editor
    // nor full-window preview renders it, including after a draft is restored.
    fn reveal_appearance_workshop(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut g) = self.shared.lock() {
            g.appearance_classic = true;
            g.appearance_workspace.pending_leave = self.appearance_domain.pending_leave.is_some();
            g.appearance_workspace.full_window_preview = false;
            g.appearance_workspace.open_dropdown = None;
        }
        self.sync_shell_chrome(cx);
        cx.notify();
    }

    pub(super) fn save_appearance_recovery(&self, cx: &App) {
        if !self.appearance_domain.session_active {
            return;
        }
        let (Some(rt), Some(saved_draft)) = (&self.runtime, &self.appearance_domain.baseline)
        else {
            return;
        };
        let Ok(g) = self.shared.lock() else {
            return;
        };
        if !g.appearance_workspace.dirty
            && g.appearance_workspace.workshop.candidate.is_none()
            && g.appearance_workspace.workshop.invalid_meta.is_empty()
        {
            drop(g);
            self.clear_appearance_recovery();
            return;
        }
        let recovery = Recovery {
            schema_version: 1,
            draft: Box::new(DomainState::capture_snapshot(&g.appearance_workspace)),
            saved_draft: Box::new(saved_draft.clone()),
            workshop_candidate: g.appearance_workspace.workshop.candidate.clone(),
            workshop_invalid_meta: g.appearance_workspace.workshop.invalid_meta.clone(),
            bar: Some((
                g.draft_bar.read(cx).base.clone(),
                g.draft_bar.read(cx).value.clone(),
            )),
        };
        if let Err(error) = write_json_value_atomic(
            &recovery_path(rt),
            &recovery,
            JsonFileOptions {
                label: "appearance-recovery",
                max_bytes: MAX_WORKSHOP_PROJECT_BYTES,
            },
            |r| r.schema_version == 1,
        ) {
            warn!("appearance recovery could not be saved: {error}");
        }
    }

    pub(super) fn clear_appearance_recovery(&self) {
        if let Some(rt) = &self.runtime {
            let path = recovery_path(rt);
            for path in [path.clone(), path.with_extension("json.bak")] {
                if let Err(error) = std::fs::remove_file(path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    warn!("appearance recovery could not be cleared: {error}");
                }
            }
        }
    }

    pub(super) fn accept_appearance_baseline(&mut self) {
        if let Ok(g) = self.shared.lock() {
            self.appearance_domain.baseline =
                Some(DomainState::capture_snapshot(&g.appearance_workspace));
        }
        self.clear_appearance_recovery();
    }

    fn end_appearance_session(&mut self, cx: &mut Context<Self>) {
        self.appearance_domain.base_update.cancel();
        self.appearance_domain.session_active = false;
        self.appearance_domain.pending_leave = None;
        self.appearance_domain.baseline = None;
        self.appearance_domain.undo_stack.clear();
        self.appearance_domain.redo_stack.clear();
        self.appearance_domain.pending_source_command = None;
        self.appearance_domain.source_command_approved = false;
        self.clear_appearance_recovery();
        // Restore the confirmed application preference, including its scheduled tone.
        self.hydrate_appearance_from_runtime(cx);
        if let Ok(mut shared) = self.shared.lock() {
            let m = &mut shared.appearance_workspace;
            // A saved but uninstalled Workshop project is not an unsaved Studio draft.
            if m.active_tab == AppearanceWorkspaceTab::Workshop {
                m.active_tab = AppearanceWorkspaceTab::Adjust;
            }
            m.dirty = false;
            m.can_undo = false;
            m.can_redo = false;
            m.pending_leave = false;
            m.workshop_tool = None;
            m.workshop_live_preview = false;
            m.workshop.candidate = None;
            m.workshop.checking_base = false;
            m.workshop.invalid_meta.clear();
            m.workshop_delete = None;
            m.pending_builtin_source = None;
            m.source_prompt.clear();
            m.source_error.clear();
            m.open_dropdown = None;
        }
    }

    pub(super) fn resolve_appearance_leave(&mut self, discard: bool, cx: &mut Context<Self>) {
        let Some(target) = self.appearance_domain.pending_leave.take() else {
            return;
        };
        if let Ok(mut g) = self.shared.lock() {
            g.appearance_workspace.pending_leave = false;
        }
        if !discard {
            self.sync_shell_chrome(cx);
            cx.notify();
            return;
        }
        self.discard_appearance_draft(cx);
        self.end_appearance_session(cx);
        target.resume(self, cx);
    }

    pub(super) fn discard_appearance_draft(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut g) = self.shared.lock() {
            g.draft_bar.update(cx, |bar, cx| {
                bar.reload();
                cx.notify();
            });
            if let Some(saved) = &self.appearance_domain.baseline {
                let tone = g.appearance_workspace.tone;
                DomainState::apply_snapshot(saved, &mut g.appearance_workspace);
                g.appearance_workspace.tone = tone;
            }
            self.appearance_domain.undo_stack.clear();
            self.appearance_domain.redo_stack.clear();
            let m = &mut g.appearance_workspace;
            m.dirty = false;
            m.pending_builtin_source = None;
            m.source_prompt.clear();
            m.can_undo = false;
            m.can_redo = false;
            m.source_error.clear();
            m.source_notice = "已放弃未保存的主题修改".into();
        }
        self.clear_appearance_recovery();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complex_recovery_rewrites_and_reloads_with_windows_ui_stack_budget() {
        let mut model = AppearanceWorkspaceModel::default();
        apply_select_source(
            "preset:builtin:obsidian-glass",
            &mut model,
            &DomainState::default(),
        );
        model
            .studio_light_overrides
            .insert("color.primary.500".into(), "#7341a9".into());
        model
            .studio_dark_overrides
            .insert("color.primary.500".into(), "#e4bbfa".into());
        model.workshop.project =
            custom_snapshot::capture(&model, "recovery-complex", None, |_| unreachable!()).unwrap();
        model.workshop.project.editor =
            twilight_theme::create_workshop_template("template", "minimal")
                .unwrap()
                .base
                .editor;
        let baseline = DomainState::capture_snapshot(&model);
        model.font_family = "inter".into();
        let recovery = Recovery {
            schema_version: 1,
            draft: Box::new(DomainState::capture_snapshot(&model)),
            saved_draft: Box::new(baseline),
            bar: None,
            workshop_candidate: None,
            workshop_invalid_meta: Default::default(),
        };
        let expected = serde_json::to_value(&recovery).unwrap();
        // Windows' real UI-thread stack reserve, deliberately below Rust tests' default.
        std::thread::Builder::new()
            .name("appearance-recovery-ui-budget".into())
            .stack_size(1024 * 1024)
            .spawn(move || {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("appearance-recovery.json");
                let options = JsonFileOptions {
                    label: "appearance-recovery",
                    max_bytes: MAX_WORKSHOP_PROJECT_BYTES,
                };
                let json = serde_json::to_vec(&expected).unwrap();
                let recovered: Recovery = serde_json::from_slice(&json).unwrap();
                assert_eq!(serde_json::to_value(&recovered).unwrap(), expected);
                write_json_value_atomic(&path, &recovered, options, |r| r.schema_version == 1)
                    .unwrap();
                // Replacing an existing file validates the previous saved snapshot too.
                write_json_value_atomic(&path, &recovered, options, |r| r.schema_version == 1)
                    .unwrap();
                let loaded = load_json_file_with_backup::<Recovery, _>(&path, options, |r| {
                    r.schema_version == 1
                })
                .unwrap();
                let JsonFileLoadResult::Loaded(loaded) = loaded else {
                    panic!("saved recovery not loaded")
                };
                assert_eq!(serde_json::to_value(loaded).unwrap(), expected);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
