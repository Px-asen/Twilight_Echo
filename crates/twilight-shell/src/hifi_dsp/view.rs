use super::{Action as A, MODES};
use crate::view_model::{HifiPanelState, ShellAction, ShellActions};
use gpui::{App, Div, FontWeight, Hsla, Window, div, prelude::*, px, rgb};
use twilight_ui::{BohrSelect, BohrSlider, SelectOption, icons::prime_icon};
#[derive(IntoElement)]
pub(crate) struct Panel {
    pub locale: twilight_core::AppLocale,
    pub h: HifiPanelState,
    pub actions: ShellActions,
    pub dark: bool,
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub border: Hsla,
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn txt(s: impl Into<String>, size: f32, c: Hsla) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.42))
        .text_color(c)
        .child(s.into())
}
fn label(s: &str, color: Hsla) -> Div {
    crate::hifi_tools::tracked(&s.to_uppercase(), 1.35)
        .font_family("Twilight Deck Mono")
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(9.))
        .line_height(px(13.))
        .text_color(color)
}
fn bold(s: impl Into<String>, size: f32, c: Hsla) -> Div {
    txt(s, size, c).font_weight(FontWeight::SEMIBOLD)
}
fn audit(id: &'static str, d: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_w_0()
        .on_children_prepainted(move |r, _, cx| twilight_ui::audit::record(id.into(), r, cx))
        .child(d)
}
impl Panel {
    fn well(&self) -> Hsla {
        if self.dark {
            Hsla::white().opacity(0.045)
        } else {
            rgb(0x0f172a).opacity(0.035).into()
        }
    }
    fn card(&self) -> Div {
        col()
            .flex_shrink_0()
            .gap(px(12.))
            .p(px(13.))
            .rounded(px(16.))
            .bg(if self.dark {
                Hsla::white().opacity(0.05)
            } else {
                Hsla::white().opacity(0.82)
            })
            .border_1()
            .border_color(self.border)
    }
    fn press(&self, id: &'static str, d: Div, a: ShellAction) -> gpui::AnyElement {
        let actions = self.actions.clone();
        let enabled = id.starts_with("dsp-link-")
            || (self.h.dsp.loaded && (self.h.dsp.master || id == "dsp-master"));
        d.on_children_prepainted(move |r, _, cx| twilight_ui::audit::record(id.into(), r, cx))
            .id(id)
            .focusable()
            .tab_stop(enabled)
            .role(gpui::Role::Button)
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.opacity(0.78))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        actions.dispatch(&a)
                    })
            })
            .into_any_element()
    }
    fn switch(&self, id: &'static str, on: bool, a: A) -> gpui::AnyElement {
        self.press(
            id,
            row()
                .w(px(40.))
                .h(px(22.))
                .px(px(2.))
                .rounded_full()
                .border_1()
                .border_color(if on { self.accent } else { self.border })
                .bg(if on { self.accent } else { self.well() })
                .when(on, |s| s.justify_end())
                .child(div().size(px(16.)).rounded_full().bg(if on {
                    Hsla::white()
                } else {
                    self.muted
                })),
            ShellAction::DspDeck(a),
        )
    }
    fn chip(&self, id: &'static str, label: &str, a: ShellAction) -> gpui::AnyElement {
        self.press(
            id,
            row()
                .px(px(12.))
                .h(px(34.))
                .rounded(px(10.))
                .border_1()
                .border_color(self.border)
                .bg(self.well())
                .child(txt(label, 12., self.ink).font_weight(FontWeight::MEDIUM)),
            a,
        )
    }
    fn line(&self, title: &str, sub: impl Into<String>, buttons: Div) -> Div {
        row()
            .w_full()
            .gap(px(6.))
            .justify_between()
            .child(
                col()
                    .flex_1()
                    .gap(px(2.))
                    .child(bold(title, 12.5, self.ink))
                    .child(txt(sub, 10.5, self.muted).truncate()),
            )
            .child(buttons)
    }
    fn slider(
        &self,
        id: &'static str,
        label: &str,
        value: f64,
        bounds: (f64, f64, f64),
        format: impl Fn(f64) -> String,
        f: fn(f64) -> A,
    ) -> Div {
        let a = self.actions.clone();
        let (min, max, step) = bounds;
        col()
            .gap(px(if id == "dsp-preamp" { 7. } else { 4. }))
            .when(!label.is_empty(), |d| {
                d.child(
                    row()
                        .justify_between()
                        .child(self::label(label, self.muted))
                        .child(
                            bold(format(value), 11.5, self.accent)
                                .font_family("Twilight Deck Mono"),
                        ),
                )
            })
            .child(audit(
                id,
                BohrSlider::new(id, value, min, max)
                    .step(step)
                    .disabled(!self.h.dsp.loaded || !self.h.dsp.master)
                    .colors(self.accent, self.border, self.ink)
                    .on_change(move |v, _, _, _| a.dispatch(&ShellAction::DspDeck(f(v)))),
            ))
    }
    fn phase(&self, id: &'static str, label: &str, on: bool, a: A) -> gpui::AnyElement {
        self.press(
            id,
            row()
                .flex_1()
                .justify_between()
                .gap(px(4.))
                .px(px(7.))
                .h(px(30.))
                .rounded(px(8.))
                .border_1()
                .border_color(if on {
                    self.accent.opacity(0.36)
                } else {
                    self.border
                })
                .bg(if on {
                    self.accent.opacity(0.09)
                } else {
                    self.well()
                })
                .child(div().size(px(5.)).rounded_full().bg(if on {
                    self.accent
                } else {
                    self.muted
                }))
                .child(prime_icon("arrows-h", px(12.), self.muted))
                .child(bold(label, 10.5, self.ink))
                .child(
                    txt(if on { "INV" } else { "OK" }, 9., self.muted)
                        .font_family("Twilight Deck Mono"),
                ),
            ShellAction::DspDeck(a),
        )
    }
}
impl RenderOnce for Panel {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_en = self.locale == twilight_core::AppLocale::EnUs;
        let d = &self.h.dsp;
        let live = d.master && self.h.dsp_active;
        let brow = row().gap(px(7.));
        let percent = |x: f64| format!("{}%", x.round() as i32);
        let bal = |x: f64| {
            let i = x.round() as i32;
            if i == 0 {
                "C".into()
            } else {
                format!("{}{i}", if i > 0 { "R" } else { "L" }, i = i.abs())
            }
        };
        let theme = self.accent;
        let enabled = self.h.dsp.loaded && self.h.dsp.master;
        let mut menu = vec![];
        for (_, value, title) in MODES {
            menu.push(SelectOption::new(value.to_string(), title.to_string()))
        }
        let mode = MODES.iter().find(|(m, _, _)| *m == d.mode).unwrap().1;
        let slot = w.use_keyed_state("hifi-dsp-menu", cx, |_, _| false);
        let open = *slot.read(cx);
        let (toggle, close) = (slot.clone(), slot.clone());
        let actions = self.actions.clone();
        let select = BohrSelect::new("dsp-normalization", mode.to_owned(), menu)
            .compact_surface(self.well(), self.ink, self.border)
            .w_full()
            .disabled(!enabled)
            .open(open)
            .on_toggle(move |b, w, cx| {
                toggle.update(cx, |s, _| *s = b);
                w.refresh()
            })
            .on_menu_outside(move |_, w, cx| {
                close.update(cx, |s, _| *s = false);
                w.refresh()
            })
            .on_select(move |s, w, cx| {
                slot.update(cx, |v, _| *v = false);
                w.refresh();
                if let Some((mode, _, _)) = MODES.iter().find(|(_, k, _)| *k == s.as_ref()) {
                    actions.dispatch(&ShellAction::DspDeck(A::Mode(*mode)))
                }
            });
        let status = if !d.master {
            if is_en { "Bypass · Bit-exact priority" } else { "旁路 · 样本直通优先" }
        } else if live {
            if is_en { "Processing active" } else { "处理链正在处理" }
        } else if is_en {
            "Chain enabled · Currently bypassed"
        } else {
            "处理链已开启 · 当前直通旁路"
        };
        let master = row()
            .gap(px(7.))
            .pb(px(11.))
            .border_b_1()
            .border_color(self.border)
            .child(div().size(px(7.)).rounded_full().bg(if live {
                theme
            } else {
                self.muted.opacity(0.55)
            }))
            .child(self.line(
                "Master DSP",
                status,
                row().child(self.switch("dsp-master", d.master, A::Master(!d.master))),
            ));
        let clip = self.press(
            "dsp-clip",
            row()
                .w_full()
                .h(px(30.))
                .px(px(7.))
                .gap(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(if d.clip {
                    self.accent.opacity(0.4)
                } else {
                    self.border
                })
                .bg(self.well())
                .child(div().size(px(6.)).rounded_full().bg(if d.clip {
                    theme
                } else {
                    self.muted
                }))
                .child(bold(
                    if d.clip {
                        if is_en { "Enabled" } else { "已开启" }
                    } else if is_en {
                        "Off"
                    } else {
                        "已关闭"
                    },
                    11.,
                    self.ink,
                )),
            ShellAction::DspDeck(A::Clip(!d.clip)),
        );
        let ir = if d.ir.is_empty() {
            if is_en { "No IR loaded" } else { "未载入 IR" }
        } else {
            d.ir.rsplit(['/', (92 as char)]).next().unwrap_or(&d.ir)
        };
        let mut stereo = vec![
            format!(
                "{} {}",
                if is_en { "Balance" } else { "平衡" },
                if d.balance == 0. {
                    "0".into()
                } else {
                    bal(100. * d.balance)
                }
            ),
            format!("{} {}", if is_en { "Width" } else { "宽度" }, percent(100. * d.width)),
        ];
        for (on, s) in [
            (d.left, if is_en { "L Invert" } else { "L 反相" }),
            (d.right, if is_en { "R Invert" } else { "R 反相" }),
            (d.swap, if is_en { "L/R Swap" } else { "L/R 交换" }),
            (d.mono, if is_en { "Mono" } else { "单声道" }),
        ] {
            if on {
                stereo.push(s.into())
            }
        }
        let modules=col().gap(px(11.)).when(!d.master,|s|s.opacity(0.45)).child(self.line("Equalizer",if d.eq{format!("{} · Preamp {:.1} dB",if d.eq_mode=="parametric"{if is_en{"Parametric"}else{"参数"}}else if is_en{"Graphic"}else{"图形"},d.eq_preamp)}else{if is_en{"Bypass"}else{"旁路"}.into()},row().gap(px(7.)).child(self.chip("dsp-eq-page",if is_en{"Open EQ"}else{"打开 EQ"},ShellAction::OpenEqualizer)).child(self.switch("dsp-eq",d.master&&d.eq,A::Equalizer(!d.eq)))))
 .child(self.line("Crossfeed",format!("{} · {}",if is_en{"Headphone crossfeed"}else{"耳机串音"},percent(100.*d.strength)),row().child(self.switch("dsp-crossfeed",d.master&&d.crossfeed,A::Crossfeed(!d.crossfeed))))).child(self.slider("dsp-strength","",d.strength*100.,(0.,100.,1.),percent,|v|A::Strength(v/100.)))
 .child(self.line("Convolver",ir,brow.child(self.chip("dsp-ir-choose","IR",ShellAction::DspDeck(A::ChooseIr))).when(!d.ir.is_empty(),|s|s.child(self.chip("dsp-ir-clear",if is_en{"Clear"}else{"清除"},ShellAction::DspDeck(A::SetIr(String::new()))))).child(self.switch("dsp-convolver",d.master&&d.convolver,A::Convolver(!d.convolver)))))
 .child(row().gap(px(8.)).child(col().flex_1().min_w_0().gap(px(4.)).child(label("ReplayGain",self.muted)).child(audit("dsp-normalization",select))).child(col().flex_1().min_w_0().gap(px(4.)).child(label("Clip Guard",self.muted)).child(clip))).when(!d.loudnorm.is_empty(),|s|s.child(txt(&d.loudnorm,11.,self.muted)))
 .child(self.slider("dsp-preamp","RG Preamp",d.preamp,(-12.,12.,0.1),|v|format!("{v:.1} dB"),A::Preamp))
 .child(self.line("Balance / Phase",if d.stereo_active(){if is_en{format!("{} (disables bit-perfect)",stereo.join(" · "))}else{format!("{}（会关闭 bit-perfect）",stereo.join(" · "))}}else if is_en{"Balance 0 · Width 100% · Normal phase".into()}else{"平衡 0 · 宽度 100% · 相位正常".into()},row().when(d.stereo_active(),|r|r.child(self.chip("dsp-reset",if is_en{"Reset"}else{"复位"},ShellAction::DspDeck(A::Reset))))))
 .child(self.slider("dsp-balance","Balance",d.balance*100.,(-100.,100.,1.),bal,|v|A::Balance(v/100.))).child(self.slider("dsp-width","Width",d.width*100.,(0.,200.,1.),percent,|v|A::Width(v/100.)))
 .child(row().gap(px(7.)).child(self.phase("dsp-left","L Phase",d.left,A::InvertLeft(!d.left))).child(self.phase("dsp-right","R Phase",d.right,A::InvertRight(!d.right))))
 .when(d.stereo_active(),|s|s.child(txt(if is_en{"Balance / Width / Phase write to graph stereoField + channelStrip and disable outputPerfect."}else{"平衡 / 宽度 / 相位写入 graph stereoField + channelStrip，会关闭 outputPerfect。"},10.5,rgb(0xd99a45).into())));
        let mut links = row().gap(px(6.));
        for (id, title, sub, icon, action) in [
            (
                "dsp-link-eq",
                if is_en { "Open EQ Page" } else { "进入 EQ 页面" },
                if is_en { "Graphic / Parametric EQ" } else { "图形 / 参数均衡" },
                "sliders-v",
                ShellAction::OpenEqualizer,
            ),
            (
                "dsp-link-full",
                if is_en { "Full DSP Settings" } else { "完整 DSP 设置" },
                if is_en { "Advanced Parameters" } else { "高级参数" },
                "sliders-h",
                ShellAction::OpenDspSettings,
            ),
        ] {
            links = links.child(
                self.press(
                    id,
                    row()
                        .flex_1()
                        .p(px(9.))
                        .gap(px(6.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(self.border)
                        .bg(if id == "dsp-link-eq" {
                            theme.opacity(0.10)
                        } else {
                            self.well()
                        })
                        .child(prime_icon(
                            icon,
                            px(15.),
                            if id == "dsp-link-eq" {
                                theme
                            } else {
                                self.muted
                            },
                        ))
                        .child(
                            col()
                                .child(bold(title, 11., self.ink))
                                .child(txt(sub, 9., self.muted)),
                        ),
                    action,
                ),
            )
        }
        col()
            .gap(px(10.))
            .child(
                self.card()
                    .child(master)
                    .when(!d.error.is_empty(), |s| {
                        s.child(txt(&d.error, 11., rgb(0xe79c63).into()))
                    })
                    .child(modules),
            )
            .child(self.card().child(links))
    }
}
