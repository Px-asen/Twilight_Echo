use super::{SettingsPageView, helpers::SectionColors, types::PlaybackSettingsCommand as Command};
use crate::controls::{
    BohrButton, BohrButtonSize, BohrSelect, BohrSwitch, BohrSwitchSize, EditableRangeValue,
    SelectOption,
};
use gpui::{FontWeight, div, prelude::*, px};

impl SettingsPageView {
    fn output_row(
        &self,
        id: &'static str,
        label: &str,
        help: &str,
        control: impl IntoElement,
        sc: &SectionColors,
    ) -> gpui::Div {
        self.target(
            id,
            div()
                .w_full()
                .px(px(16.))
                .py(px(14.))
                .flex()
                .items_center()
                .gap(px(24.))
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
                                .text_color(sc.ink)
                                .child(label.to_owned()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(19.8))
                                .text_color(sc.muted)
                                .child(help.to_owned()),
                        ),
                )
                .child(div().flex_shrink_0().child(control)),
        )
    }
    fn output_select(
        &self,
        key: &'static str,
        value: &str,
        choices: Vec<SelectOption>,
        sc: &SectionColors,
    ) -> impl IntoElement {
        let menu = self.actions.on_playback.clone();
        let select = self.actions.on_playback.clone();
        let disabled = self.model.playback.pending || !self.model.playback.engine_available;
        div().text_color(sc.ink).w(px(160.)).child(
            BohrSelect::new(format!("settings-output-{key}"), value.to_owned(), choices)
                .settings_style()
                .disabled(disabled)
                .open(self.model.playback.menu.as_deref() == Some(key))
                .on_toggle(move |open, w, cx| {
                    if let Some(cb) = &menu {
                        cb(Command::Menu(key.into(), open), w, cx)
                    }
                })
                .on_select(move |v, w, cx| {
                    if let Some(cb) = &select {
                        cb(Command::Select(key.into(), v.to_string()), w, cx)
                    }
                }),
        )
    }
    pub(super) fn playback_output(
        &self,
        sc: &SectionColors,
        pal: &super::WorkspacePalette,
        viewport_width: f32,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let m = &self.model.playback;
        let toggle = self.actions.on_playback.clone();
        let keyboard = toggle.clone();
        let refresh = self.actions.on_playback.clone();
        let mut devices = vec![SelectOption::new(
            "auto",
            crate::l(locale, "跟随系统默认设备", "Follow system default device"),
        )];
        for d in &m.devices {
            let id = d["id"].as_str().unwrap_or("");
            if id.is_empty() || id == "auto" {
                continue;
            }
            devices.push(SelectOption::new(
                id.to_owned(),
                d["label"]
                    .as_str()
                    .filter(|l| !l.is_empty())
                    .or(d["name"].as_str())
                    .unwrap_or(id)
                    .to_owned(),
            ));
        }
        if !devices.iter().any(|d| d.id == m.device.as_str()) {
            devices.push(SelectOption::new(
                m.device.clone(),
                if locale.is_en() {
                    format!("{} (Unavailable)", m.device)
                } else {
                    format!("{}（暂不可用）", m.device)
                },
            ));
        }
        let advanced = m.advanced
            || self.model.active_anchor.as_deref().is_some_and(|id| {
                matches!(
                    id,
                    "audio-output"
                        | "exclusive-mode"
                        | "exclusive-release"
                        | "software-volume"
                        | "clip-guard"
                        | "output-advanced"
                )
            });
        let backend_label = m
            .backends
            .iter()
            .find(|(id, _)| id == &m.backend)
            .map(|(_, label)| label.as_str())
            .unwrap_or(match m.backend.as_str() {
                "wasapi" => "WASAPI",
                "asio" => "ASIO",
                _ => &m.backend,
            });
        let mut body = div()
            .mt(px(24.))
            .w_full()
            .flex()
            .flex_col()
            .text_color(sc.ink)
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::l(locale, "声音输出", "Audio Output")),
            )
            .child(
                self.output_row(
                    "audio-device",
                    crate::l(locale, "输出设备", "Output device"),
                    crate::l(
                        locale,
                        "通常保持跟随系统即可；连接耳机、音箱或解码器后，可以在这里切换。",
                        "Usually best kept on system default; switch here when connecting headphones, speakers, or a DAC.",
                    ),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(self.output_select("device", &m.device, devices, sc))
                        .child(
                            BohrButton::new("settings-output-refresh", "↻")
                                .size(BohrButtonSize::Sm)
                                .disabled(m.pending)
                                .on_click(move |_, w, cx| {
                                    if let Some(cb) = &refresh {
                                        cb(Command::Refresh, w, cx)
                                    }
                                }),
                        ),
                    sc,
                ),
            );
        if !m.engine_available {
            body = body.child(
                div()
                    .px(px(16.))
                    .pb(px(12.))
                    .text_size(px(12.))
                    .text_color(sc.muted)
                    .child(crate::l(
                        locale,
                        "音频引擎尚未就绪，声音输出设置暂不可用。",
                        "Audio engine is not ready yet; output settings are temporarily unavailable.",
                    )),
            );
        }
        let mut group = div()
            .w_full()
            .rounded(px(14.))
            .border_1()
            .border_color(sc.border_c)
            .bg(sc.inner_bg)
            .child(
                self.target(
                    "output-advanced",
                    div().child(
                        div()
                            .id("settings-output-advanced")
                            .focusable()
                            .tab_stop(true)
                            .role(gpui::Role::Button)
                            .aria_label(crate::l(locale, "进阶输出", "Advanced Output"))
                            .aria_expanded(advanced)
                            .px(px(16.))
                            .py(px(14.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.))
                            .on_click(move |_, w, cx| {
                                if let Some(cb) = &toggle {
                                    cb(Command::Advanced(!advanced), w, cx)
                                }
                            })
                            .on_key_down(move|e,w,cx|{if matches!(e.keystroke.key.as_str(),"enter"|"space"){if let Some(cb)=&keyboard{cb(Command::Advanced(!advanced),w,cx)}cx.stop_propagation();}})
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(crate::l(locale, "进阶输出", "Advanced Output")),
                                    )
                                    .child(div().text_size(px(12.)).text_color(sc.muted).child(
                                        format!(
                                            "{backend_label} · {}",
                                            if m.exclusive {
                                                crate::l(locale, "独占输出", "Exclusive output")
                                            } else {
                                                crate::l(locale, "共享输出", "Shared output")
                                            }
                                        ),
                                    ))
                                    .when(m.pending, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(sc.muted)
                                                .child(crate::l(locale, "正在应用输出参数…", "Applying output settings…")),
                                        )
                                    }),
                            )
                            .child(crate::icons::prime_icon(
                                if advanced {
                                    "chevron-up"
                                } else {
                                    "chevron-down"
                                },
                                px(14.),
                                sc.muted,
                            )),
                    ),
                ),
            );
        if advanced {
            let mut content = div().p(px(16.)).border_t_1().border_color(sc.border_c).flex().flex_col()
                .child(div().text_size(px(13.)).line_height(px(21.)).text_color(sc.muted).mb(px(16.)).child(crate::l(locale, "使用专业声卡、独占输出，或需要排查声音问题时展开；日常播放可以保持现有设置。", "Expand for pro audio interfaces, exclusive mode, or troubleshooting; keep current settings for everyday listening.")))
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(crate::l(locale, "输出方式", "Output Method")));
            let mut backends = div().flex().flex_wrap().gap(px(4.));
            for (id, label) in &m.backends {
                let action = self.actions.on_playback.clone();
                let id = id.clone();
                backends = backends.child(
                    BohrButton::new(format!("settings-output-backend-{id}"), label.clone())
                        .size(BohrButtonSize::Sm)
                        .active(id == m.backend)
                        .disabled(m.pending)
                        .on_click(move |_, w, cx| {
                            if let Some(cb) = &action {
                                cb(Command::Select("backend".into(), id.clone()), w, cx)
                            }
                        }),
                );
            }
            if m.backends.is_empty() {
                backends = backends.child(
                    div()
                        .text_size(px(13.))
                        .text_color(sc.muted)
                        .child(backend_label.to_owned()),
                );
            }
            content = content.child(self.output_row(
                "audio-output",
                crate::l(locale, "输出模式", "Output mode"),
                crate::l(locale, "选择音频后端和系统混音路径。", "Select the audio backend and mixing path."),
                backends,
                sc,
            ));
            for (id, label, help, on, disabled, command) in [
                (
                    "exclusive-mode",
                    crate::l(locale, "独占模式", "Exclusive mode"),
                    crate::l(locale, "尝试绕过系统混音器以获得更直接的输出链路。", "Bypass the OS mixer for a more direct output path."),
                    m.exclusive,
                    !m.exclusive_available,
                    Command::Exclusive(!m.exclusive),
                ),
                (
                    "exclusive-release",
                    crate::l(locale, "独占模式自动启停", "Auto-release exclusive device"),
                    if m.output_released {
                        crate::l(locale, "已暂停，音频设备已释放。", "Paused; audio device released.")
                    } else {
                        crate::l(locale, "暂停时释放音频设备，继续播放时重新获取。", "Release audio device when paused and re-acquire on resume.")
                    },
                    m.auto_release,
                    !m.exclusive_available || !m.exclusive,
                    Command::AutoRelease(!m.auto_release),
                ),
            ] {
                let action = self.actions.on_playback.clone();
                content = content
                    .child(div().h(px(1.)).w_full().bg(sc.border_c))
                    .child(
                        self.output_row(
                            id,
                            label,
                            help,
                            BohrSwitch::new(format!("settings-{id}"), on)
                                .settings_style().size(BohrSwitchSize::Md)
                                .disabled(disabled || m.pending || !m.engine_available)
                                .on_toggle(move |_, w, cx| {
                                    if let Some(cb) = &action {
                                        cb(command.clone(), w, cx)
                                    }
                                }),
                            sc,
                        ),
                    );
            }
            let volume = self.actions.on_playback.clone();
            let unity = self.actions.on_playback.clone();
            let clip = self.actions.on_playback.clone();
            content = content
                .child(
                    div()
                        .mt(px(24.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(crate::l(locale, "音量与保护", "Volume & Protection")),
                )
                .child(
                    self.output_row(
                        "software-volume",
                        crate::l(locale, "软件音量", "Software volume"),
                        crate::l(locale, "低于 100% 会改变样本值。", "Values below 100% scale sample amplitudes."),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                EditableRangeValue::new(
                                    "settings-software-volume",
                                    (m.volume * 100.).round(),
                                    0.,
                                    100.,
                                )
                        .suffix("%")
                        .disabled(m.pending)
                                .on_change(move |v, w, cx| {
                                    if let Some(cb) = &volume {
                                        cb(Command::Volume(v / 100.), w, cx)
                                    }
                                }),
                            )
                            .child(
                                BohrButton::new("settings-volume-unity", crate::l(locale, "100%（Unity）", "100% (Unity)"))
                                    .size(BohrButtonSize::Sm)
                                .disabled(m.volume >= 1. || m.pending)
                                    .on_click(move |_, w, cx| {
                                        if let Some(cb) = &unity {
                                            cb(Command::Volume(1.), w, cx)
                                        }
                                    }),
                            ),
                        sc,
                    ),
                )
                .child(
                    self.output_row(
                        "clip-guard",
                        crate::l(locale, "防破音保护", "Clip guard"),
                        crate::l(locale, "压缩过载信号，减少数字削波失真。", "Attenuate hot peaks to reduce digital clipping distortion."),
                        BohrSwitch::new("settings-clip-guard", m.clip_guard)
                            .settings_style().size(BohrSwitchSize::Md)
                            .disabled(m.pending || !m.engine_available)
                            .on_toggle(move |on, w, cx| {
                                if let Some(cb) = &clip {
                                    cb(Command::ClipGuard(on), w, cx)
                                }
                            }),
                        sc,
                    ),
                )
                .children(self.audio_panels.as_ref().map(|panels| panels[0].clone()));
            if m.engine_available {
                let copy = &m.recovery.copy;
                let diag_active = copy.get("diag.active").is_some_and(|v| v == "true");
                let diag_perfect = copy.get("diag.perfect").is_some_and(|v| v == "true");
                let diag_released = copy.get("diag.outputReleased").is_some_and(|v| v == "true");
                let status_badge = if diag_released {
                    crate::l(locale, "设备已释放", "Device released")
                } else if !diag_active {
                    crate::l(locale, "等待播放会话", "Awaiting playback session")
                } else if diag_perfect {
                    "Source Exact · Output Perfect"
                } else {
                    crate::l(locale, "非直通链路", "Non-bit-perfect path")
                };
                let status_color = if diag_perfect {
                    gpui::rgb(0x22c55e)
                } else if diag_active && !diag_released {
                    gpui::rgb(0xf59e0b)
                } else {
                    gpui::rgb(0x94a3b8)
                };
                let mut diag_box = div()
                    .mt(px(16.))
                    .p(px(14.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(sc.border_c)
                    .bg(sc.inner_bg)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(sc.ink)
                                    .child(crate::l(locale, "实时信号链裁决与诊断", "Live Signal Path & Diagnostics")),
                            )
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded(px(999.))
                                    .border_1()
                                    .border_color(status_color)
                                    .text_size(px(11.))
                                    .text_color(status_color)
                                    .child(status_badge),
                            ),
                    );
                for (key, accent) in [
                    ("diag.reasonLabel", sc.ink),
                    ("diag.reasonExplain", sc.muted),
                    ("diag.reasonFix", sc.muted),
                    ("diag.chainText", sc.ink),
                    ("diag.providerText", sc.muted),
                    ("diag.latencyText", sc.muted),
                    ("diag.underrunText", sc.muted),
                    ("diag.telemetryText", sc.muted),
                ] {
                    if let Some(val) = copy.get(key).filter(|s| !s.is_empty()) {
                        let prefix = if key == "diag.reasonFix" {
                            crate::l(locale, "建议：", "Tip: ")
                        } else {
                            ""
                        };
                        diag_box = diag_box.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(accent)
                                .child(format!("{prefix}{val}")),
                        );
                    }
                }
                content = content.child(self.target("output-diagnostic-panel", diag_box));
            }
            content = content.child(self.target("audio-output-device-panel", self.output_device_panel(sc, pal, viewport_width, locale)));
            group = group.child(self.present("output-advanced",content));
        }else{group=group.child(self.disclosure("output-advanced",None));}
        body.child(group)
    }
}
