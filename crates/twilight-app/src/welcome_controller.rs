//! Owns the welcome screen: decides when it shows, previews the interface being chosen behind
//! the glass, and saves the choice.
use super::*;
use gpui::{Focusable as _, Subscription};
use twilight_core::{FrontendEdition, WELCOME_REVISION};
use twilight_pages::welcome::{Edition, WelcomeEvent, WelcomeReason, WelcomeView};

#[derive(Default)]
pub(super) struct State {
    view: Option<Entity<WelcomeView>>,
    /// The interface shown while choosing, before it is saved.
    preview: Option<Edition>,
    /// A fresh install continues into the setup wizard once a choice is made.
    then_onboarding: bool,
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

/// `TWILIGHT_GPUI_WELCOME=1` always shows the welcome, `0` never does.
fn forced() -> Option<bool> {
    match std::env::var("TWILIGHT_GPUI_WELCOME").ok()?.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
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
        let show = forced().unwrap_or(due && !cfg!(feature = "visual-tests"));
        if !show {
            return false;
        }
        let reason = if first_run { WelcomeReason::FirstRun } else { WelcomeReason::Upgrade };
        self.open_welcome(reason, window, cx);
        self.welcome.then_onboarding = first_run;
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
        let view = cx.new(|cx| WelcomeView::new(reason, current, cx));
        self.welcome.events = Some(cx.subscribe_in(&view, window, |app, _, event, window, cx| {
            app.welcome_event(*event, window, cx)
        }));
        self.welcome.preview = Some(view.read(cx).selected());
        self.welcome.then_onboarding = false;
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

    fn welcome_event(&mut self, event: WelcomeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            WelcomeEvent::Preview(choice) => {
                self.welcome.preview = Some(choice);
                self.sync_frontend_edition(cx);
            }
            WelcomeEvent::Confirm(choice) => {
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
                // Open the wizard now so it is already there as the glass clears.
                if std::mem::take(&mut self.welcome.then_onboarding) {
                    self.open_onboarding(cx);
                }
            }
            WelcomeEvent::Finished => {
                let Some(view) = self.welcome.view.take() else {
                    return;
                };
                let held_focus = view.read(cx).focus_handle(cx).contains_focused(window, cx);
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
            cx.refresh_windows();
        }
    }
}
