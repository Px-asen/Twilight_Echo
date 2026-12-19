use super::{SettingsPageView, helpers::SectionColors, types::PlaybackSettingsCommand as C};
use crate::controls::{BohrSelect, BohrSwitch, BohrSwitchSize, SelectOption};
use crate::icons::prime_icon;
use gpui::{App, FontWeight, SharedString, Window, div, prelude::*, px, rgb, rgba};

impl SettingsPageView {
    fn dsd_select(
        &self,
        key: &'static str,
        value: &str,
        mut options: Vec<SelectOption>,
        width: f32,
        locale: crate::UiLocale,
    ) -> impl IntoElement {
        if !options.iter().any(|v| v.id == value) {
            options.push(SelectOption::new(
                value.to_owned(),
                if locale.is_en() {
                    format!("{value} (Unavailable)")
                } else {
                    format!("{value}（暂不可用）")
                },
            ));
        }
        let toggle = self.actions.on_playback.clone();
        let choose = toggle.clone();
        BohrSelect::new(format!("settings-dsd-{key}"), value.to_owned(), options)
            .settings_style()
            .w(px(width))
            .disabled(self.model.playback.pending || !self.model.playback.engine_available)
            .open(self.model.playback.menu.as_deref() == Some(key))
            .on_toggle(move |open, w, cx| {
                if let Some(cb) = &toggle {
                    cb(C::Menu(key.into(), open), w, cx)
                }
            })
            .on_select(move |value, w, cx| {
                if let Some(cb) = &choose {
                    cb(C::Select(key.into(), value.to_string()), w, cx)
                }
            })
    }
    pub(super) fn playback_dsd(
        &self,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let m = &self.model.playback;
        let d = &m.dsd;
        let locale = crate::ActiveLocaleState::current(cx);
        let state = window.use_keyed_state("dsd-routing", cx, |_, cx| {
            (false, None::<u64>, cx.focus_handle().tab_stop(true))
        });
        if self
            .model
            .active_anchor
            .as_deref()
            .is_some_and(|id| id.starts_with("dsd-") || id == "pcm-to-dsd")
            && state.read(cx).1 != Some(self.model.anchor_revision)
        {
            state.update(cx, |s, _| {
                s.0 = true;
                s.1 = Some(self.model.anchor_revision)
            });
        }
        let open = state.read(cx).0;
        let focus = state.read(cx).2.clone();
        let mouse = state.clone();
        let keyboard = state.clone();
        let header = div()
            .on_children_prepainted(|b,_,cx|crate::audit::record("settings-dsd-routing".into(),b,cx))
            .id("settings-dsd-routing")
            .track_focus(&focus)
            .role(gpui::Role::Button)
            .aria_label(crate::l(locale, "DSD 播放", "DSD Playback"))
            .aria_expanded(open)
            .px(px(16.))
            .py(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(19.6))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::l(locale, "DSD 播放", "DSD Playback")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(19.2))
                            .text_color(sc.muted)
                            .child(format!(
                                "{} · {}",
                                d.mode,
                                if d.enabled {
                                    crate::l(locale, "已启用兼容层路由", "Compatibility routing enabled")
                                } else {
                                    crate::l(locale, "主输出路由", "Main output routing")
                                }
                            )),
                    )
                    .when(!d.runtime_status.is_empty(), |v| {
                        v.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(19.2))
                                .text_color(if d.runtime_active {
                                    rgb(0x86efac)
                                } else {
                                    sc.muted
                                })
                                .child(d.runtime_status.clone()),
                        )
                    }),
            )
            .child(prime_icon(
                if open { "chevron-up" } else { "chevron-down" },
                px(14.),
                sc.muted,
            ))
            .on_click(move |_, w, cx| {
                mouse.update(cx, |s, _| s.0 = !s.0);
                w.refresh()
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    keyboard.update(cx, |s, _| s.0 = !s.0);
                    cx.stop_propagation();
                    w.refresh()
                }
            });
        let card = div()
            .w_full()
            .border_1()
            .border_color(sc.border_c)
            .rounded(px(14.))
            .bg(if sc.dark {
                rgba(0xffffff08)
            } else {
                rgba(0x00000008)
            })
            .text_color(sc.ink)
            .child(header);
        if !open {
            return self.target("dsd-routing", card.child(self.disclosure("dsd-routing",None)));
        }
        let disabled = m.pending || !m.engine_available;
        let compat_title = crate::l(locale, "DSD 兼容层路由", "DSD Compatibility Routing");
        let row = |title: &str, help: &str, extra: &str, control: gpui::AnyElement, top: bool| {
            div()
                .w_full()
                .px(px(16.))
                .py(px(14.))
                .flex()
                .gap(px(24.))
                .when(top, |v| v.items_start())
                .when(!top, |v| v.items_center())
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
                                .child(title.to_owned()),
                        )
                        .when(!help.is_empty(), |v| {
                            v.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(20.4))
                                    .text_color(sc.muted)
                                    .child(help.to_owned()),
                            )
                        })
                        .when(!extra.is_empty(), |v| {
                            v.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.4))
                                    .text_color(sc.ink)
                                    .child(extra.to_owned()),
                            )
                        })
                        .when(
                            title == compat_title && !d.runtime_status.is_empty(),
                            |v| {
                                v.child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(20.4))
                                        .text_color(if d.runtime_active {
                                            rgb(0x86efac)
                                        } else {
                                            sc.muted
                                        })
                                        .child(d.runtime_status.clone()),
                                )
                            },
                        ),
                )
                .child(div().flex_shrink_0().child(control))
        };
        let choices = [
            ("auto", "Auto", crate::l(locale, "按设备能力自动选择 Native / DoP / PCM", "Auto-select Native / DoP / PCM based on device capabilities")),
            ("pcm", "PCM", crate::l(locale, "强制 DSD 解码为 PCM", "Force decode DSD to PCM")),
            ("dop", "DoP", crate::l(locale, "DoP 载波传输", "DSD over PCM (DoP)")),
            ("native", "Native", crate::l(locale, "Native DSD（平台/设备支持时）", "Native DSD (when supported by platform/device)")),
        ];
        let focuses: Vec<_> = choices
            .iter()
            .map(|(id, _, _)| {
                window
                    .use_keyed_state(
                        SharedString::from(format!("settings-dsd-mode-{id}-focus")),
                        cx,
                        |_, cx| cx.focus_handle(),
                    )
                    .read(cx)
                    .clone()
            })
            .collect();
        let mut modes = div()
            .id("settings-dsd-modes")
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(4.))
            .p(px(4.))
            .border_1()
            .border_color(sc.border_c)
            .rounded(px(14.))
            .bg(if sc.dark {
                rgb(0x121212)
            } else {
                rgb(0xf8fafc)
            })
            .role(gpui::Role::RadioGroup)
            .aria_label(crate::l(locale, "DSD 直通路由", "DSD Direct Routing"));
        for (i, (value, label, description)) in choices.into_iter().enumerate() {
            let selected = d.mode == value;
            let action = self.actions.on_playback.clone();
            let key_action = action.clone();
            let key_focus = focuses.clone();
            let mouse_focus = focuses[i].clone();
            let id = format!("settings-dsd-mode-{value}");
            let audit = id.clone();
            let button = div()
                .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
                .id(SharedString::from(id))
                .track_focus(&focuses[i])
                .tab_stop(!disabled)
                .role(gpui::Role::RadioButton)
                .aria_label(label)
                .aria_description(description)
                .aria_toggled(if selected {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
                .min_h(px(28.))
                .px(px(14.))
                .rounded(px(10.))
                .flex()
                .items_center()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if selected { sc.ink } else { sc.muted })
                .when(selected, |v| {
                    v.bg(if sc.dark {
                        rgb(0x181818)
                    } else {
                        rgb(0xffffff)
                    })
                })
                .when(disabled, |v| v.opacity(0.42))
                .when(!disabled, |v| {
                    v.cursor_pointer()
                        .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                            w.focus(&mouse_focus, cx)
                        })
                        .on_click(move |_, w, cx| {
                            if let Some(cb) = &action {
                                cb(C::Select("dsdOutputMode".into(), value.into()), w, cx)
                            }
                        })
                        .on_key_down(move |e, w, cx| {
                            let next = match e.keystroke.key.as_str() {
                                "enter" | "space" => i,
                                "right" | "down" => (i + 1) % 4,
                                "left" | "up" => (i + 3) % 4,
                                "home" => 0,
                                "end" => 3,
                                _ => return,
                            };
                            w.focus(&key_focus[next], cx);
                            if let Some(cb) = &key_action {
                                cb(
                                    C::Select("dsdOutputMode".into(), choices[next].0.into()),
                                    w,
                                    cx,
                                )
                            }
                            cx.stop_propagation();
                        })
                })
                .child(label);
            modes = modes.child(button);
        }
        let toggle = |id: &'static str, on: bool, command: fn(bool) -> C| {
            let cb = self.actions.on_playback.clone();
            BohrSwitch::new(id, on)
                .size(BohrSwitchSize::Md)
                .settings_style()
                .disabled(disabled)
                .on_toggle(move |on, w, cx| {
                    if let Some(cb) = &cb {
                        cb(command(on), w, cx)
                    }
                })
        };
        let mut body=div().p(px(16.)).border_t_1().border_color(sc.border_c)
            .child(div().mt(px(4.)).mb(px(16.)).text_size(px(13.)).line_height(px(21.45)).text_color(sc.muted).child(crate::l(locale, "播放 DSD 文件或使用支持 DSD 的解码器时，再调整直通与兼容层路由。", "Adjust direct and compatibility routing when playing DSD files or using a DSD-capable DAC.")))
            .child(self.target("dsd-output-mode",row(crate::l(locale, "DSD 直通路由", "DSD Direct Routing"),"","",modes.into_any_element(),true)))
            .child(self.target("dsd-compatible-route",row(
                compat_title,
                crate::l(locale, "DAC 自带 ASIO 驱动不接受 DSD 采样类型（或只有 WASAPI）时，DSD 会被迫降级为 DoP / PCM。把 DSD 单独路由到已注册的 DSD 代理 ASIO 驱动可以恢复直通，PCM 仍走主输出、不受影响。", "When a DAC's native ASIO driver rejects DSD sample formats (or only WASAPI is available), DSD falls back to DoP / PCM. Routing DSD separately to a registered DSD proxy ASIO driver restores native passthrough while PCM continues through the main output."),
                crate::l(locale, "代理驱动（如 foo_dsd_asio）是独立的系统级 ASIO 驱动，与是否安装 foobar2000 无关；本软件不加载任何第三方组件，只按你选定的后端与设备协商。", "Proxy drivers (such as foo_dsd_asio) are standalone system ASIO drivers independent of foobar2000; this app loads no third-party components and negotiates directly with the selected backend and device."),
                toggle("settings-dsd-enabled",d.enabled,C::DsdRouteEnabled).into_any_element(),
                true,
            )));
        if d.enabled {
            let mut backends = vec![SelectOption::new(
                "",
                if locale.is_en() {
                    format!("Follow main output ({})", m.backend)
                } else {
                    format!("跟随主输出（{}）", m.backend)
                },
            )];
            backends.extend(
                d.backends
                    .iter()
                    .map(|(id, label)| SelectOption::new(id.clone(), label.clone())),
            );
            let backend = if d.backend.is_empty() {
                m.backend.as_str()
            } else {
                d.backend.as_str()
            };
            let devices: Vec<_> = d
                .devices
                .iter()
                .filter(|v| {
                    v.backend == backend || v.id.to_lowercase().starts_with(&format!("{backend}:"))
                })
                .collect();
            let proxies = devices.iter().filter(|v| v.proxy).count();
            let help = if proxies > 0 {
                if locale.is_en() {
                    format!("Detected {proxies} suspected DSD proxy driver(s).")
                } else {
                    format!("检测到 {proxies} 个疑似 DSD 代理驱动。")
                }
            } else {
                crate::l(locale, "未检测到疑似代理驱动；若已安装仍可手动选择对应设备。", "No DSD proxy driver detected; if installed, you can still select it manually.").into()
            };
            let mut options = vec![SelectOption::new(
                "",
                crate::l(locale, "跟随主输出设备", "Follow main output device"),
            )];
            options.extend(devices.iter().map(|v| {
                SelectOption::new(
                    v.id.clone(),
                    format!(
                        "{}{}",
                        if v.label.is_empty() { &v.id } else { &v.label },
                        if v.proxy {
                            crate::l(locale, "（DSD 代理）", " (DSD Proxy)")
                        } else {
                            ""
                        }
                    ),
                )
            }));
            body=body.child(self.target("dsd-route-backend",row(crate::l(locale, "路由后端", "Routing Backend"),crate::l(locale, "留空则沿用主输出后端。", "Leave empty to inherit the main output backend."),"",self.dsd_select("dsdRouteBackend",&d.backend,backends,200., locale).into_any_element(),false)))
                .child(self.target("dsd-route-device",row(crate::l(locale, "路由设备", "Routing Device"),&help,"",self.dsd_select("dsdRouteDevice",&d.device,options,200., locale).into_any_element(),false)))
                .child(self.target("dsd-route-upsampling",row(crate::l(locale, "PCM→DSD 上采样也走此路由", "Also route PCM→DSD upsampling here"),crate::l(locale, "关闭则仅 DSD 源使用兼容层，上采样仍走主输出。", "When off, only native DSD sources use the compatibility layer and upsampling stays on the main output."),"",toggle("settings-dsd-upsampling",d.apply_to_pcm_to_dsd,C::DsdRouteUpsampling).into_any_element(),false)))
                .child(self.target("dsd-route-strict",row(crate::l(locale, "严格直通模式", "Strict Passthrough Mode"),crate::l(locale, "开启后无法建立 DSD 直通时报错停止，不静默降级为 PCM。默认关闭，保持自动回退。", "When enabled, stop with an error instead of silently falling back to PCM if DSD passthrough fails. Off by default."),"",toggle("settings-dsd-strict",d.strict_passthrough,C::DsdRouteStrict).into_any_element(),false)))
                .when(d.backend.is_empty()&&d.device.is_empty(),|v|v.child(div().px(px(16.)).py(px(14.)).text_size(px(12.)).line_height(px(20.4)).text_color(sc.muted).child(crate::l(locale, "已启用但未指定后端或设备，当前等同于沿用主输出。", "Enabled with no backend or device specified; currently equivalent to following the main output."))));
        }
        let options = [
            ("off", crate::l(locale, "关闭", "Off")),
            ("dsd64", "DSD64"),
            ("dsd128", "DSD128"),
            ("dsd256", "DSD256"),
        ]
        .into_iter()
        .map(|(id, label)| SelectOption::new(id, label))
        .collect();
        body=body.child(self.target("pcm-to-dsd",div().border_t_1().border_color(sc.border_c).px(px(20.)).pt(px(14.)).pb(px(20.)).flex().flex_col().gap(px(7.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(sc.muted).child(crate::l(locale, "SDM 升频 · PCM → DSD", "SDM Upsampling · PCM → DSD")).child(self.dsd_select("pcmToDsdMode",&d.pcm_to_dsd,options,144., locale))))
            .child(div().mt(px(10.)).text_size(px(12.)).line_height(px(20.4)).text_color(sc.muted).child(crate::l(locale, "PCM → DSD 在解码/DSP 之后将 PCM 调制为 DSD，经 Native DSD 或 DoP 输出；源文件已是 DSD 时不受影响。", "PCM → DSD modulates PCM to DSD after decoding/DSP for Native DSD or DoP output; native DSD source files are unaffected.")))
            .when(!m.error.is_empty(),|v|v.child(div().mt(px(12.)).text_size(px(13.)).text_color(rgb(0xfca5a5)).child(m.error.clone())));
        self.target("dsd-routing", card.child(self.present("dsd-routing",body)))
    }
}
