//! Source selection and persistent library management have separate editor baselines.
use super::*;

impl TwilightDesktopApp {
    pub(super) fn guard_appearance_source_command(
        &mut self,
        event: &Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if std::mem::take(&mut self.appearance_domain.source_command_approved) {
            return false;
        }
        let workshop = self.in_advanced_workshop();
        if workshop && !self.persist_workshop_draft(cx) {
            return true;
        }
        let Ok(mut shared) = self.shared.lock() else {
            return true;
        };
        let dirty =
            !workshop && (shared.appearance_workspace.dirty || shared.draft_bar.read(cx).dirty());
        let deleting = matches!(event, Event::DeleteProfile(_));
        if !dirty && !deleting {
            return false;
        }
        let message = if let Event::DeleteProfile(id) = event {
            let name = self
                .appearance_domain
                .library
                .profiles
                .iter()
                .find(|p| p.id == *id)
                .map_or(id.as_str(), |p| p.name.as_str());
            format!(
                "删除主题“{name}”？此操作不能撤销。{}",
                if dirty {
                    "尚未应用的修改也将放弃。"
                } else {
                    ""
                }
            )
        } else {
            "放弃尚未应用的主题修改并继续？".into()
        };
        self.appearance_domain.pending_source_command = Some(Box::new(event.clone()));
        shared.appearance_workspace.pending_builtin_source = Some(match event {
            Event::SelectSource(key) => key.clone(),
            _ => "management".into(),
        });
        shared.appearance_workspace.source_prompt = message;
        shared.appearance_workspace.open_dropdown = None;
        cx.notify();
        true
    }

    pub(super) fn resolve_appearance_source_command(
        &mut self,
        discard: bool,
        cx: &mut Context<Self>,
    ) {
        let pending = self.appearance_domain.pending_source_command.take();
        if let Ok(mut shared) = self.shared.lock() {
            shared.appearance_workspace.pending_builtin_source = None;
            shared.appearance_workspace.source_prompt.clear();
        }
        if discard && let Some(event) = pending {
            self.discard_appearance_draft(cx);
            self.appearance_domain.source_command_approved = true;
            self.handle_appearance_domain_event(*event, cx);
        }
        cx.notify();
    }

