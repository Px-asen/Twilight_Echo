//! Owns the welcome screen: decides when it shows, previews the interface being chosen behind
//! the glass, saves the choice, and carries the setup chapters that follow it.
use super::*;
use gpui::{Focusable as _, Subscription};
use twilight_core::{FrontendEdition, WELCOME_REVISION};
use twilight_pages::welcome::{Edition, WelcomeEvent, WelcomeReason, WelcomeView};

#[derive(Default)]
pub(super) struct State {
    view: Option<Entity<WelcomeView>>,
    /// The interface shown while choosing, before it is saved.
    preview: Option<Edition>,
    /// Whether the welcome on screen carries the setup chapters.
    setup: bool,
    events: Option<Subscription>,
}

fn edition(stored: FrontendEdition) -> Edition {
    match stored {
        FrontendEdition::Nova => Edition::Nova,
        FrontendEdition::Classic => Edition::Classic,
    }
}

fn stored(edition: Edition) -> FrontendEdition {
    match edition {
        Edition::Nova => FrontendEdition::Nova,
        Edition::Classic => FrontendEdition::Classic,
    }
}

/// `TWILIGHT_GPUI_WELCOME=1` always shows the welcome, `0` never does, and `setup` shows it
/// with the setup chapters even on an install that finished setup long ago.
fn forced() -> Option<bool> {
    match std::env::var("TWILIGHT_GPUI_WELCOME").ok()?.trim() {
        "1" | "setup" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

fn forced_setup() -> bool {
    std::env::var("TWILIGHT_GPUI_WELCOME").is_ok_and(|v| v.trim() == "setup")
}

impl TwilightDesktopApp {
    /// Shows the welcome at launch when this is a fresh install or the first launch since the
    /// welcome last changed. Returns whether it is showing.
    pub(super) fn startup_welcome(&mut self, first_run: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(rt) = self.runtime.clone() else {
            return false;
        };
        let due = rt.app().settings().snapshot().welcome_revision < WELCOME_REVISION;
        // Visual probes build their own runtimes and expect the page they asked for.
        let show = forced().unwrap_or((due || first_run) && !cfg!(feature = "visual-tests"));
        if !show {
            return false;
        }
        let reason = if first_run {
            WelcomeReason::FirstRun
        } else if forced_setup() {
            WelcomeReason::Replay
        } else {
            WelcomeReason::Upgrade
        };
        self.open_welcome(reason, window, cx);
        true
    }

    pub(super) fn open_welcome(&mut self, reason: WelcomeReason, window: &mut Window, cx: &mut Context<Self>) {
        if self.welcome.view.as_ref().is_some_and(|v| !v.read(cx).is_leaving()) {
            return;
        }
        let current = self
            .runtime
            .as_ref()
            .map_or(Edition::Nova, |rt| edition(rt.app().settings().snapshot().frontend_edition));
        // A fresh install and a replay walk through setup after the interface; an upgrade only
        // asks about the interface.
        let setup = match reason {
            WelcomeReason::Upgrade => None,
            _ => self.new_wizard(cx),
        };
        if setup.is_some() {
            self.end_wizard_tone();
            self.dialogs_host.update(cx, |d, cx| {
                if d.model.active_dialog == Some(DialogKind::OnboardingWizard) {
                    d.model.active_dialog = None;
                }
                d.model.onboarding = None;
                cx.notify()
            });
        }
        self.welcome.setup = setup.is_some();
        let view = cx.new(|cx| WelcomeView::new(reason, current, setup, cx));
        self.welcome.events = Some(cx.subscribe_in(&view, window, |app, _, event, window, cx| {
            app.welcome_event(event.clone(), window, cx)
        }));
        self.welcome.preview = Some(view.read(cx).selected());
        self.welcome.view = Some(view);
        self.sync_frontend_edition(cx);
        self.focus_welcome(window, cx);
        cx.notify();
    }

    pub(super) fn focus_welcome(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = &self.welcome.view {
            view.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    pub(super) fn welcome_overlay(&self) -> Option<AnyElement> {
        self.welcome.view.clone().map(|v| v.into_any_element())
    }

    /// Whether the welcome covers the window.
    pub(super) fn welcome_active(&self) -> bool {
        self.welcome.view.is_some()
    }

    /// The welcome, when it is the one carrying setup.
    pub(super) fn welcome_setup(&self) -> Option<Entity<WelcomeView>> {
        self.welcome.view.clone().filter(|_| self.welcome.setup)
    }

    fn welcome_event(&mut self, event: WelcomeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            WelcomeEvent::Preview(choice) => {
                self.welcome.preview = Some(choice);
                self.sync_frontend_edition(cx);
            }
            WelcomeEvent::Choose(choice) => {
                if let Some(rt) = self.runtime.clone() {
                    let saved = rt.app().update_settings(|s| {
                        s.frontend_edition = stored(choice);
                        s.welcome_revision = WELCOME_REVISION;
                    });
                    match saved {
                        Ok(_) => self.refresh_settings_projection(),
                        Err(error) => self.report_error(format!("保存设置失败：{error}"), cx),
                    }
                }
                self.welcome.preview = Some(choice);
                self.sync_frontend_edition(cx);
            }
            WelcomeEvent::Setup(serial, action) => self.onboarding_action(serial, action, window, cx),
            WelcomeEvent::Finished => {
                let Some(view) = self.welcome.view.take() else {
                    return;
                };
                let held_focus = view.read(cx).focus_handle(cx).contains_focused(window, cx);
                if std::mem::take(&mut self.welcome.setup) {
                    self.end_wizard_tone();
                }
                self.welcome.events = None;
                self.welcome.preview = None;
                self.sync_frontend_edition(cx);
                if held_focus || window.focused(cx).is_none() {
                    window.focus(&self.focus_handle, cx);
                }
                cx.notify();
            }
        }
    }

    /// Publishes the interface in use: the one being previewed while choosing, otherwise the
    /// saved one.
    pub(crate) fn sync_frontend_edition(&mut self, cx: &mut Context<Self>) {
        let saved = self
            .runtime
            .as_ref()
            .map(|rt| rt.app().settings().snapshot().frontend_edition)
            .unwrap_or_default();
        self.apply_frontend_edition(saved, cx);
    }

    pub(crate) fn apply_frontend_edition(&mut self, saved: FrontendEdition, cx: &mut Context<Self>) {
        let classic = self.welcome.preview.map_or(saved == FrontendEdition::Classic, |e| e == Edition::Classic);
        if !cx.has_global::<twilight_ui::ClassicFrontend>() || twilight_ui::classic_frontend(cx) != classic {
            cx.set_global(twilight_ui::ClassicFrontend(classic));
            // The Nova look lives in the resolved tokens, so every edition switch
            // resolves again, not only the ones that move an installed workshop.
            if twilight_ui::ActiveThemeState::try_global(cx).is_some() {
                let theme = cx.global_mut::<twilight_ui::ActiveThemeState>();
                theme.recompute_for_edition(classic);
                theme.publish_nova_look();
            }
            cx.refresh_windows();
        }
    }
}
