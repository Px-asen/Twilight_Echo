use super::*;
use crate::view_model::{ShellAction, ShellActions};
use gpui::{Context, Div, FontWeight, Hsla, Render, Window, div, prelude::*, px, rgb};
use twilight_ui::icons::prime_icon;
const MONO: &str = "Twilight Deck Mono";
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn text(s: impl Into<String>, sz: f32, color: Hsla) -> Div {
    div()
        .text_size(px(sz))
        .line_height(px(sz * 1.34))
        .text_color(color)
        .child(s.into())
}
fn bold(s: impl Into<String>, sz: f32, color: Hsla) -> Div {
    text(s, sz, color).font_weight(FontWeight::SEMIBOLD)
}
struct Hint(String);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(7.))
            .max_w(px(330.))
            .bg(rgb(0x25272a))
            .text_color(rgb(0xf5f5f5))
            .rounded(px(6.))
            .text_size(px(12.))
            .child(self.0.clone())
    }
}
pub(crate) struct Console<'a> {
    pub locale: AppLocale,
    pub state: &'a HifiPanelState,
    pub actions: &'a ShellActions,
    pub dark: bool,
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub border: Hsla,
    pub volume: f32,
    pub playing_track: bool,
}
impl Console<'_> {
    fn card(&self) -> Div {
        col()
            .w_full()
            .flex_shrink_0()
            .p(px(13.))
            .gap(px(10.))
            .rounded(px(16.))
            .border_1()
            .border_color(self.border)
            .bg(if self.dark {
                Hsla::white().opacity(0.05)
            } else {
                Hsla::white().opacity(0.82)
            })
    }
    fn head(&self, n: &str, title: &str, hint: &str) -> Div {
        row()
            .justify_between()
            .child(
                row()
                    .gap(px(8.))
                    .child(text(n, 9.5, self.accent).font_family(MONO))
                    .child(
                        super::super::hifi_tools::tracked(title, 1.35)
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.ink)
                            .font_family(MONO),
                    ),
            )
            .when(title == "SOURCE", |d| {
                d.child(self.badge(
                    hint,
                    match hint {
                        "DSD" | "HI-RES" | "LOSSLESS" => Tone::Success,
                        "HIGH" => Tone::Warning,
                        _ => Tone::Muted,
                    },
                ))
            })
            .when(title != "SOURCE", |d| d.child(text(hint, 10.5, self.muted)))
    }
    fn well(&self) -> Hsla {
        if self.dark {
            Hsla::white().opacity(0.03)
        } else {
            rgb(0x0f172a).opacity(0.035).into()
        }
    }
    fn tone(&self, tone: Tone) -> Hsla {
        match tone {
            Tone::Success => rgb(if self.dark { 0x34d399 } else { 0x0ea968 }).into(),
            Tone::Warning => rgb(if self.dark { 0xfbbf24 } else { 0xd97706 }).into(),
            Tone::Muted => self.muted,
        }
    }
    fn badge(&self, s: &str, tone: Tone) -> Div {
        let c = self.tone(tone);
        bold(s.to_uppercase(), 9.5, c)
            .font_family(MONO)
            .px(px(8.))
            .py(px(3.))
            .rounded_full()
            .bg(c.opacity(0.09))
            .border_1()
            .border_color(c.opacity(0.25))
    }
    fn node(&self, n: &str, s: &str, tone: Tone) -> Div {
        col()
            .flex_1()
            .py(px(9.))
            .px(px(6.))
            .items_center()
            .gap(px(3.))
            .rounded(px(12.))
            .bg(self.well())
            .border_1()
            .border_color(self.border)
            .child(div().size(px(6.)).rounded_full().bg(self.tone(tone)))
            .child(bold(n, 10., self.ink).font_family(MONO))
            .child(text(s, 8.5, self.muted).font_family(MONO).truncate())
    }
    fn link(&self) -> Div {
        div()
            .w(px(12.))
            .h(px(2.))
            .rounded_full()
            .bg(if self.playing_track {
                self.accent.opacity(0.65)
            } else {
                self.border
            })
    }
    fn met(&self, label: &str, value: &str) -> Div {
        col()
            .flex_1()
            .min_w_0()
            .py(px(10.))
            .px(px(11.))
            .gap(px(4.))
            .rounded(px(11.))
            .bg(self.well())
            .border_1()
            .border_color(self.border)
            .child(
                super::super::hifi_tools::tracked(label, 1.6)
                    .text_size(px(8.5))
                    .line_height(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(self.muted)
                    .font_family(MONO),
            )
            .child(
                text(value, 11., self.ink)
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .font_family(MONO),
            )
    }
    fn spec(&self, label: &str, value: &str) -> Div {
        col()
            .flex_1()
            .py(px(9.))
            .px(px(12.))
            .gap(px(3.))
            .rounded(px(12.))
            .bg(self.well())
            .border_1()
            .border_color(self.border)
            .hover(|s| {
                s.border_color(self.accent.opacity(0.4))
                    .bg(self.accent.opacity(0.08))
            })
            .child(text(label, 10., self.muted))
            .child(bold(value, 16., self.ink).font_family(MONO))
    }
    fn button(
        &self,
        id: &'static str,
        label: &str,
        inner: Div,
        action: ShellAction,
        enabled: bool,
    ) -> gpui::AnyElement {
        let actions = self.actions.clone();
        inner
            .on_children_prepainted(move |r, _, cx| twilight_ui::audit::record(id.into(), r, cx))
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label.to_owned())
            .focusable()
            .tab_stop(enabled)
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.opacity(0.82))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        actions.dispatch(&action)
                    })
            })
            .when(!enabled, |d| d.opacity(0.5))
            .into_any_element()
    }
    fn quick(
        &self,
        id: &'static str,
        label: &str,
        icon: &'static str,
        key: Switch,
        on: bool,
        enabled: bool,
    ) -> gpui::AnyElement {
        let c = if on { self.accent } else { self.muted };
        let d = row()
            .flex_1()
            .px(px(9.))
            .h(px(36.))
            .gap(px(5.))
            .rounded(px(10.))
            .bg(if on { c.opacity(0.12) } else { self.well() })
            .border_1()
            .border_color(if on { c.opacity(0.38) } else { self.border })
            .child(div().size(px(5.)).rounded_full().bg(c))
            .child(prime_icon(icon, px(14.), c))
            .child(text(label, 11.5, self.ink).flex_1().truncate())
            .child(bold(if on { "ON" } else { "OFF" }, 9., c).font_family(MONO));
        self.button(
            id,
            label,
            d,
            ShellAction::SignalSwitch(key, !on),
            enabled && !self.state.signal.pending && self.state.tools_enabled,
        )
    }
    fn action(
        &self,
        id: &'static str,
        icon: &'static str,
        name: &str,
        sub: &str,
        action: ShellAction,
    ) -> gpui::AnyElement {
        self.button(
            id,
            name,
            row()
                .flex_1()
                .gap(px(6.))
                .p(px(10.))
                .rounded(px(12.))
                .bg(self.well())
                .border_1()
                .border_color(self.border)
                .child(prime_icon(icon, px(16.), self.muted))
                .child(
                    col()
                        .flex_1()
                        .child(bold(name, 12., self.ink).truncate())
                        .child(text(sub, 10., self.muted).truncate()),
                ),
            action,
            true,
        )
    }
    pub(crate) fn render(&self) -> gpui::AnyElement {
        let is_en = self.locale == AppLocale::EnUs;
        let h = self.state;
        let s = &h.signal;
        let depth = if h.bit_depth == 0 {
            "—".into()
        } else {
            format!("{} bit", h.bit_depth)
        };
        let dsp = if s.engaged {
            "ENGAGED"
        } else if s.dsp {
            "STANDBY"
        } else {
            "BYPASS"
        };
        let mut chips = row().flex_wrap().gap(px(6.));
        for (i, chip) in h.chips.iter().enumerate() {
            let hint = chip.tooltip.clone().unwrap_or_else(|| chip.label.clone());
            chips = chips.child(
                self.badge(&chip.label, chip.tone)
                    .id(("signal-chip", i))
                    .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into()),
            );
        }
        let path = self
            .card()
            .child(self.head("01", "SIGNAL PATH", if is_en { "Live Chain" } else { "实时链路" }))
            .child(
                row()
                    .gap(px(6.))
                    .child(self.node("SRC", &format!("{} · {depth}", h.codec), Tone::Success))
                    .child(self.link())
                    .child(self.node(
                        "DSP",
                        dsp,
                        if s.engaged {
                            Tone::Warning
                        } else {
                            Tone::Muted
                        },
                    ))
                    .child(self.link())
                    .child(self.node(
                        "OUT",
                        &s.out_node,
                        if !self.playing_track {
                            Tone::Muted
                        } else if s.reason.is_empty() {
                            Tone::Success
                        } else {
                            Tone::Warning
                        },
                    )),
            )
            .child(chips)
            .when(!h.output_chain_summary.is_empty(), |d| {
                d.child(
                    text(&h.output_chain_summary, 10.5, self.muted)
                        .line_height(px(16.3))
                        .font_family(MONO)
                        .px(px(10.))
                        .py(px(8.))
                        .border_1()
                        .border_color(self.border)
                        .rounded(px(10.))
                        .bg(self.well()),
                )
            })
            .when(!s.reason.is_empty(), |d| {
                d.child(text(&s.reason, 11., self.tone(Tone::Warning)))
            })
            .when(!s.explanation.is_empty(), |d| {
                d.child(text(&s.explanation, 11., self.muted))
            })
            .when(!s.fix.is_empty(), |d| {
                d.child(
                    row()
                        .items_start()
                        .gap(px(5.))
                        .child(prime_icon("wrench", px(11.), self.accent))
                        .child(text(&s.fix, 11., self.accent).flex_1()),
                )
            })
            .when(!s.raw.is_empty(), |d| {
                d.child(
                    div().text_color(self.muted).child(twilight_ui::overlays::TechnicalDetails {
                        id: "signal-details",
                        text: s.raw.clone(),
                    }),
                )
            });
        let vol = (self.volume * 100.).round() as i32;
        let unity = self.volume >= 0.999;
        let path = path.when(!unity || s.reason_code == "volume_not_unity", |d| {
            let why = if s.reason_code == "volume_not_unity" {
                if is_en {
                    "Software volume is not 100%; bit-perfect requires Unity".into()
                } else {
                    "软件音量不是 100%，bit-perfect 需要 Unity".into()
                }
            } else if is_en {
                format!("Current {vol}%; default 70% protects hearing; bit-perfect requires Unity (100%)")
            } else {
                format!("当前 {vol}%；默认 70% 保护听感；bit-perfect 需 Unity（100%）")
            };
            let c = self.tone(Tone::Warning);
            d.child(
                row()
                    .gap(px(8.))
                    .p(px(10.))
                    .border_1()
                    .rounded(px(12.))
                    .border_color(c.opacity(0.3))
                    .bg(c.opacity(0.09))
                    .child(
                        col()
                            .flex_1()
                            .child(bold(if is_en { "UNITY VOLUME" } else { "UNITY 音量" }, 11.5, c))
                            .child(text(why, 10.5, self.muted)),
                    )
                    .child(
                        self.button(
                            "hifi-unity-cta",
                            "Unity 100%",
                            row()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(self.border)
                                .px(px(9.))
                                .py(px(6.))
                                .child(bold("Unity 100%", 11.5, self.ink)),
                            ShellAction::SetVolumeUnity,
                            !unity,
                        ),
                    ),
            )
        });
        let tele = self
            .card()
            .child(self.head("02", "TELEMETRY", if is_en { "Latency · Diagnostics" } else { "延迟 · 诊断" }))
            .child(
                row()
                    .items_start()
                    .gap(px(8.))
                    .child(self.met("LATENCY", &h.output_latency_text))
                    .child(self.met("DIAGNOSTICS", &s.diagnostics)),
            )
            .when(!s.dsd.is_empty(), |d| {
                d.child(text(&s.dsd, 10.5, self.muted))
            });
        let khz = if h.sample_rate_hz > 0 {
            format!("{} kHz", h.sample_rate_hz as f64 / 1000.)
        } else {
            "—".into()
        };
        let bps = if h.bitrate_kbps > 0 {
            format!("{} kbps", h.bitrate_kbps)
        } else {
            "—".into()
        };
        let source = self
            .card()
            .child(self.head("03", "SOURCE", &h.source_tier))
            .child(
                row()
                    .gap(px(8.))
                    .child(self.spec(if is_en { "Format" } else { "格式" }, &h.codec))
                    .child(self.spec(if is_en { "Sample Rate" } else { "采样率" }, &khz)),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(self.spec(if is_en { "Bit Depth" } else { "位深" }, &depth))
                    .child(self.spec(if is_en { "Bitrate" } else { "码率" }, &bps)),
            )
            .child(text(
                if is_en {
                    format!("Source · {}", h.source_label)
                } else {
                    format!("来源 · {}", h.source_label)
                },
                11.,
                self.muted,
            ));
        let mut chip = row().flex_wrap().gap(px(5.));
        if s.gapless {
            for (yes, label, t) in [
                (h.gapless_active, "Active", Tone::Success),
                (s.preload, "Preload", Tone::Success),
                (!s.gapless_reason.is_empty(), "Blocked", Tone::Warning),
            ] {
                if yes {
                    chip = chip.child(self.badge(label, t))
                }
            }
        }
        let engine = self
            .card()
            .child(self.head("04", "ENGINE", if is_en { "Quick Switches" } else { "快捷开关" }))
            .child(
                row()
                    .gap(px(6.))
                    .child(self.quick(
                        "signal-exclusive",
                        "Exclusive",
                        "lock",
                        Switch::Exclusive,
                        s.exclusive,
                        s.exclusive_available,
                    ))
                    .child(self.quick(
                        "signal-gapless",
                        "Gapless",
                        "forward",
                        Switch::Gapless,
                        s.gapless,
                        true,
                    )),
            )
            .child(
                row()
                    .gap(px(6.))
                    .child(self.quick(
                        "signal-clip",
                        "Clip Guard",
                        "shield",
                        Switch::ClipGuard,
                        s.clip_guard,
                        true,
                    ))
                    .child(self.quick(
                        "signal-dsp",
                        "Master DSP",
                        "sliders-h",
                        Switch::Dsp,
                        s.dsp,
                        true,
                    )),
            )
            .child(chip.child(text(&s.gapless_status, 11., self.muted)))
            .child(text(
                if is_en {
                    "Attempts seamless transitions for matching-format albums; crossfade disables true gapless"
                } else {
                    "同格式专辑连续播放时尝试无缝衔接；crossfade 会关闭 true gapless"
                },
                11.,
                self.muted,
            ))
            .when(!s.error.is_empty(), |d| {
                d.child(text(&s.error, 11., self.tone(Tone::Warning)))
            });
        col()
            .gap(px(10.))
            .child(path)
            .child(tele)
            .child(source)
            .child(engine)
            .child(
                row()
                    .gap(px(8.))
                    .child(self.action(
                        "signal-settings",
                        "cog",
                        if is_en { "Playback Settings" } else { "播放设置" },
                        if is_en { "Output · Cache" } else { "输出 · 缓存" },
                        ShellAction::OpenPlaybackSettings,
                    ))
                    .child(self.action(
                        "signal-eq",
                        "sliders-h",
                        if is_en { "Equalizer" } else { "均衡器" },
                        if is_en { "Full EQ Page" } else { "完整 EQ 页" },
                        ShellAction::OpenEqualizer,
                    ))
                    .child(self.action(
                        "signal-workbench",
                        "sliders-v",
                        if is_en { "DSP Workbench" } else { "DSP 工作台" },
                        if is_en { "Spatial · Decode" } else { "空间 · 解码" },
                        ShellAction::OpenDspSettings,
                    )),
            )
            .into_any_element()
    }
}
