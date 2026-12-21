//! Appearance → 播放栏 → 调节 → 更多播放栏设置.
use super::*;
use twilight_theme::{
    AppearanceLayerTone as Tone, ComponentMaterialColorSource as ColorSource,
    ComponentMaterialMode as Mode, ComponentMaterialSettings as Material,
};
#[derive(Clone, Copy, PartialEq)]
pub(super) enum InspectorStage {
    Chip,
    Parameters,
    Details,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum MatField {
    Opacity,
    Blur,
    Saturation,
    Refraction,
}
impl MatField {
    fn spec(self) -> (&'static str, &'static str, f64, f64, &'static str) {
        match self {
            Self::Opacity => ("opacity", "底色浓度", 0., 100., "%"),
            Self::Blur => ("blur", "背景模糊", 0., 40., "px"),
            Self::Saturation => ("saturation", "色彩饱和度", 50., 180., "%"),
            Self::Refraction => ("refraction", "折射强度", 0., 8., "px"),
        }
    }
    fn get(self, m: &mut Material) -> &mut f64 {
        match self {
            Self::Opacity => &mut m.opacity,
            Self::Blur => &mut m.blur,
            Self::Saturation => &mut m.saturation,
            Self::Refraction => &mut m.refraction,
        }
    }
}
const MODES: [(Mode, &str); 4] = [
    (Mode::Theme, "跟随主题"),
    (Mode::Solid, "纯色"),
    (Mode::Frosted, "毛玻璃"),
    (Mode::LiquidGlass, "液态玻璃 · Beta"),
];
#[derive(Clone, Copy)]
enum Cmd {
    Stage(InspectorStage),
    Mode(Mode),
    ColorSource(ColorSource),
    Pick,
    Reset,
    Mini,
}
impl BarEditor {
    fn mat_change(&mut self, index: usize, f: impl FnOnce(&mut Material), cx: &mut Context<Self>) {
        let before = self.value.clone();
        f(&mut self.value.materials[index]);
        if before != self.value {
            self.history.push(before);
            self.future.clear();
            self.error = None;
            push_event(&self.events, AppEvent::BarEdited(true));
        }
        cx.notify();
    }
    fn command(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let i = usize::from(ActiveThemeState::global(cx).palette.is_dark);
        match cmd {
            Cmd::Stage(s) => {
                self.stage = s;
                self.epoch += 1;
                self.color_pending = false;
                self.mat_drag = None;
                if s == InspectorStage::Details {
                    self.mini_open = false;
                }
            }
            Cmd::Mode(mode) => self.mat_change(i, |m| m.mode = mode, cx),
            Cmd::ColorSource(src) => self.mat_change(i, |m| m.color_source = src, cx),
            Cmd::Reset => self.mat_change(
                i,
                |m| *m = Material::default_for(if i == 1 { Tone::Dark } else { Tone::Light }),
                cx,
            ),
            Cmd::Mini => {
                self.mini_open = !self.mini_open;
                if self.mini_open
                    && let Some(mini) = &self.mini
                {
                    mini.update(cx, |v, cx| {
                        v.begin_session();
                        cx.notify()
                    });
                }
            }
            Cmd::Pick => {
                #[cfg(windows)]
                if !self.color_pending
                    && let Some(hwnd) = twilight_windows::common::extract_win32_hwnd(w)
                {
                    self.color_pending = true;
                    let raw = hwnd.0 as isize;
                    let seed = self.value.materials[i].color.clone();
                    let epoch = self.epoch;
                    cx.spawn(async move |this, cx| {
                        let result =
                            cx.background_executor()
                                .spawn(async move {
                                    twilight_windows::common::choose_rgb_color(raw, &seed)
                                })
                                .await;
                        let _ = this.update(cx, |s, cx| {
                            if s.epoch != epoch {
                                return;
                            }
                            s.color_pending = false;
                            match result {
                                Ok(Some(hex)) => s.mat_change(i, |m| m.color = hex, cx),
                                Err(e) => s.error = Some(e),
                                _ => (),
                            }
                            cx.notify()
                        });
                    })
                    .detach();
                }
            }
        }
        cx.notify();
    }
    fn command_button(
        &self,
        id: &str,
        label: &str,
        active: bool,
        cmd: Cmd,
        p: &BohrPalette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let hot = if active { p.primary } else { p.fg };
        observed(id, div())
            .id(id.to_owned())
            .role(Role::Button)
            .aria_label(label.to_owned())
            .focusable()
            .tab_stop(true)
            .border_1()
            .rounded(px(8.))
            .bg(if active { p.primary_soft } else { p.subtle_bg })
            .border_color(if active {
                p.primary_line
            } else {
                p.card_border
            })
            .text_color(hot)
            .cursor_pointer()
            .hover(move |s| s.border_color(hot))
            .on_click(cx.listener(move |this, _, w, cx| this.command(cmd, w, cx)))
            .child(row().justify_center().min_h(px(30.)).px(px(10.)).child(txt(
                label.to_string(),
                12.,
                hot,
            )))
            .into_any_element()
    }
    fn mat_select(
        &self,
        id: &str,
        current: String,
        opts: Vec<(String, &'static str, Cmd)>,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let w = cx.entity().downgrade();
        let v = w.clone();
        let k = id.to_string();
        let menu = self.menu.as_ref() == Some(&k);
        let labels = opts
            .iter()
            .map(|(k, n, _)| SelectOption::new(k.clone(), *n))
            .collect();
        observed(id, div()).child(
            BohrSelect::new(id.to_owned(), current, labels)
                .settings_style()
                .w(px(width))
                .open(menu)
                .on_toggle(move |open, _, cx| {
                    let _ = w.update(cx, |s, cx| {
                        s.menu = open.then(|| k.clone());
                        cx.notify()
                    });
                })
                .on_select(move |selected, w, cx| {
                    if let Some((_, _, cmd)) = opts.iter().find(|(k, _, _)| k == selected.as_ref())
                    {
                        let _ = v.update(cx, |s, cx| s.command(*cmd, w, cx));
                    }
                }),
        )
    }
    fn material_number(
        &self,
        i: usize,
        field: MatField,
        p: &BohrPalette,
        cx: &Context<Self>,
    ) -> Div {
        let (id, title, min, max, unit) = field.spec();
        let mut m = self.value.materials[i].clone();
        let value = self
            .mat_drag
            .filter(|(k, _)| *k == field)
            .map_or(*field.get(&mut m), |v| v.1);
        let w = cx.entity().downgrade();
        let v = w.clone();
        col()
            .gap(px(2.))
            .child(
                row().justify_between().child(txt(title, 12., p.fg)).child(
                    EditableRangeValue::new(format!("bar-mat-value-{id}"), value, min, max)
                        .suffix(unit)
                        .on_change(move |n, _, cx| {
                            let _ =
                                v.update(cx, |s, cx| s.mat_change(i, |m| *field.get(m) = n, cx));
                        }),
                ),
            )
            .child(observed(&format!("bar-mat-slider-{id}"), div()).child(
                BohrSlider::new(format!("bar-mat-slider-{id}"), value, min, max).on_change(
                    move |n, done, _, cx| {
                        let _ = w.update(cx, |s, cx| {
                            if done {
                                s.mat_drag = None;
                                s.mat_change(i, |m| *field.get(m) = n, cx)
                            } else {
                                s.mat_drag = Some((field, n));
                                cx.notify()
                            }
                        });
                    },
                ),
            ))
    }
    pub(super) fn inspector(&self, cx: &Context<Self>) -> Div {
        let p = ActiveThemeState::global(cx).palette.clone();
        let index = usize::from(p.is_dark);
        let tone = if p.is_dark { "深色" } else { "浅色" };
        let m = &self.value.materials[index];
        let pane = |id: &str| {
            col()
                .id(id.to_owned())
                .occlude()
                .rounded(px(16.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.card_bg)
                .shadow_lg()
        };
        let chip = row()
            .absolute()
            .left(px(22.))
            .bottom(px(8.))
            .gap(px(8.))
            .p(px(6.))
            .rounded(px(10.))
            .bg(p.card_bg)
            .occlude()
            .child(txt("播放栏", 13., p.fg))
            .child(
                self.mat_select(
                    "bar-mat-quick",
                    prefs::wire(m.mode),
                    MODES
                        .iter()
                        .map(|(v, l)| (prefs::wire(v), *l, Cmd::Mode(*v)))
                        .collect(),
                    148.,
                    cx,
                ),
            )
            .child(self.command_button(
                "bar-parameters",
                "调节",
                self.stage != InspectorStage::Chip,
                Cmd::Stage(if self.stage == InspectorStage::Chip {
                    InspectorStage::Parameters
                } else {
                    InspectorStage::Chip
                }),
                &p,
                cx,
            ));
        let mut surface = div().size_full().relative().child(chip);
        if self.stage != InspectorStage::Chip {
            let mut opts = pane("bar-material-popover")
                .absolute()
                .left(relative(0.27))
                .bottom(px(52.))
                .w(px(360.))
                .max_w(relative(0.80))
                .max_h(relative(0.88))
                .overflow_y_scroll()
                .p(px(16.))
                .gap(px(9.))
                .child(txt("播放栏材质", 15., p.fg).font_weight(FontWeight::BOLD));
            for pair in MODES.chunks(2) {
                let mut line = row().gap(px(6.));
                for &(mode, lbl) in pair {
                    line = line.child(col().flex_1().child(self.command_button(
                        &format!("bar-material-{}", prefs::wire(mode)),
                        lbl,
                        mode == m.mode,
                        Cmd::Mode(mode),
                        &p,
                        cx,
                    )));
                }
                opts = opts.child(line)
            }
            if m.mode == Mode::Theme {
                opts = opts.child(txt(
                    "沿用主题与背景配色。选择材质后可独立调节播放栏。",
                    12.,
                    p.fg_muted,
                ));
            } else {
                opts = opts.child(
                    row()
                        .justify_between()
                        .child(txt("底色来源", 13., p.fg))
                        .child(self.mat_select(
                            "bar-material-color-source",
                            prefs::wire(m.color_source),
                            vec![
                                (
                                    "auto".into(),
                                    "跟随背景",
                                    Cmd::ColorSource(ColorSource::Auto),
                                ),
                                (
                                    "custom".into(),
                                    "自选颜色",
                                    Cmd::ColorSource(ColorSource::Custom),
                                ),
                            ],
                            135.,
                            cx,
                        )),
                );
                if m.color_source == ColorSource::Custom {
                    opts = opts.child(
                        row()
                            .justify_between()
                            .child(txt("部件底色", 13., p.fg))
                            .child(self.command_button(
                                "bar-material-color",
                                &m.color,
                                false,
                                Cmd::Pick,
                                &p,
                                cx,
                            )),
                    );
                }
                if m.mode != Mode::Solid {
                    for f in [
                        MatField::Opacity,
                        MatField::Blur,
                        MatField::Saturation,
                        MatField::Refraction,
                    ] {
                        if f != MatField::Refraction || m.mode == Mode::LiquidGlass {
                            opts = opts.child(self.material_number(index, f, &p, cx))
                        }
                    }
                }
                opts = opts
                    .child(txt(
                        format!("仅调整当前部件的{tone}材质；其他部件保持各自设置。"),
                        12.,
                        p.fg_muted,
                    ))
                    .child(self.command_button(
                        "bar-mat-reset",
                        "恢复播放栏材质",
                        false,
                        Cmd::Reset,
                        &p,
                        cx,
                    ));
            }
            opts = opts
                .child(txt("按钮排列", 14., p.fg).font_weight(FontWeight::SEMIBOLD))
                .child(self.command_button(
                    "bar-more",
                    "更多播放栏设置",
                    false,
                    Cmd::Stage(InspectorStage::Details),
                    &p,
                    cx,
                ));
            surface = surface.child(opts);
        }
        if self.stage == InspectorStage::Details {
            let mut details = pane("bar-appearance-details")
                .absolute()
                .right(relative(0.14))
                .top(px(0.))
                .bottom(px(0.))
                .w(px(480.))
                .max_w(relative(0.86))
                .p(px(16.))
                .gap(px(7.))
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .pb(px(7.))
                        .border_b_1()
                        .border_color(p.card_border)
                        .child(txt("播放栏", 15., p.fg).font_weight(FontWeight::BOLD))
                        .child(self.command_button(
                            "bar-detail-close",
                            "×",
                            false,
                            Cmd::Stage(InspectorStage::Parameters),
                            &p,
                            cx,
                        )),
                );
            let mut inner = col()
                .id("bar-appearance-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .flex_1()
                .child(self.bar_section(cx));
            inner = inner.child(
                observed("bar-appearance-mini", row().w_full())
                    .id("bar-appearance-mini")
                    .role(Role::Button)
                    .aria_label("迷你播放器")
                    .focusable()
                    .tab_stop(true)
                    .py(px(12.))
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(|s, _, w, cx| s.command(Cmd::Mini, w, cx)))
                    .child(label("迷你播放器", "独立窗口的外观与布局 · 立即生效", &p))
                    .child(icon(
                        if self.mini_open {
                            "caret-up"
                        } else {
                            "caret-down"
                        },
                        14.,
                        p.fg_muted,
                    )),
            );
            if self.mini_open
                && let Some(v) = &self.mini
            {
                inner = inner.child(v.clone());
            }
            details = details.child(inner);
            surface = surface.child(details);
        }
        surface
    }
}
