//! Explicit draft resolution for the preview window; application preferences stay confirmed.
use super::*;

impl TwilightDesktopApp {
    /// Call before the main shell renders. This override belongs only to the
    /// Appearance editor's window; companion windows keep the confirmed theme.
    pub(crate) fn sync_appearance_window_theme(&mut self, window: &Window, cx: &mut Context<Self>) {
        let model = self.shared.lock().ok().and_then(|shared| {
            let workspace = &shared.appearance_workspace;
            (self.appearance_domain.session_active
                && shared.active_tool == Some(TitleBarTool::Appearance)
                && !shared.nova_studio_shown()
                && (workspace.active_tab != AppearanceWorkspaceTab::Workshop || workspace.workshop_live_preview))
            .then(|| workspace.clone())
        });
        let Some(model) = model else {
            if self.appearance_domain.preview_cache.take().is_some() {
                ActiveThemeState::remove_window_theme(window.window_handle().window_id(), cx);
                self.shell
                    .update(cx, |shell, _| shell.theme_override = None);
            }
            return;
        };
        let snapshot = DomainState::capture_snapshot(&model);
        if self
            .appearance_domain
            .preview_cache
            .as_ref()
            .is_some_and(|cached| cached.0 == snapshot)
        {
            return;
        }
        let confirmed = ActiveThemeState::try_global(cx)
            .cloned()
            .unwrap_or_default();
        let theme = preview_theme(&model, &confirmed);
        ActiveThemeState::set_window_theme(window.window_handle().window_id(), theme.clone(), cx);
        self.shell
            .update(cx, |shell, _| shell.theme_override = Some(theme.clone()));
        self.appearance_domain.preview_cache = Some(Box::new((snapshot, theme)));
    }
}

pub(super) fn preview_theme(
    model: &AppearanceWorkspaceModel,
    confirmed: &ActiveThemeState,
) -> ActiveThemeState {
    let mut theme = confirmed.clone();
    theme.clear_workshop();
    let workshop_trial =
        model.active_tab == AppearanceWorkspaceTab::Workshop && model.workshop_live_preview;
    // A trial layers CSS over the confirmed page. Installing the project is the
    // separate operation which changes its theme selection and preset layout.
    let source = if workshop_trial {
        confirmed.selection.clone()
    } else {
        parse_selection_from_key(&model.selected_preset_id)
    };
    let profile_id = model
        .selected_profile
        .as_ref()
        .map(|p| p.id.as_str())
        .unwrap_or("_staging");
    let mut profile = build_editable_profile_from_model(model, Some(profile_id), None);
    if let ThemeSelection::Builtin { id } = source {
        profile.source = Some(ThemeProfileSource {
            kind: "builtin-preset".into(),
            preset_id: id,
        });
    }
    theme.selection = source;
    theme.user_profile = if workshop_trial {
        confirmed.user_profile.clone()
    } else {
        Some(profile)
    };
    theme.mode = if model.tone == ThemeTone::Dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    theme.timed_tone_override = None;
    theme.surface_material = model.surface_material;
    theme.liquid_glass = model.draft.liquid_glass;
    theme.appearance_layers = model.layers.clone();
    theme.card_appearance = model.card_appearance.clone();
    theme.app_background = model.draft.app_background.clone();
    theme.font_family = model.font_family.clone();
    theme.font_rendering = model.font_rendering;
    theme.ui_density = UiDensityMode::from_str_lossy(&model.ui_density);
    theme.theme_window_inheritance = model.studio_window_inheritance;
    theme.now_playing_background = model.now_playing_background.clone();
    theme.now_playing_fluid_speed = model.now_playing_fluid_speed;
    theme.now_playing_audio_reactive = model.now_playing_audio_reactive;
    if model.active_tab == AppearanceWorkspaceTab::Workshop
        || model.selected_preset_id.starts_with("workshop:")
    {
        theme.workshop_runtime = model.workshop.preview_runtime.as_deref().cloned();
    }
    theme.recompute();
    theme
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn workshop_trial_preserves_confirmed_aurora_selection() {
        let mut confirmed = ActiveThemeState::default();
        confirmed.selection = ThemeSelection::Builtin {
            id: BuiltInThemePresetId::AuroraReference,
        };
        confirmed.recompute();
        let mut model = AppearanceWorkspaceModel::default();
        model.active_tab = AppearanceWorkspaceTab::Workshop;
        model.selected_preset_id = "workshop:archive-trial".into();
        model.workshop_live_preview = true;
        let trial = preview_theme(&model, &confirmed);
        assert_eq!(trial.selection, confirmed.selection);
        assert_eq!(trial.user_profile, confirmed.user_profile);
        assert!(confirmed.workshop_runtime.is_none());
        model.workshop_live_preview = false;
        assert_eq!(
            preview_theme(&model, &confirmed).selection,
            ThemeSelection::default()
        );
    }
}
