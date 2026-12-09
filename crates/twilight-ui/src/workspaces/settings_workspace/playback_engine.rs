use super::{SettingsPageView, helpers::SectionColors, types::PlaybackSettingsCommand as C};
use crate::controls::{BohrSelect, BohrSwitch, BohrSwitchSize, SelectOption};
use crate::icons::prime_icon;
use gpui::{App, FontWeight, SharedString, Window, div, prelude::*, px, rgb, rgba};
use std::rc::Rc;

impl SettingsPageView {
    fn engine_select(
        &self,
        key: &'static str,
        value: String,
        mut options: Vec<SelectOption>,
    ) -> impl IntoElement {
        if !options.iter().any(|v| v.id == value) {
            options.push(SelectOption::new(value.clone(), value.clone()));
        }
        let toggle = self.actions.on_playback.clone();
        let choose = toggle.clone();
        BohrSelect::new(format!("settings-engine-{key}"), value, options)
            .settings_style()
            .w(px(144.))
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
    fn engine_number(
        &self,
        key: &'static str,
        value: f64,
        bounds: (f64, f64, f64),
        width: f32,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let id = SharedString::from(format!("settings-engine-{key}"));
        let text = value.to_string();
        let editor = window.use_keyed_state(id.clone(), cx, |w, cx| {
            crate::settings_text_input::SettingsTextInput::new(id.to_string(), text.clone(), w, cx)
        });
        let cb = self.actions.on_playback.clone();
        let failure = window.use_keyed_state(
            SharedString::from(format!("settings-engine-{key}-failure")),
            cx,
            |_, _| String::new(),
        );
        let rejected =
            !self.model.playback.error.is_empty() && *failure.read(cx) != self.model.playback.error;
        failure.update(cx, |v, _| *v = self.model.playback.error.clone());
        editor.update(cx, |e, _| {
            if rejected {
                e.restore_confirmed_number(&text);
            }
            let callback = cb.map(|cb| {
                Rc::new(move |v: String, w: &mut Window, cx: &mut App| {
                    if let Ok(value) = v.parse() {
                        cb(C::Number(key.into(), value), w, cx)
                    }
                }) as Rc<dyn Fn(String, &mut Window, &mut App)>
            });
            if key == "asioOutputChannelStart" {
                e.configure_decimal_number(
                    &text,
                    bounds,
                    self.model.playback.pending || !self.model.playback.engine_available,
                    callback,
                )
            } else {
                e.configure_live_decimal_number(
                    &text,
                    bounds,
                    !self.model.playback.engine_available,
                    callback,
                )
            }
            e.set_inline_font_size(14.);
        });
        div()
            .w(px(width))
            .h(px(36.))
            .px(px(8.))
            .border_1()
            .border_color(sc.border_c)
            .rounded(px(10.))
            .bg(sc.inner_bg)
            .text_color(sc.ink)
            .child(editor)
    }
    pub(super) fn playback_engine(
        &self,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let m = &self.model.playback;
        let e = &m.engine;
        let state = window.use_keyed_state("advanced-engine-parameters", cx, |_, cx| {
            (false, None::<u64>, cx.focus_handle().tab_stop(true))
        });
        if self.model.active_anchor.as_deref().is_some_and(|s| {
            matches!(
                s,
                "advanced-engine-parameters"
                    | "buffer-size"
                    | "asio-output-channel-start"
                    | "channel-routing"
                    | "wasapi-push"
                    | "upmix"
            )
        }) && state.read(cx).1 != Some(self.model.anchor_revision)
        {
            state.update(cx, |s, _| {
                s.0 = true;
                s.1 = Some(self.model.anchor_revision);
            });
        }
        let locale = crate::ActiveLocaleState::current(cx);
        let open = state.read(cx).0;
        let focus = state.read(cx).2.clone();
        let mouse = state.clone();
        let keyboard = state.clone();
        let buffer = if e.buffer_frames == 0 {
            crate::l(locale, "自动缓冲", "Auto buffer").into()
        } else {
            e.buffer_frames.to_string()
        };
        let header = div()
            .on_children_prepainted(|b, _, cx| {
                crate::audit::record("settings-advanced-engine".into(), b, cx)
            })
            .id("settings-advanced-engine")
            .track_focus(&focus)
            .role(gpui::Role::Button)
            .aria_label(crate::l(locale, "高级引擎参数", "Advanced Engine Parameters"))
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
                            .child(crate::l(locale, "高级引擎参数", "Advanced Engine Parameters")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(19.2))
                            .text_color(sc.muted)
                            .child(format!("{buffer} · {} · {}", e.routing, m.dsd.mode)),
                    )
                    .when(m.pending || !m.error.is_empty(), |v| {
                        v.child(div().text_size(px(12.)).text_color(rgb(0xfca5a5)).child(
                            if m.pending {
                                crate::l(locale, "正在应用输出参数…", "Applying output settings…").into()
                            } else {
                                m.error.clone()
                            },
                        ))
                    }),
            )
            .child(prime_icon(
                if open { "chevron-up" } else { "chevron-down" },
                px(14.),
                sc.muted,
            ))
            .on_click(move |_, w, cx| {
                mouse.update(cx, |s, _| s.0 = !s.0);
                w.refresh();
            })
            .on_key_down(move |ev, w, cx| {
                if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                    keyboard.update(cx, |s, _| s.0 = !s.0);
                    cx.stop_propagation();
                    w.refresh();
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
            return self.target("advanced-engine-parameters", card.child(self.disclosure("advanced-engine-parameters",None)));
        }
        let columns = if window.viewport_size().width <= px(760.) {
            1
        } else {
            3
        };
        let grid = || {
            div()
                .w_full()
                .grid()
                .grid_cols(columns)
                .gap(px(14.))
                .px(px(20.))
                .pt(px(14.))
                .pb(px(20.))
                .border_t_1()
                .border_color(sc.border_c)
        };
        let field = |label: &str, control: gpui::AnyElement| {
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(7.))
                .text_size(px(11.))
                .line_height(px(15.4))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(sc.muted)
                .child(label.to_owned())
                .child(control)
        };
        let buffers = [0, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768]
            .into_iter()
            .map(|n| {
                SelectOption::new(
                    n.to_string(),
                    if n == 0 { "Auto".into() } else { n.to_string() },
                )
            })
            .collect();
        let mut primary = grid().child(
            self.target(
                "buffer-size",
                field(
                    "Buffer Size",
                    self.engine_select("preferredBufferSize", e.buffer_frames.to_string(), buffers)
                        .into_any_element(),
                ),
            ),
        );
        if m.backend == "asio" {
            primary = primary.child(
                self.target(
                    "asio-output-channel-start",
                    field(
                        crate::l(locale, "ASIO 起始输出通道", "ASIO Start Output Channel"),
                        self.engine_number(
                            "asioOutputChannelStart",
                            e.asio_channel_start as f64,
                            (1., 256., 1.),
                            144.,
                            sc,
                            window,
                            cx,
                        )
                        .into_any_element(),
                    ),
                ),
            );
        }
        let modes = [
            ("auto", "Auto"),
            ("stereo", "Stereo"),
            ("stereo-to-5.1", "Stereo → 5.1"),
            ("stereo-to-7.1", "Stereo → 7.1"),
            ("mono-to-stereo", "Mono → Stereo"),
            ("mono-to-multichannel", "Mono → Multichannel"),
        ]
        .into_iter()
        .map(|(id, label)| SelectOption::new(id, label))
        .collect();
        primary = primary.child(
            self.target(
                "channel-routing",
                field(
                    "Routing",
                    self.engine_select("routingMode", e.routing.clone(), modes)
                        .into_any_element(),
                ),
            ),
        );
        let mut body=div().p(px(16.)).border_t_1().border_color(sc.border_c)
            .child(div().mt(px(4.)).mb(px(16.)).text_size(px(13.)).line_height(px(21.45)).text_color(sc.muted).child(crate::l(locale, "使用专业声卡、独占输出，或需要排查声音问题时展开；日常播放可以保持默认设置。", "Expand for pro audio interfaces, exclusive output, or audio troubleshooting; keep defaults for everyday playback.")))
            .child(div().mb(px(16.)).px(px(14.)).py(px(10.)).border_1().border_color(if sc.dark{rgba(0xf59e0b47)}else{rgb(0xfed7aa)}).rounded(px(10.)).bg(if sc.dark{rgba(0xf59e0b1f)}else{rgb(0xfff7ed)}).text_color(if sc.dark{rgb(0xfbbf24)}else{rgb(0xc2410c)}).text_size(px(12.)).line_height(px(16.8)).font_weight(FontWeight::SEMIBOLD).flex().items_start().gap(px(8.))
                .child(prime_icon("exclamation-triangle",px(12.),rgb(0xf97316)))
                .child(crate::l(locale, "警告：以下参数直接与声卡底层交互，调节不当可能导致音频卡顿、无声或爆音。", "Warning: These parameters interact directly with the audio driver; improper values may cause stutter, silence, or pops.")))
            .child(primary);
        if matches!(e.routing.as_str(), "stereo-to-5.1" | "stereo-to-7.1") {
            let mut upmix = grid();
            for (key, label, value, bounds) in [
                (
                    "upmixCenterGain",
                    "Center Gain",
                    e.center_gain,
                    (0., 2., 0.1),
                ),
                ("upmixLfeGain", "LFE Gain", e.lfe_gain, (0., 2., 0.1)),
                (
                    "upmixLfeLowpassHz",
                    "LFE Lowpass (Hz)",
                    e.lfe_lowpass_hz,
                    (20., 500., 1.),
                ),
                (
                    "upmixSurroundGain",
                    "Surround Gain",
                    e.surround_gain,
                    (0., 2., 0.1),
                ),
                ("upmixSideGain", "Side Gain", e.side_gain, (0., 2., 0.1)),
                (
                    "upmixSurroundDelayMs",
                    "Surround Delay (ms)",
                    e.surround_delay_ms,
                    (0., 100., 0.1),
                ),
            ] {
                upmix = upmix.child(field(
                    label,
                    self.engine_number(key, value, bounds, 56., sc, window, cx)
                        .into_any_element(),
                ));
            }
            body = body.child(self.target("upmix", upmix));
        }
        if m.backend == "wasapi" && m.exclusive {
            let cb = self.actions.on_playback.clone();
            body=body.child(self.target("wasapi-push",div().px(px(16.)).py(px(14.)).flex().items_center().gap(px(24.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).line_height(px(21.)).child(crate::l(locale, "WASAPI 独占推送模式", "WASAPI Exclusive Push Mode")))
                    .child(div().text_size(px(12.)).line_height(px(20.4)).text_color(sc.muted).child(crate::l(locale, "事件驱动不兼容时切换到定时器驱动，可解决部分声卡无声/爆音。", "Switch to timer-driven mode if event-driven is incompatible to fix silence or crackles on some interfaces."))))
                .child(BohrSwitch::new("settings-engine-wasapi-push",e.wasapi_push).size(BohrSwitchSize::Md).settings_style().disabled(m.pending || !m.engine_available)
                    .on_toggle(move|on,w,cx|if let Some(cb)=&cb{cb(C::WasapiPushMode(on),w,cx)}))));
        }
        self.target("advanced-engine-parameters", card.child(self.present("advanced-engine-parameters",body)))
    }
}
