//! Secondary GPUI window hosting [`AudioWorkspaceView`] in detached mode
//! (`twilight-dsp-editor`), sharing [`RenderSharedState::dsp_workspace`] and
//! [`SharedEventQueue`] with [`TwilightDesktopApp`] for zero-drift bidirectional sync.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// Test-only GPUI global marker allowing automated tests to exercise real `cx.open_window`
/// lifecycle and sync without showing or activating OS windows on the user's desktop.
#[derive(Default)]
pub(crate) struct HiddenDetachedDspWindow;

impl gpui::Global for HiddenDetachedDspWindow {}

/// Root GPUI view mounted inside the detached `"DSP · Twilight Echo"` window.
pub(crate) struct DetachedDspWindow {
    shared: Arc<Mutex<RenderSharedState>>,
    event_queue: SharedEventQueue,
    focus_handle: gpui::FocusHandle,
    alive: Arc<AtomicBool>,
    teardown: Arc<AtomicBool>,
}

impl DetachedDspWindow {
    pub(crate) fn new(
        main_app: gpui::Entity<TwilightDesktopApp>,
        shared: Arc<Mutex<RenderSharedState>>,
        event_queue: SharedEventQueue,
        alive: Arc<AtomicBool>,
        teardown: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        alive.store(true, Ordering::Release);
        let focus_handle = cx.focus_handle();
        if cx.try_global::<HiddenDetachedDspWindow>().is_none() {
            window.focus(&focus_handle, cx);
        }

        // Reactive sync: repaint whenever TwilightDesktopApp notifies (50ms tick or user/engine mutation).
        cx.observe(&main_app, |this, _, cx| {
            if !this.teardown.load(Ordering::Acquire) {
                cx.notify();
            }
        })
        .detach();

        // Leak-free teardown: automatically close if TwilightDesktopApp is dropped (Afterglow/quit/unload).
        let alive_rel = alive.clone();
        let teardown_rel = teardown.clone();
        window
            .observe_release(&main_app, cx, move |_, win, _| {
                alive_rel.store(false, Ordering::Release);
                teardown_rel.store(true, Ordering::Release);
                win.remove_window();
            })
            .detach();

        Self {
            shared,
            event_queue,
            focus_handle,
            alive,
            teardown,
        }
    }

    #[cfg(test)]
    pub(crate) fn focus_root(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
    }

    fn handle_key_down(
        &mut self,
        ev: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ev.is_held || twilight_ui::settings_text_input::is_editing(window, cx) {
            return;
        }
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        if !ctrl || ev.keystroke.modifiers.alt {
            return;
        }
        let shift = ev.keystroke.modifiers.shift;
        let key = ev.keystroke.key.as_str();
        if key.eq_ignore_ascii_case("s") && !shift {
            push_event(&self.event_queue, AppEvent::DspApply);
            cx.stop_propagation();
        } else if key.eq_ignore_ascii_case("z") && !shift {
            send_domain(&self.event_queue, Event::Undo);
            cx.stop_propagation();
        } else if (key.eq_ignore_ascii_case("z") && shift)
            || (key.eq_ignore_ascii_case("y") && !shift)
        {
            send_domain(&self.event_queue, Event::Redo);
            cx.stop_propagation();
        }
    }
}

impl Drop for DetachedDspWindow {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

impl gpui::Render for DetachedDspWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self
            .shared
            .lock()
            .map(|g| g.dsp_workspace.clone())
            .unwrap_or_default();
        let actions = build_dsp_actions(self.event_queue.clone());

        let (font_family, bg) =
            if let Some(theme) = twilight_ui::theme_cx::ActiveThemeState::try_global(cx) {
                let p = &theme.palette;
                let bg = if p.app_bg.l < 0.5 {
                    twilight_ui::hsla_from_rgb_u8(16, 18, 22, 1.0)
                } else {
                    p.app_bg
                };
                (p.font_family.clone(), bg)
            } else {
                (
                    "MiSans".into(),
                    twilight_windows::auxiliary::dsp_editor::detached_dsp_fallback_bg(),
                )
            };

        div()
            .id("detached-dsp-window-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(bg)
            .font(gpui::Font {
                family: font_family,
                fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                    "MiSans".into(),
                    "Microsoft YaHei UI".into(),
                ])),
                ..Default::default()
            })
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                AudioWorkspaceView::new("dsp-workspace-detached", model)
                    .detached_host(true)
                    .actions(actions)
                    .size_full(),
            )
    }
}