    pub(super) fn select_appearance_source(&mut self, key: &str, cx: &mut Context<Self>) {
        if self
            .shared
            .lock()
            .is_ok_and(|s| s.appearance_workspace.selected_preset_id == key)
        {
            self.appearance_domain.source_command_approved = false;
            return;
        }
        if self.guard_appearance_source_command(&Event::SelectSource(key.into()), cx) {
            return;
        }
        self.appearance_domain.base_update.cancel();
        if let Ok(mut g) = self.shared.lock() {
            let ws = &mut g.appearance_workspace.workshop;
            ws.candidate = None;
            ws.checking_base = false;
            ws.invalid_meta.clear();
        }
        let adjust = self
            .shared
            .lock()
            .is_ok_and(|s| s.appearance_workspace.active_tab == AppearanceWorkspaceTab::Adjust);
        if adjust && !key.starts_with("workshop:") {
            if let Some(ThemeSelection::Builtin { id }) = try_parse_selection_from_key(key) {
                self.activate_adjust_builtin(id, cx);
                return;
            }
            let Some(selection) = try_parse_selection_from_key(key) else {
                return;
            };
            let Some(runtime) = self.runtime.clone() else {
                return;
            };
            let result = runtime.app().try_update_settings(|settings| {
                settings.active_theme = selection.clone();
                Ok(())
            });
            if let Err(error) = result {
                self.source_command_error(error.to_string(), cx);
                return;
            }
            self.appearance_domain.library.active_theme = selection;
            self.reload_confirmed_appearance_editor(cx);
            return;
        }
        if let Ok(mut shared) = self.shared.lock() {
            let model = &mut shared.appearance_workspace;
            apply_select_source(key, model, &self.appearance_domain);
            model.workshop_live_preview = false;
            if !key.starts_with("workshop:") {
                model.active_tab = AppearanceWorkspaceTab::Studio;
            }
            model.open_dropdown = None;
            model.dirty = false;
            model.can_undo = false;
            model.can_redo = false;
            self.appearance_domain.undo_stack.clear();
            self.appearance_domain.redo_stack.clear();
            recompute_contrast_and_summaries(model, &self.appearance_domain);
        }
        self.accept_appearance_baseline();
        // Selecting a saved project can enter the creator from Adjust. Refresh
        // the shell's dock and invalidate its cached page for the new editor.
        self.sync_shell_chrome(cx);
        self.shell.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(super) fn reload_confirmed_appearance_editor(&mut self, cx: &mut Context<Self>) {
        let session = self.appearance_domain.session_active;
        let tone = self.shared.lock().ok().map(|s| s.appearance_workspace.tone);
        self.appearance_domain.session_active = false;
        self.hydrate_appearance_from_runtime(cx);
        self.appearance_domain.session_active = session;
        self.appearance_domain.undo_stack.clear();
        self.appearance_domain.redo_stack.clear();
        if let Ok(mut shared) = self.shared.lock() {
            let model = &mut shared.appearance_workspace;
            if let Some(tone) = tone {
                model.tone = tone;
            }
            model.dirty = false;
            model.can_undo = false;
            model.can_redo = false;
            model.open_dropdown = None;
            shared.draft_bar.update(cx, |bar, cx| {
                bar.reload();
                cx.notify();
            });
            shared.bar_preview = shared.draft_bar.read(cx).value.clone();
        }
        self.accept_appearance_baseline();
        self.refresh_settings_projection();
        cx.notify();
    }

    pub(super) fn create_managed_appearance(&mut self, name: String, cx: &mut Context<Self>) {
        if self.guard_appearance_source_command(&Event::CreateProfile(name.clone()), cx) {
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let mut candidate = self.appearance_domain.library.clone();
        let mut model = AppearanceWorkspaceModel::default();
        load_profile_into_workspace(
            get_built_in_theme_preset(twilight_theme::TWILIGHT_DEFAULT_THEME_ID),
            &mut model,
        );
        let stem = if name.trim().is_empty() {
            "新主题"
        } else {
            name.trim()
        };
        let mut name = stem.to_string();
        let mut number = 2;
        while candidate
            .profiles
            .iter()
            .any(|profile| profile.name == name)
        {
            name = format!("{stem} {number}");
            number += 1;
        }
        let profile = build_editable_profile_from_model(&model, None, Some(name));
        candidate.active_theme = ThemeSelection::User {
            id: profile.id.clone(),
        };
        candidate.profiles.push(profile);
        let selection = candidate.active_theme.clone();
        let result = persistence::persist_candidate(
            &runtime.app().paths().data_dir,
            &candidate,
            None,
            || {
                runtime
                    .app()
                    .try_update_settings(|settings| {
                        settings.active_theme = selection;
                        Ok(())
                    })
                    .map(|_| ())
                    .map_err(Into::into)
            },
        );
        if let Err(error) = result {
            self.source_command_error(error.to_string(), cx);
            return;
        }
        self.appearance_domain.library = candidate;
        self.reload_confirmed_appearance_editor(cx);
        if let Ok(mut shared) = self.shared.lock() {
            let model = &mut shared.appearance_workspace;
            model.active_tab = AppearanceWorkspaceTab::Studio;
            model.active_part = AppearancePartId::AppearanceTheme;
            model.source_notice = "新主题已保存并应用".into();
        }
    }

    pub(super) fn delete_managed_appearance(&mut self, id: String, cx: &mut Context<Self>) {
        if twilight_theme::is_built_in_theme_preset_id(&id)
            || !self
                .appearance_domain
                .library
                .profiles
                .iter()
                .any(|p| p.id == id)
        {
            return;
        }
        if self.guard_appearance_source_command(&Event::DeleteProfile(id.clone()), cx) {
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let mut candidate = self.appearance_domain.library.clone();
        candidate.profiles.retain(|profile| profile.id != id);
        candidate.profile_history.shift_remove(&id);
        if matches!(&candidate.active_theme,ThemeSelection::User{id:active} if *active==id) {
            candidate.active_theme = ThemeSelection::Builtin {
                id: BuiltInThemePresetId::TwilightEchoDefault,
            };
        }
        let selection = candidate.active_theme.clone();
        let result = persistence::persist_candidate(
            &runtime.app().paths().data_dir,
            &candidate,
            None,
            || {
                runtime
                    .app()
                    .try_update_settings(|settings| {
                        settings.active_theme = selection;
                        Ok(())
                    })
                    .map(|_| ())
                    .map_err(Into::into)
            },
        );
        if let Err(error) = result {
            self.source_command_error(error.to_string(), cx);
            return;
        }
        self.appearance_domain.library = candidate;
        self.reload_confirmed_appearance_editor(cx);
        if let Ok(mut shared) = self.shared.lock() {
            shared.appearance_workspace.source_notice = "主题已删除".into();
        }
    }

    fn source_command_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.appearance_workspace.source_error = error;
        }
        cx.notify();
    }
}
