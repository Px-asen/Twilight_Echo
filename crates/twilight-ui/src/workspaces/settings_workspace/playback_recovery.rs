use super::super::WorkspacePalette;
use super::{SettingsPageView, helpers::SectionColors, types::PlaybackSettingsCommand as C};
use crate::icons::prime_icon;
use gpui::{App, FontWeight, Window, div, prelude::*, px, rgb};
impl SettingsPageView {
    pub(super) fn diagnostics_toast(&self) -> Option<gpui::Div> {
        // Delegated to the global floating `AppNoticeHost` via `GlobalNoticeBus`.
        None
    }

    pub(super) fn playback_recovery(
        &self,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let m = &self.model.playback.recovery;
        let locale = crate::ActiveLocaleState::current(cx);
        let emitted_rev = window.use_keyed_state("diagnostics-toast-rev", cx, |_, _| 0u64);
        let prev_rev = *emitted_rev.read(cx);
        if m.export_revision != prev_rev
            && (!m.export_path.is_empty() || !m.export_error.is_empty())
        {
            emitted_rev.update(cx, |slot, _| *slot = m.export_revision);
            use crate::overlays::{GlobalNoticeBus, GlobalNoticeRequest, ToastKind};
            let req = if m.export_error.is_empty() {
                let path = std::path::PathBuf::from(&m.export_path);
                let title = m
                    .copy
                    .get("diagnostics.export.savedNotice")
                    .cloned()
                    .unwrap_or_else(|| {
                        crate::l(locale, "已导出音频诊断信息", "Audio diagnostics exported")
                            .to_string()
                    });
                let action_label = m
                    .copy
                    .get("action.openFolder")
                    .cloned()
                    .unwrap_or_else(|| {
                        crate::l(locale, "打开文件夹", "Open folder").to_string()
                    });
                GlobalNoticeRequest::new(ToastKind::Success, m.export_path.clone())
                    .title(title)
                    .dedupe_key(format!("audio-diagnostics-{}", m.export_revision))
                    .duration_ms(12_000)
                    .action(action_label, move |_, cx| cx.reveal_path(&path))
            } else {
                GlobalNoticeRequest::new(ToastKind::Error, m.export_error.clone())
                    .dedupe_key(format!("audio-diagnostics-{}", m.export_revision))
            };
            GlobalNoticeBus::dispatch(cx, req);
        }
        let t = |key: &str| m.copy.get(key).cloned().unwrap_or_else(|| key.into());
        let busy = m.busy || self.model.playback.pending;
        let narrow = window.viewport_size().width <= px(680.);
        let mut button = |id: &'static str, label: String, command: C, icon: &'static str| {
            let cb = self.actions.on_playback.clone();
            let disabled = busy || (!matches!(command, C::ExportAudioDiagnostics) && !m.available);
            let focus = window
                .use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true))
                .read(cx)
                .clone();
            let is_focused = focus.is_focused(window);
            let hover = pal.hover_bg;
            let restart = matches!(command, C::RestartAudio);
            let color = if restart {
                if sc.dark {
                    pal.primary.blend(gpui::Hsla::white().opacity(0.38))
                } else {
                    pal.primary
                }
            } else {
                sc.ink.into()
            };
            let active = m.busy
                && ((restart && m.kind == "engine")
                    || (matches!(command, C::RestartWindowsAudio) && m.kind == "windows-services"));
            let mut btn = div()
                .on_children_prepainted(move |bounds, _, cx| {
                    crate::audit::record(id.into(), bounds, cx)
                })
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .rounded_full()
                .min_h(px(34.))
                .px(px(14.))
                .bg(if restart {
                    gpui::Hsla::from(sc.card_bg)
                } else {
                    if sc.dark {
                        sc.card_bg
                            .blend(gpui::Rgba::from(gpui::Hsla::white().opacity(0.067)))
                            .into()
                    } else {
                        sc.inner_bg.into()
                    }
                })
                .text_color(color)
                .text_size(px(if matches!(command, C::ExportAudioDiagnostics) {
                    13.
                } else {
                    14.
                }))
                .font_weight(FontWeight::NORMAL)
                .when(!restart, |v| v.border_1().border_color(sc.border_c))
                .when(is_focused, |v| v.border_1().border_color(pal.primary))
                .child(prime_icon(
                    if active { "spinner" } else { icon },
                    px(13.),
                    color,
                ))
                .child(label);
            if disabled {
                btn = btn.opacity(0.5);
            } else {
                let kcb = cb.clone();
                let key_command = command.clone();
                btn = btn
                    .track_focus(&focus)
                    .cursor_pointer()
                    .hover(move |v| v.bg(hover))
                    .on_click(move |_, w, cx| {
                        if let Some(cb) = &cb {
                            cb(command.clone(), w, cx)
                        }
                    })
                    .on_key_down(move |ev, w, cx| {
                        if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                            if let Some(cb) = &kcb {
                                cb(key_command.clone(), w, cx);
                            }
                            cx.stop_propagation();
                        }
                    });
            }
            btn
        };
        let row = |title: String, description: String, control: gpui::AnyElement| {
            div()
                .w_full()
                .px(px(16.))
                .py(px(14.))
                .flex()
                .gap(px(20.))
                .when(narrow, |v| v.flex_col().items_start())
                .when(!narrow, |v| v.items_center())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(15.))
                                .line_height(px(21.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(20.4))
                                .text_color(sc.muted)
                                .child(description),
                        ),
                )
                .child(div().flex_shrink_0().child(control))
        };
        let mut body = div()
            .mt(px(24.))
            .text_color(sc.ink)
            .child(
                div()
                    .mb(px(8.))
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("title")),
            )
            .child(
                div()
                    .mb(px(12.))
                    .text_size(px(13.))
                    .line_height(px(21.45))
                    .text_color(sc.muted)
                    .child(t("guide")),
            )
            .child(
                self.target(
                    "audio-restart",
                    row(
                        t("engine.title"),
                        t("engine.description"),
                        button(
                            "settings-recovery-engine",
                            t("engine.action"),
                            C::RestartAudio,
                            "refresh",
                        )
                        .into_any_element(),
                    ),
                ),
            );
        if m.windows {
            body = body
                .child(div().border_t_1().border_color(sc.border_c))
                .child(
                    self.target(
                        "windows-audio-restart",
                        row(
                            t("windows.title"),
                            t("windows.description"),
                            button(
                                "settings-recovery-windows",
                                t("windows.action"),
                                C::RestartWindowsAudio,
                                "shield",
                            )
                            .into_any_element(),
                        ),
                    ),
                );
        }
        if !m.phase.is_empty() && m.phase != "idle" {
            body = body.child(
                div()
                    .mt(px(12.))
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .line_height(px(21.45))
                    .text_color(if m.phase == "failed" {
                        rgb(0xc34545)
                    } else {
                        sc.muted
                    })
                    .id("settings-recovery-status")
                    .role(gpui::Role::Status)
                    .child(t(&format!("phase.{}", m.phase)))
                    .when(!m.error.is_empty(), |v| v.child(m.error.clone())),
            );
        }
        if !m.available {
            body = body.child(
                div()
                    .mt(px(12.))
                    .text_size(px(13.))
                    .line_height(px(21.45))
                    .text_color(sc.muted)
                    .child(t("unavailable")),
            );
        }
        body = body.child(
            div()
                .mt(px(12.))
                .flex()
                .justify_between()
                .gap(px(16.))
                .when(narrow, |v| v.flex_col().items_start())
                .when(!narrow, |v| v.items_center())
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(21.45))
                        .text_color(sc.muted)
                        .child(t("diagnostics.description")),
                )
                .child(button(
                    "settings-recovery-export",
                    t("diagnostics.action"),
                    C::ExportAudioDiagnostics,
                    "download",
                )),
        );
        self.target("audio-troubleshooting", body)
    }
}
