use super::*;
use gpui::{AnyElement, Div, FontWeight, Hsla, Render, SharedString, Window, div, px};
use twilight_ui::{
    ActiveThemeState, BohrInput, BohrPalette,
    controls::{BohrSelect, SelectOption},
    icons::prime_icon,
};
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn txt(s: impl Into<String>, size: f32, c: Hsla) -> Div {
    div().text_size(px(size)).text_color(c).child(s.into())
}
fn bold(s: impl Into<String>, size: f32, c: Hsla) -> Div {
    txt(s, size, c).font_weight(FontWeight::SEMIBOLD)
}
fn audit(id: &str, d: impl IntoElement) -> Div {
    let name = id.to_owned();
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(name.clone(), b, cx))
        .child(d)
}
fn profile_button_bg(p: &BohrPalette) -> Hsla {
    if p.is_dark {
        Hsla::white().opacity(0.08)
    } else {
        gpui::rgb(0xeef0f3).into()
    }
}
fn btn(
    id: impl Into<String>,
    label: impl Into<String>,
    enabled: bool,
    active: bool,
    p: &BohrPalette,
    cb: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let id = id.into();
    let profile_button = id.starts_with("hifi-profile-")
        && !matches!(id.as_str(), "hifi-profile-save" | "hifi-profile-cancel");
    let hover_bg = p.primary_soft;
    audit(
        &id,
        row()
            .id(SharedString::from(id.clone()))
            .min_h(px(34.))
            .px(px(if profile_button { 14. } else { 8. }))
            .py(px(8.))
            .rounded(px(if profile_button { 999. } else { 8. }))
            .border_1()
            .border_color(if active { p.primary } else { p.card_border })
            .bg(if profile_button {
                profile_button_bg(p)
            } else {
                p.card_bg
            })
            .text_color(p.fg)
            .text_size(px(13.))
            .when(!enabled, |d| d.opacity(if active { 1. } else { 0.48 }))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cb)
            })
            .child(label.into()),
    )
    .into_any_element()
}
fn field_value(v: &Value, k: &str) -> String {
    k.split('.')
        .fold(v, |v, k| &v[k])
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let x = k.split('.').fold(v, |v, k| &v[k]);
            if x.is_null() {
                String::new()
            } else {
                x.to_string()
            }
        })
}
fn choices(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
impl OutputExtras {
    fn management_view(&self, p: &BohrPalette, cx: &mut Context<Self>) -> Div {
        let mut body = col().gap(px(10.)).child(btn(
            "hifi-bridge-setup",
            "连接另一台电脑 / 将此电脑设为输出桥",
            true,
            false,
            p,
            cx.listener(|s, _, _, cx| {
                s.setup_open = !s.setup_open;
                cx.notify()
            }),
        ));
        if !self.setup_open {
            return body;
        }
        if !self.bridge.hosting {
            let e = cx.entity();
            let enabled = !self.busy && !self.peer_input.trim().is_empty();
            body = body
                .child(txt("另一台电脑的输出桥邀请", 13., p.fg_muted))
                .child(audit(
                    "hifi-bridge-input",
                    BohrInput::new("hifi-bridge-input", self.peer_input.clone())
                        .masked(true)
                        .max_length(2048)
                        .placeholder("twilight-bridge://…")
                        .on_change(move |v, _, cx| {
                            e.update(cx, |s, cx| {
                                s.peer_input = v;
                                cx.notify()
                            })
                        }),
                ))
                .child(btn(
                    "hifi-bridge-connect",
                    "连接并选择",
                    enabled,
                    false,
                    p,
                    cx.listener(|s, _, _, cx| s.manage_bridge(None, cx)),
                ))
        }
        body = body
            .child(bold("允许此电脑作为输出桥", 13., p.fg))
            .child(txt(
                "先在音频设置中明确选择 DAC。开启后停止本机播放，由另一台 Core 提供处理后的音频。",
                12.,
                p.fg_muted,
            ));
        let e = cx.entity();
        let rates = [44100, 48000, 88200, 96000, 176400, 192000]
            .into_iter()
            .map(|r| SelectOption::new(r.to_string(), format!("{} kHz", f64::from(r) / 1000.)))
            .collect();
        let picker = BohrSelect::new("hifi-bridge-rate", self.sample_rate.to_string(), rates)
            .open(self.menu == Some("bridge-rate"))
            .on_toggle(move |on, _, cx| {
                e.update(cx, |s, cx| {
                    if !s.bridge.hosting && !s.busy {
                        s.menu = on.then_some("bridge-rate");
                        cx.notify()
                    }
                })
            })
            .on_select(cx.listener(|s, v: &SharedString, _, cx| {
                if let Ok(rate) = v.parse() {
                    s.sample_rate = rate
                }
                s.menu = None;
                cx.notify()
            }));
        body = body.child(
            row()
                .gap(px(8.))
                .child(audit("hifi-bridge-rate", picker))
                .child(btn(
                    "hifi-bridge-host",
                    if self.bridge.hosting {
                        "关闭并撤销"
                    } else {
                        "开启接收"
                    },
                    !self.busy && !self.bridge.selected,
                    false,
                    p,
                    cx.listener(|s, _, _, cx| s.manage_bridge(Some(!s.bridge.hosting), cx)),
                )),
        );
        if self.bridge.hosting && !self.invitation.is_empty() {
            body = body.child(txt(&self.invitation, 12., p.fg)).child(btn(
                "hifi-bridge-copy-invitation",
                "复制邀请",
                true,
                false,
                p,
                cx.listener(|s, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(s.invitation.clone()));
                    s.feedback = "邀请已复制；仅发送给你信任的 Core 电脑。".into();
                    cx.notify()
                }),
            ))
        }
        body
    }
    fn set_draft(&mut self, k: &str, v: Value, cx: &mut Context<Self>) {
        let Some(p) = self.draft.as_ref() else { return };
        let mut next = serde_json::to_value(p).unwrap_or_default();
        let mut slot = &mut next;
        for part in k.split('.') {
            slot = &mut slot[part]
        }
        *slot = v;
        if k == "stableDeviceId" && next["backend"] == "alsa" {
            next["exclusiveMode"] = twilight_core::tae::types::alsa_direct(
                next["stableDeviceId"].as_str().unwrap_or_default(),
            ).into();
        }
        if k == "backend" {
            next["stableDeviceId"] = "".into();
            if !matches!(next["backend"].as_str(), Some("wasapi" | "coreaudio")) {
                next["exclusiveMode"] = false.into()
            }
        }
        if k == "processing.directMode" && next["processing"]["directMode"] == true {
            next["processing"]["dspEnabled"] = false.into()
        }
        if k == "processing.dspEnabled" && next["processing"]["dspEnabled"] == true {
            next["processing"]["directMode"] = false.into()
        }
        match serde_json::from_value(next) {
            Ok(d) => {
                self.draft = Some(d);
                self.error.clear()
            }
            Err(e) => self.error = e.to_string(),
        }
        self.menu = None;
        cx.notify()
    }
    fn select_field(
        &self,
        k: &'static str,
        label: &str,
        value: &str,
        opts: Vec<(String, String)>,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = format!("hifi-profile-{k}");
        let options = opts
            .into_iter()
            .map(|(k, v)| SelectOption::new(k, v))
            .collect();
        let pick = BohrSelect::new(SharedString::from(id.clone()), value.to_string(), options)
            .disabled_options(if k == "stableDeviceId" {
                vec!["".into()]
            } else {
                vec![]
            })
            .open(self.menu == Some(k))
            .on_toggle({
                let e = cx.entity();
                move |is_open, _, cx| {
                    e.update(cx, |s, cx| {
                        s.menu = is_open.then_some(k);
                        cx.notify()
                    })
                }
            })
            .on_select(cx.listener(move |s, v: &SharedString, _, cx| {
                let value = if k == "dspSceneId" && v.is_empty() {
                    Value::Null
                } else if k == "outputStage.targetSampleRate" && v.as_ref() != "device" {
                    v.parse::<u64>()
                        .map(Value::from)
                        .unwrap_or_else(|_| v.to_string().into())
                } else {
                    v.to_string().into()
                };
                s.set_draft(k, value, cx)
            }));
        col()
            .gap(px(6.))
            .child(txt(label, 12., p.fg))
            .child(audit(&id, pick))
    }
    fn input_field(
        &self,
        k: &'static str,
        label: &str,
        v: String,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let e = cx.entity();
        let id = format!("hifi-profile-{k}");
        let input = BohrInput::new(SharedString::from(id.clone()), v)
            .max_length(if k == "name" { 100 } else { 12 })
            .on_change(move |v, _, cx| {
                e.update(cx, |s, cx| {
                    let value = match k {
                        "name" => Value::String(v),
                        "outputConfig.preferredBufferSize" => match v.parse::<u32>() {
                            Ok(n) if n <= 2048 => n.into(),
                            _ => {
                                s.error = "缓冲帧数应为 0 至 2048".into();
                                cx.notify();
                                return;
                            }
                        },
                        "volumeCeiling" => match v.parse::<u32>() {
                            Ok(n) if n <= 100 => json!(f64::from(n) / 100.),
                            _ => {
                                s.error = "软件音量上限应为 0 至 100%".into();
                                cx.notify();
                                return;
                            }
                        },
                        _ => match v.parse::<f64>() {
                            Ok(n) if (0.0..=1.0).contains(&n) => json!(n),
                            _ => {
                                s.error = "交叉馈送强度应为 0 至 1".into();
                                cx.notify();
                                return;
                            }
                        },
                    };
                    s.set_draft(k, value, cx)
                })
            });
        col()
            .gap(px(6.))
            .child(txt(label, 12., p.fg))
            .child(audit(&id, input))
    }
    fn check_field(
        &self,
        key: &'static str,
        title: &'static str,
        on: bool,
        enabled: bool,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = format!("hifi-profile-{key}");
        audit(
            &id,
            row()
                .id(SharedString::from(id.clone()))
                .role(gpui::Role::CheckBox)
                .aria_label(title)
                .aria_toggled(on.into())
                .focusable()
                .tab_stop(enabled)
                .min_h(px(18.))
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(p.fg)
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .focus_visible(|s| s.bg(p.primary_soft))
                        .on_click(
                            cx.listener(move |s, _, _, cx| s.set_draft(key, (!on).into(), cx)),
                        )
                        .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, window, cx| {
                            if e.keystroke.key == "space" && !e.keystroke.modifiers.modified() {
                                cx.stop_propagation();
                                window.prevent_default();
                                if !e.is_held {
                                    s.set_draft(key, (!on).into(), cx);
                                }
                            }
                        }))
                })
                .child(
                    div()
                        .size(px(12.))
                        .flex_shrink_0()
                        .rounded(px(2.))
                        .border_1()
                        .border_color(if on { p.primary } else { p.card_border })
                        .when(!enabled, |d| d.opacity(0.5))
                        .when(on, |d| {
                            d.bg(p.primary)
                                .child(prime_icon("check", px(10.), p.on_accent))
                        }),
                )
                .child(title),
        )
    }
    fn editor(
        &self,
        d: &NamedProfile,
        state: &ProfileSnapshot,
        columns: u16,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let value = serde_json::to_value(d).unwrap_or_default();
        let mut root = div()
            .min_w_0()
            .grid()
            .grid_cols(columns)
            .gap(px(12.))
            .py(px(16.));
        root = root.child(
            self.input_field("name", "档案名称", d.name.clone(), p, cx)
                .col_span_full(),
        );
        let mut devices: Vec<(String, String)> =
            twilight_core::tae::types::device_options_for_output(&d.backend, &state.devices)
                .into_iter()
                .filter_map(|v| {
                    let id = twilight_core::playback::output_profiles::stable(&v);
                    (!id.is_empty()).then(|| (id.to_string(), v.label.clone()))
                })
                .collect();
        if !d.stable_device_id.is_empty()
            && !devices.iter().any(|(id, _)| id == &d.stable_device_id)
        {
            devices.insert(
                0,
                (
                    d.stable_device_id.clone(),
                    format!("未连接 · {}", d.stable_device_id),
                ),
            );
        }
        devices.insert(0, (String::new(), "请选择设备".into()));
        let mut scenes = vec![(String::new(), "按设备与内容规则选择".into())];
        scenes.extend(state.scenes.clone());
        if let Some(id) = d.dsp_scene_id.as_ref().filter(|id| !id.is_empty())
            && !scenes.iter().any(|(existing, _)| existing == id)
        {
            scenes.push((id.clone(), "场景已删除".into()));
        }
        for (k, title, opts) in [
            (
                "backend",
                "输出后端",
                choices(&[
                    ("wasapi", "WASAPI"),
                    ("asio", "ASIO"),
                    ("coreaudio", "CoreAudio"),
                    ("alsa", "ALSA"),
                ]),
            ),
            ("stableDeviceId", "绑定设备", devices),
            (
                "outputConfig.routingMode",
                "声道路由",
                choices(&[
                    ("auto", "Auto"),
                    ("stereo", "Stereo"),
                    ("stereo-to-5.1", "Stereo → 5.1"),
                    ("stereo-to-7.1", "Stereo → 7.1"),
                    ("mono-to-stereo", "Mono → Stereo"),
                    ("mono-to-multichannel", "Mono → Multichannel"),
                ]),
            ),
            ("dspSceneId", "DSP 场景", scenes),
            (
                "outputStage.targetSampleRate",
                "输出采样率",
                std::iter::once(("device".to_string(), "Device".to_string()))
                    .chain(
                        [44100, 48000, 88200, 96000, 176400, 192000]
                            .into_iter()
                            .map(|n| (n.to_string(), format!("{} kHz", f64::from(n) / 1000.))),
                    )
                    .collect(),
            ),
            (
                "outputStage.resamplerQuality",
                "重采样质量（SRC）",
                choices(&[
                    ("native", "Native"),
                    ("high", "High"),
                    ("ultra", "Ultra"),
                    ("soxrHq", "SoX HQ（需运行时验证）"),
                    ("soxrVhq", "SoX VHQ（需运行时验证）"),
                ]),
            ),
            (
                "outputStage.dither",
                "量化抖动（Dither）",
                choices(&[
                    ("off", "Off"),
                    ("tpdf", "TPDF"),
                    ("highpassTpdf", "High-pass TPDF"),
                    ("noiseShaped", "Noise-shaped"),
                ]),
            ),
            (
                "processing.dsdOutputMode",
                "DSD 输出",
                choices(&[
                    ("auto", "Auto"),
                    ("pcm", "PCM"),
                    ("dop", "DoP"),
                    ("native", "Native"),
                ]),
            ),
            (
                "processing.dsdRatePolicy",
                "DSD 倍率策略",
                choices(&[
                    ("pcm-fallback", "PCM fallback"),
                    ("exact", "Exact rate"),
                    ("downrate", "DSD downrate"),
                ]),
            ),
        ] {
            root = root.child(self.select_field(k, title, &field_value(&value, k), opts, p, cx));
            if k == "stableDeviceId" {
                root = root.child(self.input_field(
                    "outputConfig.preferredBufferSize",
                    "缓冲帧数（0 为自动）",
                    d.output_config.preferred_buffer_size.to_string(),
                    p,
                    cx,
                ))
            }
            if k == "outputConfig.routingMode" {
                root = root.child(self.input_field(
                    "volumeCeiling",
                    "软件音量上限 (%)",
                    (100. * d.volume_ceiling).round().to_string(),
                    p,
                    cx,
                ))
            }
        }
        for (k, title) in [
            ("exclusiveMode", "独占模式"),
            ("processing.dspEnabled", "启用 DSP"),
            ("processing.directMode", "直通（跳过 DSP）"),
            ("processing.eqEnabled", "启用均衡器"),
            ("processing.convolverEnabled", "启用卷积器"),
            ("processing.crossfeedEnabled", "启用耳机交叉馈送"),
        ] {
            let on = field_value(&value, k) == "true";
            let enabled = !self.busy
                && (k != "processing.dspEnabled" || !d.processing.direct_mode)
                && (k != "exclusiveMode"
                    || matches!(
                        d.backend,
                        twilight_core::tae::types::OutputBackend::Wasapi
                            | twilight_core::tae::types::OutputBackend::Coreaudio
                    ));
            root = root.child(self.check_field(k, title, on, enabled, p, cx))
        }
        root = root.child(self.input_field(
            "processing.crossfeedStrength",
            "交叉馈送强度",
            d.processing.crossfeed_strength.to_string(),
            p,
            cx,
        ));
        root = root.child(self.select_field(
            "processing.volumeNormalization",
            "响度处理",
            &field_value(&value, "processing.volumeNormalization"),
            choices(&[
                ("off", "关闭"),
                ("track", "曲目 ReplayGain"),
                ("album", "专辑 ReplayGain"),
                ("loudnorm", "测量响度（Loudnorm）"),
            ]),
            p,
            cx,
        ));
        root = root.child(
            self.check_field(
                "autoApply",
                "绑定设备重新连接时自动应用（仅唯一稳定 ID 匹配）",
                d.auto_apply,
                !self.busy,
                p,
                cx,
            )
            .col_span_full(),
        );
        root = root.child(txt(
            "软件音量上限不代表硬件音量或声压保证。应用时保留当前音量，超过上限才降低。DSP 场景保持引用，场景编辑会影响后续应用。",
            12., p.fg_muted,
        ).line_height(px(19.2)).col_span_full());
        if field_value(&value, "processing.dsdRoute.enabled") == "true" {
            let r_backend = field_value(&value, "processing.dsdRoute.backend");
            let r_device = field_value(&value, "processing.dsdRoute.device");
            root = root.child(audit(
                "hifi-profile-dsd-route",
                txt(
                    format!(
                        "同时恢复已有 DSD 独立路由：{} · {}。可先在播放设置中调整后重新从当前配置创建。",
                        if r_backend.is_empty() { "跟随主后端" } else { &r_backend },
                        if r_device.is_empty() { "跟随主设备" } else { &r_device },
                    ),
                    12.,
                    p.fg_muted,
                ),
            ).col_span_full());
        }
        let mut validated = d.clone();
        let can = validated.validate().is_ok()
            && d.output_config.preferred_buffer_size <= 2048
            && self.error.is_empty();
        root.child(
            row()
                .col_span_full()
                .gap(px(8.))
                .child(btn(
                    "hifi-profile-save",
                    "保存档案",
                    can && !self.busy,
                    false,
                    p,
                    cx.listener(|s, _, _, cx| {
                        if let Some(v) = s.draft.clone() {
                            s.edit_op(
                                ProfileEdit::Save(Box::new(v)),
                                "档案已保存，选择应用后生效".into(),
                                true,
                                cx,
                            )
                        }
                    }),
                ))
                .child(btn(
                    "hifi-profile-cancel",
                    "取消",
                    !self.busy,
                    false,
                    p,
                    cx.listener(|s, _, _, cx| {
                        s.draft = None;
                        s.menu = None;
                        s.error.clear();
                        cx.notify()
                    }),
                )),
        )
    }
}
impl Render for OutputExtras {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &cx.global::<ActiveThemeState>().palette.clone();
        let b = &self.bridge;
        let mut bridge = col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.card_border)
            .child(
                row()
                    .justify_between()
                    .child(col().child(bold("Core 与输出桥", 15., p.fg)).child(txt(
                        if b.hosting {
                            "接收模式 · 本机 DSP 不叠加处理"
                        } else {
                            "主会话 · 选择声音的出口"
                        },
                        12.,
                        p.fg_muted,
                    )))
                    .child(bold(
                        if b.hosting {
                            if b.receiving {
                                "正在接收"
                            } else {
                                "等待 Core"
                            }
                        } else if b.selected {
                            if b.connected {
                                "已连接"
                            } else {
                                "连接中断"
                            }
                        } else {
                            "本机输出"
                        },
                        12.,
                        if b.connected { p.primary } else { p.fg_muted },
                    )),
            );
        let mut outputs = row().gap(px(6.)).flex_wrap().child(btn(
            "hifi-bridge-local",
            "此电脑",
            !self.busy && b.selected && b.group.is_none(),
            !b.selected,
            p,
            cx.listener(|s, _, _, cx| s.select_bridge(false, cx)),
        ));
        if let Some(peer) = &b.peer {
            outputs = outputs.child(btn(
                "hifi-bridge-peer",
                format!("{peer}{}", if b.connected { "" } else { " · 重新连接" }),
                !self.busy && !b.connected,
                b.selected,
                p,
                cx.listener(|s, _, _, cx| s.select_bridge(true, cx)),
            ))
        }
        if !b.hosting {
            bridge = bridge.child(outputs);
        }
        if !b.error.is_empty() {
            bridge = bridge.child(txt(&b.error, 12., p.danger))
        }
        if b.group.is_some() {
            bridge = bridge.child(txt(
                "主输出已加入同步组。请使用组控制；重连不会自动播放。",
                12.,
                p.fg_muted,
            ))
        }
        bridge = bridge.child(btn(
            "hifi-bridge-path",
            format!(
                "{}　信号链　{}",
                if self.path_open { "▾" } else { "▸" },
                if b.selected {
                    "Core → TLS → Bridge → DAC"
                } else {
                    "Core → 本机输出"
                }
            ),
            true,
            false,
            p,
            cx.listener(|s, _, _, cx| {
                s.path_open = !s.path_open;
                cx.notify()
            }),
        ));
        if self.path_open {
            for (k, v) in &self.local_path {
                if !b.selected || k != "本机输出" {
                    bridge = bridge.child(
                        row()
                            .justify_between()
                            .child(txt(k, 12., p.fg_muted))
                            .child(txt(v, 12., p.fg)),
                    )
                }
            }
            if let Some(f) = &b.receiver {
                bridge = bridge.child(txt(
                    format!(
                        "TLS · {} Hz · {} 声道　{}",
                        f.sample_rate, f.channels, f.device_name
                    ),
                    12.,
                    p.fg,
                ));
            }
        }
        if self.mode == Mode::Manage {
            bridge = bridge.child(self.management_view(p, cx));
        }
        let mut panel = col()
            .gap(px(10.))
            .p(px(20.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.card_border);
        let active = self
            .state
            .as_ref()
            .and_then(|s| {
                s.state
                    .named
                    .iter()
                    .find(|p| Some(&p.id) == s.state.active_profile_id.as_ref())
            })
            .map(|p| format!(" · {}", p.name))
            .unwrap_or_default();
        panel = panel.child(audit(
            "hifi-device-profiles",
            row()
                .id("hifi-device-profiles")
                .w_full()
                .gap(px(7.))
                .h(px(28.))
                .cursor_pointer()
                .on_click(cx.listener(|s, _, _, cx| {
                    s.open = !s.open;
                    if s.open {
                        s.read(cx)
                    }
                    cx.notify()
                }))
                .child(prime_icon("sliders-h", px(14.), p.primary))
                .child(bold(format!("设备档案{active}"), 14., p.fg))
                .child(div().flex_1())
                .child(prime_icon(
                    if self.open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    px(12.),
                    p.fg_muted,
                )),
        ));
        if self.open {
            panel = panel.child(txt(
                format!(
                    "一次应用设备、输出策略、软件音量上限和 DSP 场景。{}",
                    self.state
                        .as_ref()
                        .map(|s| format!(
                            "当前软件音量上限 {}%。",
                            (s.state.volume_ceiling * 100.).round()
                        ))
                        .unwrap_or_default()
                ),
                12.,
                p.fg_muted,
            ));
            if self.mode != Mode::Manage && !self.feedback.is_empty() {
                panel = panel.child(txt(&self.feedback, 13., p.fg));
            }
            if let Some(st) = &self.state {
                if !st.warning.is_empty() {
                    panel = panel.child(txt(&st.warning, 12., p.danger))
                }
                panel = panel.child(row().child(btn(
                    "hifi-profile-create",
                    "从当前配置创建",
                    self.draft.is_none() && !self.busy,
                    false,
                    p,
                    cx.listener(|s, _, _, cx| s.begin_draft(None, false, cx)),
                )));
                if let Some(d) = &self.draft {
                    panel = panel.child(self.editor(
                        d,
                        st,
                        if window.viewport_size().width <= px(600.) {
                            1
                        } else {
                            2
                        },
                        p,
                        cx,
                    ))
                } else if st.state.named.is_empty() {
                    panel = panel.child(
                        txt(
                            "还没有设备档案。连接设备后保存当前配置，即可快速切换。",
                            12.,
                            p.fg_muted,
                        )
                        .px(px(16.))
                        .py(px(14.))
                        .rounded(px(12.))
                        .bg(profile_button_bg(p)),
                    )
                }
                for profile in &st.state.named {
                    let id = &profile.id;
                    let is_active = st.state.active_profile_id.as_ref() == Some(id);
                    let device =
                        twilight_core::playback::output_profiles::matching(profile, &st.devices)
                            .first()
                            .map_or("未连接", |v| &v.label)
                            .to_string();
                    let mut card = col()
                        .border_t_1()
                        .border_color(p.card_border)
                        .py(px(12.))
                        .child(txt(
                            format!(
                                "{}{}",
                                profile.name,
                                if is_active { " · 已应用" } else { "" }
                            ),
                            14.,
                            p.fg,
                        ))
                        .child(
                            txt(
                                {
                                    let v = serde_json::to_value(profile).unwrap_or_default();
                                    let src_rate = field_value(&v, "outputStage.targetSampleRate");
                                    let src_label = if src_rate == "device" || src_rate.is_empty() {
                                        "SRC 跟随设备".to_owned()
                                    } else {
                                        format!("SRC {src_rate} Hz")
                                    };
                                    let dsd_mode = field_value(&v, "processing.dsdOutputMode");
                                    let scene_label = profile
                                        .dsp_scene_id
                                        .as_deref()
                                        .filter(|id| !id.is_empty())
                                        .map(|id| {
                                            st.scenes
                                                .iter()
                                                .find(|(sid, _)| sid == id)
                                                .map(|(_, name)| name.as_str())
                                                .unwrap_or("场景已删除")
                                        })
                                        .unwrap_or("按规则选择场景");
                                    let buffer = if profile.output_config.preferred_buffer_size == 0
                                    {
                                        "自动".into()
                                    } else {
                                        profile.output_config.preferred_buffer_size.to_string()
                                    };
                                    let parts = vec![
                                        profile.backend.as_str().to_uppercase(),
                                        device,
                                        if profile.exclusive_mode {
                                            "独占"
                                        } else {
                                            "共享"
                                        }
                                        .into(),
                                        format!(
                                            "{} 帧 / {}",
                                            buffer,
                                            field_value(&v, "outputConfig.routingMode")
                                        ),
                                        format!(
                                            "音量上限 {}%",
                                            (profile.volume_ceiling * 100.).round()
                                        ),
                                        src_label,
                                        format!("DSD {dsd_mode}"),
                                        scene_label.to_owned(),
                                    ];
                                    parts.join(" · ")
                                },
                                12.,
                                p.fg_muted,
                            )
                            .line_height(px(20.4))
                            .mt(px(10.))
                            .mb(px(14.)),
                        );
                    let reason = st.unavailable.get(id);
                    if let Some(reason) = reason {
                        card =
                            card.child(txt(reason, 12., p.danger).line_height(px(19.2)).mb(px(14.)))
                    }
                    let mut bar = row().gap(px(8.)).flex_wrap();
                    for (k, title) in [
                        ("apply", "应用"),
                        ("edit", "编辑"),
                        ("copy", "复制"),
                        ("delete", "删除"),
                    ] {
                        let v = profile.clone();
                        bar = bar.child(btn(
                            format!("hifi-profile-{k}-{id}"),
                            title,
                            !self.busy
                                && (self.draft.is_none() || k == "delete")
                                && (k != "apply" || reason.is_none()),
                            false,
                            p,
                            cx.listener(move |s, _, _, cx| match k {
                                "apply" => s.edit_op(
                                    ProfileEdit::Apply(v.id.clone()),
                                    format!("已应用 {}", v.name),
                                    false,
                                    cx,
                                ),
                                "edit" | "copy" => s.begin_draft(Some(v.clone()), k == "copy", cx),
                                _ => {
                                    s.delete_target = Some(v.id.clone());
                                    cx.notify()
                                }
                            }),
                        ))
                    }
                    card = card.child(bar);
                    if self.delete_target.as_ref() == Some(id) {
                        let id = id.clone();
                        card = card.child(
                            row()
                                .gap(px(6.))
                                .flex_wrap()
                                .child(txt(format!("删除“{}”？当前输出配置将保留。", profile.name), 12., p.fg))
                                .child(btn(
                                    "hifi-profile-delete-confirm",
                                    "确认删除",
                                    !self.busy,
                                    false,
                                    p,
                                    cx.listener(move |s, _, _, cx| {
                                        s.delete_target = None;
                                        s.edit_op(
                                            ProfileEdit::Remove(id.clone()),
                                            "档案已删除".into(),
                                            false,
                                            cx,
                                        )
                                    }),
                                ))
                                .child(btn(
                                    "hifi-profile-delete-cancel",
                                    "取消",
                                    true,
                                    false,
                                    p,
                                    cx.listener(|s, _, _, cx| {
                                        s.delete_target = None;
                                        cx.notify()
                                    }),
                                )),
                        )
                    }
                    panel = panel.child(card)
                }
            } else {
                panel = panel.child(txt("正在读取设备档案…", 13., p.fg_muted))
            }
        }
        let mut all = col()
            .gap(px(10.))
            .when(self.mode != Mode::Presets, |d| d.child(bridge))
            .when(self.mode != Mode::Manage, |d| d.child(panel));
        if !self.error.is_empty() {
            all = all.child(txt(&self.error, 13., p.danger)).child(btn(
                "hifi-profile-refresh",
                "刷新",
                !self.busy,
                false,
                p,
                cx.listener(|s, _, _, cx| {
                    s.error.clear();
                    s.read(cx)
                }),
            ))
        }
        if self.mode == Mode::Manage && !self.feedback.is_empty() {
            all = all.child(txt(&self.feedback, 13., p.fg))
        }
        all
    }
}
