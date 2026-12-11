//! The local dashboard's live signal card and its dedicated telemetry dialog.
#[path = "home_signal_data.rs"]
mod data;
pub use data::{RouteNode, SignalSnapshot};
use gpui::{prelude::*, *};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, icons::prime_icon, l};

fn tracked_label(text: &str, size: f32, spacing: f32, color: Hsla) -> Div {
    div()
        .flex()
        .gap(px(spacing))
        .text_size(px(size))
        .line_height(px(size * 1.65))
        .font_weight(FontWeight(800.))
        .text_color(color)
        .children(text.chars().map(|ch| div().child(ch.to_string())))
}

fn signal_glyph(name: &str, color: Hsla) -> AnyElement {
    let glyph = match name {
        "ReplayGain" => "\u{e44a}",
        "参数均衡器" | "Parametric EQ" => "\u{e228}",
        "动态均衡器" | "Dynamic EQ" => "\u{ea9a}",
        "卷积校正" | "Convolver" => "\u{e802}",
        "交叉馈送" | "Crossfeed" => "\u{e2a6}",
        "声道矩阵" | "Channel Matrix" => "\u{e408}",
        "声道校准" | "Channel Strip" => "\u{e434}",
        "低频管理" | "Bass Mgmt" => "\u{e44c}",
        "噪声门" | "Noise Gate" => "\u{e278}",
        "压缩器" | "Compressor" => "\u{e154}",
        "多段压缩" | "Multiband Comp" => "\u{e466}",
        "立体声场" | "Stereo Field" => "\u{e534}",
        "响度轮廓" | "Loudness Contour" => "\u{e450}",
        "真峰值限幅" | "True Peak Limiter" => "\u{e40c}",
        "原生 DSP 插件" | "Native DSP" => "\u{eb5a}",
        "VST3 效果器" | "VST3 Effect" => "\u{e596}",
        "R128 计量" | "R128 Meter" => "\u{e000}",
        "采样率转换" | "Sample Rate Converter" => "\u{e0a0}",
        "整数输出抖动" | "Integer Output Dither" => "\u{e1fc}",
        "终端输出保护" | "Output Safety Clamp" => "\u{e40c}",
        "OUTPUT" => "\u{ea08}",
        "SOURCE" => "\u{e340}",
        "FILE" => "\u{ea20}",
        _ => "\u{e340}",
    };
    div()
        .font_family("Phosphor")
        .text_size(px(16.))
        .line_height(px(17.))
        .text_color(color)
        .child(glyph)
        .into_any_element()
}
struct SignalHint(String);
impl Render for SignalHint {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &ActiveThemeState::for_window(w, cx)
            .unwrap_or_else(|| ActiveThemeState::global(cx))
            .palette;
        div()
            .max_w(px(360.))
            .px(px(9.))
            .py(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.card_border)
            .bg(p.card_bg)
            .text_size(px(12.))
            .text_color(p.fg)
            .child(self.0.clone())
    }
}
pub struct SignalPanel {
    pub data: SignalSnapshot,
    pub open: bool,
    pub refresh: bool,
    pub loading: bool,
    pub trigger: FocusHandle,
    pub reload: FocusHandle,
    pub close: FocusHandle,
    pub content_width: f32,
    /// Square, borderless card for the poster home; the rounded card stays the default.
    pub flat: bool,
    route: ScrollHandle,
    nodes: ScrollHandle,
}
/// Dialog layer mounts at the existing page-overlay elevation (below the title and player bars).
pub struct SignalLayer(pub Entity<SignalPanel>);
impl SignalLayer {
    pub fn new(panel: Entity<SignalPanel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&panel, |_, _, cx| cx.notify()).detach();
        Self(panel)
    }
}
impl Render for SignalLayer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.0.read(cx).open {
            self.0.update(cx, |v, cx| v.overlay(w, cx))
        } else {
            div().into_any_element()
        }
    }
}
impl SignalPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            data: SignalSnapshot::from_native(&serde_json::Value::Null),
            open: false,
            refresh: true,
            loading: false,
            trigger: cx.focus_handle(),
            reload: cx.focus_handle(),
            close: cx.focus_handle(),
            content_width: 0.,
            flat: false,
            route: ScrollHandle::new(),
            nodes: ScrollHandle::new(),
        }
    }
    fn show(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.refresh = true;
        self.route.set_offset(point(px(0.), px(0.)));
        self.nodes.set_offset(point(px(0.), px(0.)));
        // Match the source dialog's first enabled control.
        if self.loading {
            self.close.focus(w, cx);
        } else {
            self.reload.focus(w, cx);
        }
        cx.notify();
    }
    pub fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.trigger.focus(w, cx);
        cx.notify();
    }
    pub fn update_data(&mut self, data: SignalSnapshot, cx: &mut Context<Self>) {
        let was_loading = self.loading;
        self.loading = false;
        if self.data != data || (self.open && was_loading) {
            self.data = data;
            cx.notify();
        }
    }
    pub fn focus_label(&self, w: &Window) -> &'static str {
        if self.trigger.is_focused(w) {
            "card"
        } else if self.reload.is_focused(w) {
            "refresh"
        } else if self.close.is_focused(w) {
            "close"
        } else {
            "other"
        }
    }
    pub fn overlay(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let t = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| ActiveThemeState::global(cx));
        let ink = t.tokens.color("color.neutral.900");
        let quiet = t.tokens.color("color.neutral.500");
        let line = t.tokens.color("surface.cardBorder");
        let card = t.tokens.color("surface.card");
        let accent = t.tokens.color("color.primary.500");
        let base = t.tokens.color("color.neutral.50");
        let d = &self.data;
        let label = |s: String, sz: f32, col: Hsla| {
            div()
                .text_size(px(sz))
                .line_height(px(sz * 1.65))
                .font_weight(FontWeight::MEDIUM)
                .text_color(col)
                .child(s)
        };
        let width = w.viewport_size().width.as_f32();
        let height = w.viewport_size().height.as_f32();
        let margin = (width * 0.03).clamp(16., 44.);
        let dialog_width = (width - margin * 2.).min(1080.);
        let slim = dialog_width < 760.;
        let dark = t.tone == twilight_theme::ThemeTone::Dark;
        let subtle: Hsla = if dark {
            rgb(0x202227).into()
        } else {
            rgb(0xf8f9fb).into()
        };
        let live_ink: Hsla = if d.processing {
            if dark {
                rgb(0x5ce293).into()
            } else {
                rgb(0x11a34d).into()
            }
        } else {
            quiet
        };
        let live = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .px(px(13.))
            .py(px(8.))
            .border_1()
            .border_color(live_ink.opacity(0.32))
            .bg(live_ink.opacity(0.095))
            .rounded_full()
            .child(div().size(px(7.)).rounded_full().bg(live_ink))
            .child(label(d.status.clone(), 12., live_ink).font_weight(FontWeight::SEMIBOLD));
        let mut header = div()
            .h(px(84.))
            .flex_shrink_0()
            .flex()
            .items_start()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pt(px(8.))
                    .flex()
                    .flex_col()
                    .child(tracked_label("LIVE SIGNAL PATH", 10.5, 2.94, quiet))
                    .child(
                        label(
                            l(locale, "实时 DSP 输出线路", "Live DSP Output Chain").into(),
                            24.,
                            ink,
                        )
                        .line_height(px(28.32))
                        .mt(px(8.))
                        .font_weight(FontWeight(850.)),
                    )
                    .child(label(format!("{} · {}", d.scene, d.device), 12.5, quiet).mt(px(4.))),
            )
            .child(live);
        for (id, name, icon, handle) in [
            (
                "home-signal-refresh",
                l(locale, "刷新线路", "Refresh Chain"),
                "refresh",
                &self.reload,
            ),
            (
                "home-signal-close",
                l(locale, "关闭", "Close"),
                "times",
                &self.close,
            ),
        ] {
            let disabled = id == "home-signal-refresh" && self.loading;
            header = header.child(
                div()
                    .on_children_prepainted(move |b, _, cx| {
                        twilight_ui::audit::record(id.into(), b, cx)
                    })
                    .id(id)
                    .role(Role::Button)
                    .aria_label(name)
                    .track_focus(handle)
                    .tab_stop(!disabled)
                    .when(disabled, |d| d.opacity(0.48))
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(line)
                    .bg(base.opacity(0.60))
                    .rounded_full()
                    .cursor_pointer()
                    .focus_visible(|s| s.border_color(accent))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if disabled {
                            return;
                        }
                        if id == "home-signal-close" {
                            this.dismiss(w, cx)
                        } else {
                            this.refresh = true;
                            cx.notify()
                        }
                    }))
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                            w.prevent_default();
                            cx.stop_propagation();
                            if disabled {
                                return;
                            }
                            if id == "home-signal-close" {
                                this.dismiss(w, cx)
                            } else {
                                this.refresh = true;
                                cx.notify()
                            }
                        }
                    }))
                    .child(prime_icon(icon, px(15.), ink)),
            );
        }
        let endpoint = |title: &str, value: &str, is_output: bool| {
            div()
                .min_w_0()
                .flex_1()
                .px(px(18.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(signal_glyph(
                            if is_output { "OUTPUT" } else { "FILE" },
                            quiet,
                        ))
                        .child(label(title.into(), 10.5, quiet).font_weight(FontWeight(800.))),
                )
                .child(
                    label(
                        value.into(),
                        13.5,
                        if is_output {
                            t.tokens.color("--te-accent-cyan")
                        } else {
                            ink
                        },
                    )
                    .font_weight(FontWeight::BOLD),
                )
        };
        let formats = div()
            .h(px(79.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .border_1()
            .border_color(line)
            .bg(subtle)
            .rounded(px(14.))
            .child(endpoint(
                l(locale, "播放源", "Source"),
                &d.source_full,
                false,
            ))
            .child(prime_icon("arrow-right", px(14.), quiet))
            .child(endpoint(
                l(locale, "实际输出", "Actual Output"),
                &d.output_full,
                true,
            ));
        let route_tile =
            |short: String, title: String, details: String, state: String, kind: &str| {
                let endpoint = kind == "end";
                let disabled = matches!(kind, "disabled" | "bypassed");
                let live = kind == "active";
                div()
                    .flex_shrink_0()
                    .min_w(px(168.))
                    .whitespace_nowrap()
                    .h(px(132.))
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(px(15.))
                    .border_1()
                    .when(endpoint, |d| d.border_dashed())
                    .border_color(if live { accent.opacity(0.38) } else { line })
                    .bg(if live {
                        accent.opacity(0.12)
                    } else if endpoint {
                        card
                    } else {
                        subtle
                    })
                    .when(disabled, |d| d.opacity(0.55))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(5.))
                            .child(
                                div()
                                    .size(px(32.))
                                    .rounded(px(9.))
                                    .bg(if live {
                                        accent.opacity(0.16)
                                    } else {
                                        ink.opacity(0.06)
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(signal_glyph(
                                        if endpoint { &short } else { &title },
                                        if live { accent } else { quiet },
                                    )),
                            )
                            .when(!state.is_empty(), |d| {
                                d.child(
                                    label(state, 9.5, if live { card } else { quiet })
                                        .font_weight(FontWeight(800.))
                                        .px(px(8.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(if live { accent } else { ink.opacity(0.07) }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(tracked_label(&short.to_uppercase(), 9.5, 1.33, quiet))
                            .child(label(title, 12., ink).font_weight(FontWeight::BOLD)),
                    )
                    .child(label(details, 11., quiet))
            };
        let mut strip = div()
            .id("home-signal-strip")
            .w_full()
            .h(px(103.))
            .flex_shrink_0()
            .overflow_x_scroll()
            .overflow_y_hidden()
            .track_scroll(&self.route)
            .flex()
            .items_start()
            .pt(px(4.))
            .px(px(2.))
            .gap(px(8.))
            .child(route_tile(
                "SOURCE".into(),
                d.source.clone(),
                d.source_full.clone(),
                String::new(),
                "end",
            ));
        for n in &d.nodes {
            strip = strip
                .child(div().w(px(18.)).mt(px(38.)).h(px(2.)).flex_shrink_0().bg(
                    if n.state == "active" || d.processing {
                        accent
                    } else {
                        line
                    },
                ))
                .child(route_tile(
                    n.short.clone(),
                    n.name.clone(),
                    n.detail.clone(),
                    n.label.clone(),
                    &n.state,
                ));
        }
        strip = strip
            .child(
                div()
                    .w(px(18.))
                    .mt(px(38.))
                    .h(px(2.))
                    .flex_shrink_0()
                    .bg(line),
            )
            .child(route_tile(
                "OUTPUT".into(),
                d.output.clone(),
                d.device.clone(),
                String::new(),
                "end",
            ));
        let head = |a: &str, b: &str, c: String| {
            div()
                .w_full()
                .pt(px(8.))
                .flex()
                .items_end()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(tracked_label(a, 10., 2.4, quiet))
                        .child(
                            label(b.into(), 15., ink)
                                .line_height(px(17.7))
                                .font_weight(FontWeight(800.)),
                        ),
                )
                .child(label(c, 12., accent).font_weight(FontWeight(800.)))
        };
        let mut items = div()
            .id("home-signal-node-list")
            .track_scroll(&self.nodes)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .pr(px(4.))
            .gap(px(6.));
        for n in &d.nodes {
            let active = n.state == "active";
            let clr = if n.state == "error" {
                rgb(0xdc4257).into()
            } else if active {
                accent
            } else {
                quiet
            };
            items = items.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .h(px(62.))
                    .when(matches!(n.state.as_str(), "disabled" | "bypassed"), |d| {
                        d.opacity(0.55)
                    })
                    .gap(px(12.))
                    .px(px(12.))
                    .border_1()
                    .border_color(if active || n.state == "error" {
                        clr.opacity(0.30)
                    } else {
                        transparent_black()
                    })
                    .bg(card)
                    .rounded(px(12.))
                    .child(
                        div()
                            .size(px(34.))
                            .rounded(px(10.))
                            .bg(if active {
                                accent.opacity(0.12)
                            } else {
                                ink.opacity(0.06)
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(signal_glyph(&n.name, clr)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(label(n.name.clone(), 12.5, ink).font_weight(FontWeight::BOLD))
                            .child(label(n.detail.clone(), 11., quiet).mt(px(2.)).truncate()),
                    )
                    .child(
                        label(n.label.clone(), 10., if active { card } else { clr })
                            .flex_shrink_0()
                            .font_weight(FontWeight(800.))
                            .px(px(9.))
                            .py(px(3.))
                            .rounded_full()
                            .bg(if active { accent } else { ink.opacity(0.07) }),
                    )
                    .when(!slim, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .text_right()
                                .child(label("AVG".into(), 9., quiet).font_weight(FontWeight(800.)))
                                .child(
                                    label(n.avg.clone(), 11.5, ink)
                                        .mt(px(2.))
                                        .font_weight(FontWeight::BOLD),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_right()
                                .child(
                                    label("PEAK".into(), 9., quiet).font_weight(FontWeight(800.)),
                                )
                                .child(
                                    label(n.peak.clone(), 11.5, ink)
                                        .mt(px(2.))
                                        .font_weight(FontWeight::BOLD),
                                ),
                        )
                    }),
            );
        }
        let left = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(18.))
            .py(px(16.))
            .rounded(px(15.))
            .border_1()
            .border_color(line)
            .bg(subtle)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(head(
                "NODE STATUS",
                l(locale, "节点实时状态", "Node Status"),
                format!("{} / {}", d.active, d.nodes.len()),
            ))
            .child(items);
        let mut grid = div()
            .grid()
            .grid_cols(if slim { 2 } else { 3 })
            .gap(px(10.))
            .w_full();
        for (key, val) in &d.metrics {
            grid = grid.child(
                div()
                    .min_w_0()
                    .py(px(10.))
                    .px(px(12.))
                    .rounded(px(12.))
                    .bg(card)
                    .child(label(key.clone(), 10., quiet).font_weight(FontWeight::BOLD))
                    .child(
                        label(val.clone(), 13., ink)
                            .mt(px(4.))
                            .font_weight(FontWeight(800.)),
                    ),
            );
        }
        let right = div()
            .w(px(if slim {
                200.
            } else {
                ((dialog_width - 82.) / 2.4).max(280.)
            }))
            .h_full()
            .min_w_0()
            .px(px(18.))
            .py(px(16.))
            .rounded(px(15.))
            .border_1()
            .border_color(line)
            .bg(subtle)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(head(
                "REALTIME TELEMETRY",
                l(locale, "输出诊断", "Output Telemetry"),
                d.compile.clone(),
            ))
            .child(
                div()
                    .id("home-signal-metrics")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(grid),
            );
        div()
            .id("home-signal-backdrop")
            .pb(px(4.))
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    this.dismiss(w, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                twilight_ui::BackdropBlur::new("home-signal-blur", px(18.))
                    .rounded_filter(px(0.), 1.2),
            )
            .child(div().absolute().inset_0().size_full().bg(base.opacity(0.4)))
            .child(
                div()
                    .on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("home-signal-dialog".into(), b, cx)
                    })
                    .id("home-signal-dialog")
                    .role(Role::Dialog)
                    .font_family(t.palette.font_family.clone())
                    .aria_label(l(locale, "实时 DSP 输出线路", "Live DSP Output Chain"))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(px(dialog_width))
                    .h(px((height * 0.88).min(900.)))
                    .border_1()
                    .border_color(line)
                    .rounded(px(22.))
                    .bg(card)
                    .shadow_xl()
                    .p(px((width * 0.026).clamp(20., 32.)))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                        match e.keystroke.key.as_str() {
                            "escape" => {
                                cx.stop_propagation();
                                w.prevent_default();
                                this.dismiss(w, cx)
                            }
                            "tab" => {
                                cx.stop_propagation();
                                w.prevent_default();
                                if this.close.is_focused(w) && !this.loading {
                                    this.reload.focus(w, cx)
                                } else {
                                    this.close.focus(w, cx)
                                }
                            }
                            _ => {}
                        }
                    }))
                    .child(header)
                    .when(!d.error.is_empty(), |v| {
                        v.child(label(d.error.clone(), 12., rgb(0xcb4259).into()))
                    })
                    .child(formats)
                    .child(strip)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .gap(px(18.))
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "home-signal-diagnostics".into(),
                                    bounds,
                                    cx,
                                );
                            })
                            .child(left)
                            .child(right),
                    ),
            )
            .into_any_element()
    }
}
impl Render for SignalPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let t = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| ActiveThemeState::global(cx));
        let ink = t.tokens.color("color.neutral.900");
        let quiet = t.tokens.color("color.neutral.500");
        let line = t.tokens.color("surface.cardBorder");
        let card = t.tokens.color("surface.card");
        let accent = t.tokens.color("color.primary.500");
        let soft = t.tokens.color("surface.subtle");
        let body = t
            .tokens
            .length("typography.bodySize", w.viewport_size().width.as_f32())
            .as_f32()
            / 14.;
        let display = t.tokens.fonts("typography.display").first().cloned();
        let width = if self.content_width > 0. {
            self.content_width
        } else {
            w.viewport_size().width.as_f32()
        };
        let d = &self.data;
        let flat = self.flat;
        let mut strip = div()
            .min_w_0()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.))
            .gap_y(px(8.));
        let sequence = std::iter::once((
            "source",
            d.source.as_str(),
            l(locale, "播放源", "Source").to_string(),
            false,
            "endpoint",
        ))
        .chain(d.nodes.iter().filter(|n| n.compact).map(|n| {
            (
                n.id.as_str(),
                n.name.as_str(),
                format!("{} · {} · {}", n.name, n.label, n.detail),
                n.state == "active",
                n.state.as_str(),
            )
        }))
        .chain(std::iter::once((
            "output",
            d.output.as_str(),
            d.device.clone(),
            d.processing,
            "endpoint",
        )));
        for (i, (id, name, hint, active, state)) in sequence.enumerate() {
            let endpoint = id == "source" || id == "output";
            let clr = if endpoint {
                quiet
            } else if active {
                ink.blend(accent.opacity(0.84))
            } else {
                ink
            };
            let chip = div()
                .id(SharedString::from(format!("home-signal-stage-{id}")))
                .aria_label(hint.clone())
                .tooltip(move |_, cx| cx.new(|_| SignalHint(hint.clone())).into())
                .when(!endpoint, |d| {
                    d.py(px(4.))
                        .px(px(10.))
                        .border_1()
                        .border_color(if active {
                            accent.opacity(0.36)
                        } else if state == "error" {
                            t.tokens.color("--te-favorite-500").opacity(0.42)
                        } else {
                            line
                        })
                        .bg(if active {
                            accent.opacity(0.12)
                        } else if state == "error" {
                            t.tokens.color("--te-favorite-500").opacity(0.08)
                        } else {
                            soft
                        })
                })
                .when(matches!(state, "disabled" | "bypassed"), |d| {
                    d.opacity(0.52)
                })
                .when(endpoint, |d| {
                    d.font_features(gpui::FontFeatures(std::sync::Arc::new(
                        ["kern", "liga", "calt", "ss01", "tnum"]
                            .into_iter()
                            .map(|s| (s.to_owned(), 1))
                            .collect(),
                    )))
                })
                .when(!flat, |d| d.rounded_full())
                .text_size(px(12. * body))
                .line_height(px(18. * body))
                .font_weight(if endpoint {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::SEMIBOLD
                })
                .text_color(clr)
                .child(name.to_owned());
            strip = strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(i > 0, |v| {
                        v.child(div().w(px(14.)).h(px(2.)).rounded_full().bg(
                            if flat && (active || d.processing) {
                                accent.into()
                            } else if active || d.processing {
                                linear_gradient(
                                    90.,
                                    linear_color_stop(accent, 0.),
                                    linear_color_stop(t.tokens.color("--te-accent-cyan"), 1.),
                                )
                            } else {
                                line.into()
                            },
                        ))
                    })
                    .child(chip),
            );
        }
        div()
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("home-signal".into(), b, cx)
            })
            .id("home-signal")
            .role(Role::Button)
            .aria_label(l(
                locale,
                "打开实时 DSP 输出线路",
                "Open Live DSP Output Chain",
            ))
            .track_focus(&self.trigger)
            .tab_stop(true)
            .cursor_pointer()
            .w_full()
            .px(px((width * 0.028).clamp(20., 36.)))
            .py(px(if flat { 22. } else { 16. }))
            .rounded(px(if flat { 0. } else { 16. }))
            .border_1()
            .border_color(if flat { gpui::transparent_black() } else { line })
            .bg(if flat { ink.opacity(0.045) } else { card })
            .when(flat, |d| d.hover(move |s| s.bg(ink.opacity(0.08))))
            .flex()
            .flex_col()
            .gap(px(12.))
            .focus_visible(|s| s.border_color(accent))
            .on_click(cx.listener(|this, _, w, cx| this.show(w, cx)))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                    w.prevent_default();
                    cx.stop_propagation();
                    this.show(w, cx);
                }
            }))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(px(20.))
                    .gap_y(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_baseline()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(px(14. * body))
                                    .line_height(px(21. * body))
                                    .font_weight(FontWeight(650.))
                                    .when_some(display, |d, f| d.font_family(f))
                                    .text_color(ink)
                                    .child(l(locale, "播放链路", "Signal Chain")),
                            )
                            .child(
                                div()
                                    .text_size(px(12. * body))
                                    .line_height(px(19.8 * body))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(quiet)
                                    .child(d.scene.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .ml_auto()
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .px(px(12.))
                                    .py(px(5.))
                                    .border_1()
                                    .border_color(if d.processing {
                                        t.tokens.color("color.success").opacity(0.32)
                                    } else if d.engine {
                                        accent.opacity(0.30)
                                    } else {
                                        line
                                    })
                                    .bg(if d.processing {
                                        t.tokens.color("color.success").opacity(0.10)
                                    } else if d.engine {
                                        accent.opacity(0.08)
                                    } else {
                                        soft
                                    })
                                    .when(!flat, |d| d.rounded_full())
                                    .child(div().size(px(7.)).rounded_full().bg(if d.processing {
                                        t.tokens.color("color.success")
                                    } else {
                                        quiet.opacity(0.55)
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(12. * body))
                                            .line_height(px(19.8 * body))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if d.processing {
                                                t.tokens.color("color.success")
                                            } else if d.engine {
                                                ink.blend(accent.opacity(0.84))
                                            } else {
                                                quiet
                                            })
                                            .child(d.status.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family("Phosphor")
                                    .text_size(px(14. * body))
                                    .text_color(quiet)
                                    .child("\u{e13a}"),
                            ),
                    ),
            )
            .child(strip)
    }
}
