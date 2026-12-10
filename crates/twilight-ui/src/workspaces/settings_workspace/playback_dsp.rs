use super::super::WorkspacePalette;
use super::{
    SettingsPageView,
    helpers::SectionColors,
    types::{DspSetting as D, PlaybackSettingsCommand as C},
};
use crate::{
    controls::{BohrSelect, BohrSlider, BohrSwitch, SelectOption},
    icons::prime_icon,
};
use gpui::{AnyElement, App, FontWeight, Hsla, SharedString, Window, div, prelude::*, px};
use std::rc::Rc;

const DETAILS: &[&str] = &[
    "volume-normalization",
    "replaygain-preamp",
    "replaygain-fallback",
    "replaygain-clip",
    "parametric-eq",
    "crossfeed",
    "crossfeed-delay",
    "crossfeed-cutoff",
    "dsd-rate-policy",
    "sacd-program",
    "fft-capture",
];
const VST: &[&str] = &["vst3-enabled", "vst3-paths", "vst3-catalog"];
type Action = Rc<dyn Fn(&mut Window, &mut App)>;
fn interactive(id: &str, label: &str, disabled: bool, body: gpui::Div, cb: Action) -> AnyElement {
    state_action(id, label, disabled, body, cb, None)
}
fn state_action(
    id: &str,
    label: &str,
    disabled: bool,
    body: gpui::Div,
    cb: Action,
    checked: Option<bool>,
) -> AnyElement {
    let audit = id.to_owned();
    let key = cb.clone();
    body.on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
        .id(SharedString::from(id.to_owned()))
        .role(if checked.is_some() {
            gpui::Role::Switch
        } else {
            gpui::Role::Button
        })
        .when_some(checked, |v, on| v.aria_toggled(on.into()))
        .aria_label(label.to_owned())
        .when(disabled, |v| v.opacity(0.52))
        .when(!disabled, |v| {
            v.focusable()
                .tab_stop(true)
                .cursor_pointer()
                .on_click(move |_, w, cx| cb(w, cx))
                .on_key_down(move |ev, w, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        key(w, cx);
                        cx.stop_propagation()
                    }
                })
        })
        .into_any_element()
}
#[derive(Clone, Copy, PartialEq)]
enum DspButton {
    Soft,
    Accent,
    Preset,
}
fn button(
    id: &str,
    label: &str,
    icon: &str,
    disabled: bool,
    pal: &WorkspacePalette,
    cb: Action,
) -> AnyElement {
    styled_button(id, label, icon, disabled, pal, cb, DspButton::Soft)
}
fn styled_button(
    id: &str,
    label: &str,
    icon: &str,
    disabled: bool,
    pal: &WorkspacePalette,
    cb: Action,
    style: DspButton,
) -> AnyElement {
    let color = if style == DspButton::Accent {
        pal.primary
            .blend(gpui::Hsla::white().opacity(if pal.is_dark { 0.38 } else { 0. }))
    } else {
        pal.fg
    };
    interactive(
        id,
        label,
        disabled,
        div()
            .min_h(px(34.))
            .px(px(13.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .when(style != DspButton::Preset, |d| d.rounded_full())
            .when(style == DspButton::Preset, |d| d.rounded(px(10.)))
            .when(style != DspButton::Accent, |d| {
                d.border_1().border_color(pal.card_border)
            })
            .bg(if style == DspButton::Soft {
                pal.hover_bg
            } else {
                pal.card_bg.opacity(0.)
            })
            .text_color(color)
            .text_size(px(13.))
            .child(prime_icon(icon, px(13.), color))
            .child(label.to_owned()),
        cb,
    )
}
fn title(s: &str) -> gpui::Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(14.))
        .line_height(px(20.))
        .child(s.to_owned())
}
fn mute(s: impl Into<String>, color: impl Into<Hsla>) -> gpui::Div {
    div()
        .text_size(px(12.))
        .line_height(px(19.))
        .text_color(color.into())
        .child(s.into())
}
fn row(
    name: &str,
    why: impl Into<String>,
    control: impl IntoElement,
    sc: &SectionColors,
    narrow: bool,
) -> gpui::Div {
    div()
        .w_full()
        .min_h(px(76.))
        .px(px(16.))
        .py(px(14.))
        .border_b_1()
        .border_color(sc.border_c)
        .flex()
        .gap(px(16.))
        .when(narrow, |d| d.flex_col().items_start())
        .when(!narrow, |d| d.items_center())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(title(name))
                .child(mute(why, sc.muted)),
        )
        .child(control)
}
impl SettingsPageView {
    fn dsp_act(&self, c: C) -> Action {
        let cb = self.actions.on_playback.clone();
        Rc::new(move |w, cx| {
            if let Some(cb) = &cb {
                cb(c.clone(), w, cx)
            }
        })
    }
    fn dsp_switch(
        &self,
        id: &'static str,
        value: bool,
        disabled: bool,
        act: fn(bool) -> D,
        locale: crate::UiLocale,
    ) -> AnyElement {
        let cb = self.actions.on_playback.clone();
        let keyboard = cb.clone();
        let label = match id {
            "settings-dsp-master" => crate::l(locale, "DSP 音效", "DSP Effects"),
            "settings-dsp-eq-switch" => "Parametric EQ",
            "settings-dsp-crossfeed" => crate::l(locale, "耳机交叉馈电", "Headphone Crossfeed"),
            "settings-dsp-clip" => "ReplayGain Clip",
            "settings-dsp-fft" => "FFT Capture",
            "settings-vst-enable" => crate::l(locale, "启用 VST3 宿主", "Enable VST3 Host"),
            _ => crate::l(locale, "卷积脉冲响应", "Convolution IR"),
        };
        div()
            .id(SharedString::from(format!("{id}-switch")))
            .role(gpui::Role::Switch)
            .aria_label(label)
            .aria_toggled(value.into())
            .when(!disabled, |v| {
                v.focusable().tab_stop(true).on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        if let Some(cb) = &keyboard {
                            cb(C::Dsp(act(!value)), w, cx);
                        }
                        cx.stop_propagation();
                    }
                })
            })
            .child(
                BohrSwitch::new(id, value)
                    .size(if id == "settings-dsp-master" {
                        crate::controls::BohrSwitchSize::Lg
                    } else {
                        crate::controls::BohrSwitchSize::Md
                    })
                    .settings_style()
                    .disabled(disabled)
                    .on_toggle(move |on, w, cx| {
                        if let Some(cb) = &cb {
                            cb(C::Dsp(act(on)), w, cx)
                        }
                    }),
            )
            .into_any_element()
    }
    fn dsp_select(
        &self,
        key: &'static str,
        value: &str,
        options: &[(&str, &str)],
        disabled: bool,
    ) -> AnyElement {
        let cb = self.actions.on_playback.clone();
        let choose = cb.clone();
        BohrSelect::new(
            format!("settings-{key}"),
            value.to_owned(),
            options
                .iter()
                .map(|(k, l)| SelectOption::new((*k).to_owned(), (*l).to_owned()))
                .collect(),
        )
        .settings_style()
        .w(px(200.))
        .disabled(disabled)
        .open(self.model.playback.menu.as_deref() == Some(key))
        .on_toggle(move |on, w, cx| {
            if let Some(cb) = &cb {
                cb(C::Menu(key.into(), on), w, cx)
            }
        })
        .on_select(move |v, w, cx| {
            if let Some(cb) = &choose {
                cb(C::Select(key.into(), v.to_string()), w, cx)
            }
        })
        .into_any_element()
    }
    fn dsp_number(
        &self,
        key: &'static str,
        value: f64,
        range: (f64, f64, f64),
        disabled: bool,
        sc: &SectionColors,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = SharedString::from(format!("settings-{key}"));
        let val = value.to_string();
        let editor = w.use_keyed_state(id.clone(), cx, |w, cx| {
            crate::settings_text_input::SettingsTextInput::new(id.to_string(), val.clone(), w, cx)
        });
        let last = w.use_keyed_state(
            SharedString::from(format!("{key}-last-failure")),
            cx,
            |_, _| String::new(),
        );
        let failed =
            !self.model.playback.error.is_empty() && last.read(cx) != &self.model.playback.error;
        last.update(cx, |old, _| *old = self.model.playback.error.clone());
        let cb = self.actions.on_playback.clone();
        editor.update(cx, |e, _| {
            if failed {
                e.restore_confirmed_number(&val);
            }
            e.configure_live_decimal_number(
                &val,
                range,
                disabled,
                cb.map(|f| {
                    Rc::new(move |s: String, w: &mut Window, cx: &mut App| {
                        if let Ok(v) = s.parse() {
                            f(C::Number(key.into(), v), w, cx)
                        }
                    }) as _
                }),
            );
            e.set_inline_font_size(14.);
        });
        div()
            .h(px(34.))
            .w(px(62.))
            .px(px(8.))
            .bg(sc.inner_bg)
            .border_1()
            .border_color(sc.border_c)
            .rounded(px(8.))
            .child(editor)
            .into_any_element()
    }
    fn dsp_disclosure(
        &self,
        id: &'static str,
        name: &str,
        summary: String,
        notice: &str,
        targets: &[&str],
        w: &mut Window,
        cx: &mut App,
        sc: &SectionColors,
    ) -> (gpui::Div, bool) {
        let st = w.use_keyed_state(id, cx, |_, _| (false, None::<u64>));
        if self
            .model
            .active_anchor
            .as_deref()
            .is_some_and(|a| targets.contains(&a))
            && st.read(cx).1 != Some(self.model.anchor_revision)
        {
            st.update(cx, |v, _| *v = (true, Some(self.model.anchor_revision)));
        }
        let open = st.read(cx).0;
        let for_click = st.clone();
        let h = interactive(
            &format!("settings-{id}"),
            name,
            false,
            div()
                .w_full()
                .px(px(16.))
                .py(px(14.))
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(title(name))
                        .child(mute(summary, sc.muted))
                        .when(!notice.is_empty(), |d| d.child(mute(notice, sc.muted))),
                )
                .child(prime_icon(
                    if open { "chevron-up" } else { "chevron-down" },
                    px(14.),
                    sc.muted,
                )),
            Rc::new(move |w, cx| {
                for_click.update(cx, |v, _| v.0 = !v.0);
                w.refresh();
            }),
        );
        (
            div()
                .mt(px(18.))
                .rounded(px(14.))
                .border_1()
                .border_color(sc.border_c)
                .bg(sc.inner_bg)
                .child(self.target(id, h)),
            open,
        )
    }
    pub(super) fn playback_dsp(
        &self,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        w: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model.playback;
        let d = &m.dsp;
        let p = &d.processing;
        let b = |k: &str| p[k].as_bool().unwrap_or(false);
        let txt = |k: &str| p[k].as_str().unwrap_or("");
        let on = b("dspEnabled");
        let unavailable = !m.engine_available || m.pending;
        let inert = unavailable || !on;
        let narrow = w.viewport_size().width <= px(760.);
        let name = std::path::Path::new(txt("convolverIrPath"))
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(crate::l(locale, "未加载", "None loaded"));
        let open_eq = self.actions.on_open_dsp_rack.clone();
        let eq: Action = Rc::new(move |w, cx| {
            if let Some(cb) = &open_eq {
                cb(w, cx)
            }
        });
        let mut body = div()
            .mt(px(24.))
            .w_full()
            .text_color(sc.ink)
            .child(
                self.target(
                    "dsp-master",
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(prime_icon("sliders-v", px(16.), sc.muted))
                                .child(title(crate::l(locale, "DSP 音效", "DSP Effects"))),
                        )
                        .child(self.dsp_switch("settings-dsp-master", on, unavailable, D::Master, locale)),
                ),
            )
            .child(div().mt(px(20.)).flex().child(styled_button(
                "settings-dsp-equalizer",
                crate::l(locale, "打开均衡器", "Open Equalizer"),
                "sliders-h",
                false,
                pal,
                eq.clone(),
                DspButton::Accent,
            )));
        let chain = self.dsp_chain(pal, sc, narrow, unavailable);
        let count = [
            b("eqEnabled"),
            matches!(txt("volumeNormalization"), "track" | "album" | "loudnorm"),
            b("crossfeedEnabled"),
            b("convolverEnabled"),
        ]
        .into_iter()
        .filter(|x| *x)
        .count();
        let meter = |tag: &str, value: &str, detail: &str| {
            div()
                .min_w_0()
                .min_h(px(92.))
                .p(px(18.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .border_1()
                .border_color(sc.border_c)
                .rounded(px(12.))
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.primary)
                        .child(tag.to_uppercase()),
                )
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .child(value.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(sc.muted)
                        .child(detail.to_owned()),
                )
        };
        body = body
            .child(chain)
            .child(
                div()
                    .mt(px(24.))
                    .grid()
                    .grid_cols(if narrow { 1 } else { 3 })
                    .gap(px(12.))
                    .child(meter(
                        "Input",
                        if d.input.is_empty() {
                            crate::l(locale, "待命", "Standby")
                        } else {
                            &d.input
                        },
                        crate::l(locale, "源信号格式", "Source format"),
                    ))
                    .child(meter(
                        "Process",
                        if !on {
                            "Bypass"
                        } else if d.processing_active {
                            crate::l(locale, "正在处理", "Processing")
                        } else {
                            crate::l(locale, "处理链待命", "Chain standby")
                        },
                        &if locale.is_en() {
                            format!("{count} module(s) active")
                        } else {
                            format!("{count} 个模块激活")
                        },
                    ))
                    .child(meter(
                        "Output",
                        if d.output.is_empty() {
                            &m.backend
                        } else {
                            &d.output
                        },
                        if d.output_format.is_empty() {
                            crate::l(locale, "等待音频引擎", "Waiting for audio engine")
                        } else {
                            &d.output_format
                        },
                    )),
            )
            .child(
                div()
                    .mt(px(20.))
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(button(
                        "settings-dsp-ir-pick",
                        &if locale.is_en() {
                            format!("Load IR · {name}")
                        } else {
                            format!("载入 IR · {name}")
                        },
                        "folder-open",
                        inert,
                        pal,
                        self.dsp_act(C::Dsp(D::ChooseIr)),
                    ))
                    .child(button(
                        "settings-dsp-ir-reset",
                        crate::l(locale, "重置", "Reset"),
                        "undo",
                        inert,
                        pal,
                        self.dsp_act(C::Dsp(D::ResetIr)),
                    )),
            )
            .child(
                div().mt(px(18.)).flex().flex_wrap().gap(px(10.)).children(
                    [
                        (
                            "headphone",
                            crate::l(locale, "耳机护耳模式", "Headphone Protection"),
                            "headphones",
                            D::HeadphonePreset,
                        ),
                        ("dynamic", crate::l(locale, "动态增强", "Dynamic Enhance"), "bolt", D::DynamicPreset),
                        ("bypass", crate::l(locale, "DSP 旁路 (DSP Bypass)", "DSP Bypass"), "stop-circle", D::Bypass),
                    ]
                    .into_iter()
                    .map(|(key, label, icon, act)| {
                        styled_button(
                            &format!("settings-dsp-preset-{key}"),
                            label,
                            icon,
                            inert,
                            pal,
                            self.dsp_act(C::Dsp(act)),
                            DspButton::Preset,
                        )
                    }),
                ),
            );
        let details = self.dsp_details(pal, sc, w, cx, count);
        let vst = self.dsp_vst_section(pal, sc, w, cx);
        self.target(
            "dsp",
            body.child(details)
                .child(vst)
                .when(!m.error.is_empty(), |v| {
                    v.child(
                        div()
                            .mt(px(8.))
                            .id("settings-dsp-feedback")
                            .role(gpui::Role::Status)
                            .text_color(pal.danger)
                            .child(m.error.clone()),
                    )
                }),
        )
    }
    fn dsp_chain(
        &self,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        narrow: bool,
        unavailable: bool,
    ) -> gpui::Div {
        let p = &self.model.playback.dsp.processing;
        let b = |key: &str| p[key].as_bool().unwrap_or(false);
        let on = b("dspEnabled");
        let mut chain = div()
            .mt(px(24.))
            .p(px(if narrow { 10. } else { 18. }))
            .py(px(24.))
            .w_full()
            .flex()
            .items_start()
            .rounded(px(16.))
            .border_1()
            .border_color(sc.border_c)
            .bg(if sc.dark {
                gpui::rgb(0x121212)
            } else {
                sc.inner_bg
            });
        for (idx, (key, label, icon, action, enabled)) in [
            ("source", "SOURCE", "file", None, true),
            (
                "eq",
                "EQ",
                "sliders-h",
                Some(D::Eq(!b("eqEnabled"))),
                on && b("eqEnabled"),
            ),
            (
                "crossfeed",
                "CROSSFEED",
                "arrows-h",
                Some(D::Crossfeed(!b("crossfeedEnabled"))),
                on && b("crossfeedEnabled"),
            ),
            (
                "convolver",
                "CONVOLVER",
                "microchip",
                Some(D::Convolver(!b("convolverEnabled"))),
                on && b("convolverEnabled"),
            ),
            ("output", "OUTPUT", "volume-up", None, true),
        ]
        .into_iter()
        .enumerate()
        {
            let color = if enabled { pal.primary } else { pal.fg_muted };
            let muted_edge: Hsla = if sc.dark {
                gpui::rgb(0x3f4a59).into()
            } else {
                pal.card_border
            };
            let sz = if narrow { 32. } else { 44. };
            if idx > 0 {
                chain = chain.child(
                    div()
                        .mt(px(sz / 2.))
                        .flex_1()
                        .h(px(2.))
                        .border_t_2()
                        .border_color(if enabled {
                            pal.primary
                        } else {
                            pal.card_border
                        })
                        .when(!enabled, |v| v.border_dashed()),
                );
            }
            let node = div()
                .w(px(if narrow { 58. } else { 88. }))
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(5.))
                .child(
                    div()
                        .size(px(sz))
                        .rounded_full()
                        .border_2()
                        .when(!enabled, |v| v.border_dashed())
                        .border_color(if enabled { color } else { muted_edge })
                        .bg(if enabled {
                            pal.primary_soft
                        } else {
                            pal.card_bg
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(prime_icon(icon, px(18.), color)),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(15.))
                        .text_color(color)
                        .child(match idx {
                            0 => "INPUT",
                            4 => "DAC",
                            _ if enabled => "ACTIVE",
                            _ => "BYPASS",
                        }),
                )
                .child(
                    div()
                        .text_size(px(if narrow { 9. } else { 11. }))
                        .line_height(px(15.))
                        .text_color(if enabled { pal.fg } else { pal.fg_muted })
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                );
            chain = match action {
                Some(a) => chain.child(state_action(
                    &format!("settings-dsp-node-{key}"),
                    label,
                    unavailable,
                    node,
                    self.dsp_act(C::Dsp(a)),
                    Some(enabled),
                )),
                None => chain.child(node),
            };
        }
        chain
    }
    fn dsp_details(
        &self,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        w: &mut Window,
        cx: &mut App,
        count: usize,
    ) -> gpui::Div {
        let m = &self.model.playback;
        let d = &m.dsp;
        let p = &d.processing;
        let b = |key: &str| p[key].as_bool().unwrap_or(false);
        let n = |key: &str| p[key].as_f64().unwrap_or(0.);
        let txt = |key: &str| p[key].as_str().unwrap_or("");
        let on = b("dspEnabled");
        let unavailable = !m.engine_available || m.pending;
        let inert = unavailable || !on;
        let narrow = w.viewport_size().width <= px(760.);
        let locale = crate::ActiveLocaleState::current(cx);
        let name = std::path::Path::new(txt("convolverIrPath"))
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(crate::l(locale, "未加载", "None loaded"));
        let open_eq = self.actions.on_open_dsp_rack.clone();
        let eq: Action = Rc::new(move |w, cx| {
            if let Some(cb) = &open_eq {
                cb(w, cx)
            }
        });
        let gain = [
            ("off", "Off"),
            ("track", "Track / R128"),
            ("album", "Album / R128"),
            ("loudnorm", "Loudnorm (EBU R128)"),
        ];
        let mode = txt("volumeNormalization");
        let gain_label = gain
            .iter()
            .find(|(k, _)| *k == mode)
            .map_or("Off", |(_, name)| *name);
        let (mut details, open) = self.dsp_disclosure(
            "dsp-details",
            crate::l(locale, "DSP 详细参数", "Detailed DSP Parameters"),
            if locale.is_en() {
                format!("{gain_label} · {count} module(s)")
            } else {
                format!("{gain_label} · {count} 个音效模块")
            },
            if !on {
                crate::l(locale, "DSP 已关闭；开启后可调整详细参数", "DSP is off; enable to adjust detailed parameters")
            } else if mode == "loudnorm" {
                &d.loudnorm
            } else {
                ""
            },
            DETAILS,
            w,
            cx,
            sc,
        );
        let card = |name: &str| div().w_full().child(title(name));
        if open {
            let nr = |name, desc, control| row(name, desc, control, sc, narrow);
            let gain_card=card(crate::l(locale, "响度与增益", "Loudness & Gain")).child(self.target("volume-normalization",row(crate::l(locale, "音量标准化 (ReplayGain / Loudnorm)", "Volume Normalization (ReplayGain / Loudnorm)"),if mode=="loudnorm"{if locale.is_en(){format!("EBU R128 Loudnorm · Uses measured gain on cache hit ({} LUFS / {} dBTP); uses Fallback and measures in background on first play",n("loudnormTargetLufs"),n("loudnormTruePeakCeilingDb"))}else{format!("EBU R128 Loudnorm · 缓存命中用测量增益（{} LUFS / {} dBTP）；首次播放无缓存时用 Fallback 并后台测量",n("loudnormTargetLufs"),n("loudnormTruePeakCeilingDb"))}}else if locale.is_en(){format!("Loudness normalization · {gain_label}")}else{format!("响度归一化 · {gain_label}")},self.dsp_select("dsp.replay",mode,&gain,inert),sc,narrow)))
                .when(mode=="loudnorm"&&!d.loudnorm.is_empty(),|x|x.child(mute(d.loudnorm.clone(),sc.muted)))
                .child(self.target("replaygain-preamp",nr("Preamp",crate::l(locale, "预增益 (dB)", "Preamp gain (dB)"),self.dsp_number("dsp.preamp",n("replayGainPreamp"),(-12.,12.,0.1),!on||!m.engine_available,sc,w,cx))))
                .child(self.target("replaygain-fallback",nr("Fallback Gain",crate::l(locale, "曲目缺少 ReplayGain/R128 标签时使用的增益 (dB)", "Gain used when track lacks ReplayGain/R128 tags (dB)"),self.dsp_number("dsp.fallback",n("replayGainFallback"),(-12.,12.,0.1),!on||!m.engine_available,sc,w,cx))))
                .child(self.target("replaygain-clip",nr("ReplayGain Clip",crate::l(locale, "应用 ReplayGain 后限制到 [-1, 1]，避免标准化造成数字削波。", "Clamp to [-1, 1] after ReplayGain to prevent digital clipping."),self.dsp_switch("settings-dsp-clip",b("replayGainClip"),inert,D::ReplayClip, locale))));
            let strength = (n("crossfeedStrength") * 100.).round();
            let cb = self.actions.on_playback.clone();
            let cross = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div().w(px(80.)).child(
                        BohrSlider::new("settings-dsp-strength-slider", strength, 0., 100.)
                            .disabled(inert)
                            .on_change(move |v, _, w, cx| {
                                if let Some(cb) = &cb {
                                    cb(C::Number("dsp.strength".into(), v), w, cx)
                                }
                            }),
                    ),
                )
                .child(self.dsp_number(
                    "dsp.strength",
                    strength,
                    (0., 100., 1.),
                    !on || !m.engine_available,
                    sc,
                    w,
                    cx,
                ))
                .child("%")
                .child(self.dsp_switch(
                    "settings-dsp-crossfeed",
                    b("crossfeedEnabled"),
                    inert,
                    D::Crossfeed,
                    locale,
                ));
            let space = card(crate::l(locale, "空间与声学", "Space & Acoustics"))
                .child(
                    self.target(
                        "parametric-eq",
                        row(
                            "Parametric EQ",
                            if b("eqEnabled") {
                                format!(
                                    "{} · Preamp {:.1} dB",
                                    if txt("eqMode") == "parametric" {
                                        crate::l(locale, "参数", "Parametric")
                                    } else {
                                        crate::l(locale, "图形", "Graphic")
                                    },
                                    n("eqPreamp")
                                )
                            } else {
                                crate::l(locale, "未启用", "Disabled").into()
                            },
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(self.dsp_switch(
                                    "settings-dsp-eq-switch",
                                    b("eqEnabled"),
                                    inert,
                                    D::Eq,
                                    locale,
                                ))
                                .child(button(
                                    "settings-dsp-open-peq",
                                    crate::l(locale, "打开面板", "Open Panel"),
                                    "sliders-h",
                                    inert,
                                    pal,
                                    eq,
                                )),
                            sc,
                            narrow,
                        ),
                    ),
                )
                .child(self.target(
                    "crossfeed",
                    row(
                        crate::l(locale, "耳机交叉馈电 (Crossfeed)", "Headphone Crossfeed"),
                        crate::l(locale, "减轻耳机声像过宽的“头中效应”。", "Reduce wide-panning \"in-head\" imaging on headphones."),
                        cross,
                        sc,
                        narrow,
                    ),
                ))
                .child(self.target(
                    "crossfeed-delay",
                    nr(
                        "Crossfeed Delay",
                        crate::l(locale, "左右声道串音延迟，范围 0.05-2.0 ms。", "L/R crossfeed delay, range 0.05–2.0 ms."),
                        self.dsp_number(
                            "dsp.delay",
                            n("crossfeedDelayMs"),
                            (0.05, 2., 0.05),
                            !on || !m.engine_available,
                            sc,
                            w,
                            cx,
                        ),
                    ),
                ))
                .child(self.target(
                    "crossfeed-cutoff",
                    nr(
                        "Crossfeed Cutoff",
                        crate::l(locale, "串音低通截止频率，范围 80-4000 Hz。", "Crossfeed low-pass cutoff frequency, range 80–4000 Hz."),
                        self.dsp_number(
                            "dsp.cutoff",
                            n("crossfeedCutoffHz"),
                            (80., 4000., 10.),
                            !on || !m.engine_available,
                            sc,
                            w,
                            cx,
                        ),
                    ),
                ))
                .child(row(
                    crate::l(locale, "卷积脉冲响应 (Convolver) · 高算力消耗", "Convolver (IR) · High CPU Usage"),
                    if locale.is_en() {
                        format!("Load an IR impulse file for spatial effects. Current path: {name}")
                    } else {
                        format!("加载 IR 脉冲文件用于空间音效。当前路径：{name}")
                    },
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(button(
                            "settings-dsp-ir-detail",
                            crate::l(locale, "选择文件", "Choose File"),
                            "folder-open",
                            inert,
                            pal,
                            self.dsp_act(C::Dsp(D::ChooseIr)),
                        ))
                        .child(self.dsp_switch(
                            "settings-dsp-convolver",
                            b("convolverEnabled"),
                            inert,
                            D::Convolver,
                            locale,
                        )),
                    sc,
                    narrow,
                ));
            let decode = card(crate::l(locale, "解码与频谱", "Decoding & Spectrum")).child(
                div()
                    .grid()
                    .grid_cols(if narrow { 1 } else { 2 })
                    .gap(px(14.))
                    .child(
                        div()
                            .child(mute("DSD Mode", sc.muted))
                            .child(self.dsp_select(
                                "dsdOutputMode",
                                txt("dsdOutputMode"),
                                &[
                                    ("auto", "Auto"),
                                    ("pcm", "PCM"),
                                    ("dop", "DoP"),
                                    ("native", "Native"),
                                ],
                                inert,
                            )),
                    )
                    .child(
                        self.target(
                            "dsd-rate-policy",
                            div()
                                .child(mute("DSD Rate Policy", sc.muted))
                                .child(self.dsp_select(
                                    "dsp.dsd-rate",
                                    txt("dsdRatePolicy"),
                                    &[
                                        ("pcm-fallback", "PCM fallback"),
                                        ("exact", "Exact rate"),
                                        ("downrate", "DSD downrate"),
                                    ],
                                    inert,
                                )),
                        ),
                    )
                    .child(
                        self.target(
                            "sacd-program",
                            div()
                                .child(mute("SACD Program", sc.muted))
                                .child(self.dsp_select(
                                    "dsp.sacd",
                                    txt("sacdProgramMode"),
                                    &[
                                        ("auto", "Auto"),
                                        ("stereo", "Stereo"),
                                        ("multichannel", "Multichannel"),
                                    ],
                                    inert,
                                )),
                        ),
                    )
                    .child(
                        self.target(
                            "fft-capture",
                            div().child(mute("FFT Capture", sc.muted)).child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        self.dsp_select(
                                            "dsp.fft",
                                            &n("fftResolution").to_string(),
                                            &[
                                                "64", "128", "256", "512", "1024", "2048", "4096",
                                                "8192",
                                            ]
                                            .map(|s| (s, s)),
                                            inert || !b("fftEnabled"),
                                        ),
                                    )
                                    .child(self.dsp_switch(
                                        "settings-dsp-fft",
                                        b("fftEnabled"),
                                        inert,
                                        D::Fft,
                                        locale,
                                    )),
                            ),
                        ),
                    )
                    .child(
                        div()
                            .child(mute(crate::l(locale, "高解析度处理 (High-Res)", "High-Res Processing"), sc.muted))
                            .child(mute(crate::l(locale, "High-Res 暂不支持手动设置。 · 自动", "High-Res manual configuration is not supported yet. · Auto"), sc.ink)),
                    ),
            );
            details = details.child(self.present("dsp-details",
                div()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .when(!on, |v| v.opacity(0.6))
                    .child(gain_card)
                    .child(space)
                    .child(decode),
            ));
        }else{details=details.child(self.disclosure("dsp-details",None));}
        details
    }
    fn dsp_vst_section(
        &self,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        w: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model.playback;
        let d = &m.dsp;
        let unavailable = !m.engine_available || m.pending;
        let narrow = w.viewport_size().width <= px(760.);
        let summary = if !m.engine_available {
            crate::l(locale, "尚未读取 VST3 目录状态", "VST3 catalog status not loaded yet").into()
        } else if d.vst_entries == 0 {
            crate::l(locale, "尚未发现任何 VST3 模块", "No VST3 modules discovered yet").into()
        } else if locale.is_en() {
            format!(
                "{} module(s) · {} available{}",
                d.vst_entries,
                d.vst_entries - d.vst_quarantined,
                if d.vst_quarantined > 0 {
                    format!(" · {} quarantined", d.vst_quarantined)
                } else {
                    String::new()
                }
            )
        } else {
            format!(
                "共 {} 个模块 · {} 个可用{}",
                d.vst_entries,
                d.vst_entries - d.vst_quarantined,
                if d.vst_quarantined > 0 {
                    format!(" · {} 个已隔离", d.vst_quarantined)
                } else {
                    String::new()
                }
            )
        };
        let (mut vst, open) = self.dsp_disclosure(
            "vst3-settings",
            crate::l(locale, "VST3 插件", "VST3 Plugins"),
            summary.clone(),
            if d.vst_scanning {
                crate::l(locale, "正在扫描插件…", "Scanning plugins…")
            } else {
                ""
            },
            VST,
            w,
            cx,
            sc,
        );
        if open {
            let mut paths = div().flex().flex_col().gap(px(8.));
            for (i, path) in d.vst_roots.iter().enumerate() {
                paths = paths.child(button(
                    &format!("settings-vst-remove-{i}"),
                    path,
                    "times",
                    unavailable,
                    pal,
                    self.dsp_act(C::Dsp(D::RemoveVstRoot(path.into()))),
                ));
            }
            if d.vst_roots.is_empty() {
                paths = paths.child(mute(crate::l(locale, "暂未配置任何搜索目录", "No search folders configured"), sc.muted));
            }
            paths = paths.child(button(
                "settings-vst-add",
                crate::l(locale, "添加目录", "Add Folder"),
                "plus",
                unavailable,
                pal,
                self.dsp_act(C::Dsp(D::ChooseVstRoot)),
            ));
            vst=vst.child(self.present("vst3-settings",div().px(px(18.)).pb(px(18.))
                .child(self.target("vst3-enabled",row(crate::l(locale, "仅当已暂存宿主和扫描组件时启用 VST3 宿主", "Enable VST3 Host when host & scanner components are staged"),crate::l(locale, "允许在 DSP 工作台中加载扫描到的 VST3 效果插件。", "Allow loading scanned VST3 effect plugins in the DSP workbench."),self.dsp_switch("settings-vst-enable",d.vst_enabled,unavailable||!cfg!(all(windows,target_arch="x86_64")),D::VstEnabled, locale),sc,narrow)))
                .when(m.engine_available&&!d.vst_helpers,|v|v.child(mute(crate::l(locale, "本构建未包含 VST3 扫描/宿主组件。开发环境请执行 pnpm run stage:vst3-msvc，或安装完整 Windows 签名包。", "VST3 scanner/host components are not included in this build. Run `pnpm run stage:vst3-msvc` in dev or install the full signed Windows package."),sc.muted)))
                .child(self.target("vst3-paths",row(crate::l(locale, "搜索目录", "Search Folders"),crate::l(locale, "扫描 VST3 模块的目录列表。修改后需重新扫描才会生效。", "Directories scanned for VST3 modules. Rescan after making changes."),paths,sc,narrow)))
                .child(self.target("vst3-catalog",row(crate::l(locale, "插件目录状态", "Plugin Catalog Status"),summary,button("settings-vst-scan",if d.vst_scanning{crate::l(locale, "扫描中…", "Scanning…")}else{crate::l(locale, "重新扫描", "Rescan")},"refresh",unavailable||!d.vst_helpers||!d.vst_enabled,pal,self.dsp_act(C::Dsp(D::RescanVst))),sc,narrow)))));
        }else{vst=vst.child(self.disclosure("vst3-settings",None));}
        vst
    }
}
