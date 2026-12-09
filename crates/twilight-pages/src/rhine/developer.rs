//! The original 0.2.9 local lighting/motion laboratory, including live GPU values.
use super::{
    ReadingMode, RhineAction, RhineView,
    view::{Palette, UiAction},
};
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Motion,
    DayGain,
    Transition,
    Strength,
    Width,
    Offset,
    Fill,
}
impl Field {
    const ALL: [Self; 7] = [
        Self::Motion,
        Self::DayGain,
        Self::Transition,
        Self::Strength,
        Self::Width,
        Self::Offset,
        Self::Fill,
    ];
    fn index(self) -> usize {
        self as usize
    }
    fn key(self) -> &'static str {
        match self {
            Self::Motion => "motion",
            Self::DayGain => "day-gain",
            Self::Transition => "transition",
            Self::Strength => "strength",
            Self::Width => "width",
            Self::Offset => "offset",
            Self::Fill => "fill",
        }
    }
    fn range(self) -> (f32, f32, f32) {
        match self {
            Self::Motion => (0.25, 3., 0.05),
            Self::DayGain => (0., 20., 0.1),
            Self::Transition => (0.4, 2.4, 0.05),
            Self::Strength => (0., 2., 0.05),
            Self::Width => (0.6, 2.5, 0.05),
            Self::Offset => (-6., 6., 0.1),
            Self::Fill => (0., 1., 0.05),
        }
    }
    fn quantize(self, value: f32) -> f32 {
        let (min, max, step) = self.range();
        ((min + ((value - min) / step).round() * step).clamp(min, max) * 100.).round() / 100.
    }
    fn key_value(self, key: &str, current: f32) -> Option<f32> {
        let (min, max, step) = self.range();
        Some(self.quantize(match key {
            "left" | "down" => current - step,
            "right" | "up" => current + step,
            "home" => min,
            "end" => max,
            "pageup" => current + (max - min) * 0.1,
            "pagedown" => current - (max - min) * 0.1,
            _ => return None,
        }))
    }
}
#[derive(Clone)]
pub(super) enum Action {
    Fold(bool, bool),
    Close(bool),
    Mode(&'static str),
    Reset(bool),
    Replay,
}
struct Drag {
    field: Field,
    offset: f32,
}
pub(super) struct Developer {
    light_expanded: Option<bool>,
    motion_expanded: bool,
    pub comparing: bool,
    drag: Option<Drag>,
    bar_drag: Option<(f32, f32, f32)>,
    bounds: [Rc<Cell<[f32; 2]>>; 7],
    focus: [FocusHandle; 7],
    compare_focus: FocusHandle,
    observers: Vec<Subscription>,
    scroll: ScrollHandle,
}
impl Developer {
    pub fn new(cx: &mut Context<RhineView>) -> Self {
        Self {
            light_expanded: None,
            motion_expanded: true,
            comparing: false,
            drag: None,
            bar_drag: None,
            bounds: std::array::from_fn(|_| Default::default()),
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            compare_focus: cx.focus_handle().tab_stop(true),
            observers: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }
    fn expanded(&self, w: f32, h: f32) -> bool {
        self.light_expanded.unwrap_or(w > 760. && h > 650.)
    }
}
impl RhineView {
    pub(super) fn developer_compare_focused(&self, window: &Window) -> bool {
        self.developer.compare_focus.is_focused(window)
    }
    fn developer_value(&self, f: Field) -> f32 {
        let l = &self.preferences.lighting;
        match f {
            Field::Motion => self.preferences.motion_speed,
            Field::DayGain => l.day_gain,
            Field::Transition => l.transition_duration,
            Field::Strength => l.strength,
            Field::Width => l.width,
            Field::Offset => l.offset,
            Field::Fill => l.fill,
        }
    }
    fn developer_set(&mut self, f: Field, value: f32, cx: &mut Context<Self>) {
        let value = f.quantize(value);
        if self.developer_value(f) == value {
            return;
        }
        let l = &mut self.preferences.lighting;
        match f {
            Field::Motion => self.preferences.motion_speed = value,
            Field::DayGain => l.day_gain = value,
            Field::Transition => l.transition_duration = value,
            Field::Strength => l.strength = value,
            Field::Width => l.width = value,
            Field::Offset => l.offset = value,
            Field::Fill => l.fill = value,
        }
        self.save_developer_preferences(cx);
    }
    fn save_developer_preferences(&mut self, cx: &mut Context<Self>) {
        self.preferences.normalize();
        self.scene.motion_speed = self.preferences.motion_speed;
        self.scene.lighting = self.preferences.lighting.clone();
        if self.developer.comparing {
            self.scene.lighting.mode = "baseline".into();
        }
        cx.emit(RhineAction::SavePreferences(self.preferences.clone()));
        cx.notify();
    }
    fn developer_compare(&mut self, held: bool, cx: &mut Context<Self>) {
        let held =
            held && self.preferences.developer_mode && self.preferences.lighting.mode != "baseline";
        if self.developer.comparing == held {
            return;
        }
        self.developer.comparing = held;
        self.scene.lighting = self.preferences.lighting.clone();
        if held {
            self.scene.lighting.mode = "baseline".into();
        }
        cx.notify();
    }
    pub(super) fn developer_action(&mut self, action: Action, cx: &mut Context<Self>) {
        self.developer_compare(false, cx);
        match action {
            Action::Fold(motion, expanded) => {
                if motion {
                    self.developer.motion_expanded = expanded;
                } else {
                    self.developer.light_expanded = Some(expanded);
                }
            }
            Action::Close(motion) => {
                if motion {
                    self.preferences.motion_debug = false;
                } else {
                    self.preferences.developer_mode = false;
                }
                self.save_preferences(cx);
            }
            Action::Mode(mode) => {
                self.preferences.lighting.mode = mode.into();
                self.save_developer_preferences(cx);
            }
            Action::Reset(motion) => {
                if motion {
                    self.preferences.motion_speed = 1.;
                } else {
                    let extra = std::mem::take(&mut self.preferences.lighting.extra);
                    self.preferences.lighting = Default::default();
                    self.preferences.lighting.extra = extra;
                }
                self.save_developer_preferences(cx);
            }
            Action::Replay => {
                if self.ready && !self.albums.is_empty() && !self.opening.active() {
                    self.workspace = None;
                    self.mode = ReadingMode::Shelf;
                    self.scene.detail = false;
                    self.scene.lyrics = false;
                    self.scene.overview = false;
                    self.opening.replay_scene();
                }
            }
        }
        cx.notify();
    }
    pub(super) fn developer_move(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((start, offset, ratio)) = self.developer.bar_drag {
            let max = f32::from(self.developer.scroll.max_offset().y).max(0.);
            self.developer.scroll.set_offset(point(
                px(0.),
                px((offset - (f32::from(position.y) - start) * ratio).clamp(-max, 0.)),
            ));
            cx.notify();
            return true;
        }
        let Some(drag) = &self.developer.drag else {
            return false;
        };
        let field = drag.field;
        let [left, width] = self.developer.bounds[field.index()].get();
        let (min, max, _) = field.range();
        let value = min
            + (max - min)
                * ((f32::from(position.x) - drag.offset - left - 8.) / (width - 16.).max(1.))
                    .clamp(0., 1.);
        self.developer_set(field, value, cx);
        true
    }
    pub(super) fn developer_release(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.developer.drag.take().is_some()
            | self.developer.bar_drag.take().is_some()
            | self.developer.comparing;
        self.developer_compare(false, cx);
        if changed {
            cx.notify();
        }
        changed
    }
    fn developer_range_disabled(&self, field: Field) -> bool {
        field != Field::Motion
            && (self.preferences.lighting.mode == "baseline"
                || (field == Field::Fill && self.preferences.lighting.mode != "guided"))
    }
    fn developer_range(&self, field: Field, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let area = self.preferences.lighting.mode == "area";
        let value = self.developer_value(field);
        let (min, max, step) = field.range();
        let disabled = self.developer_range_disabled(field);
        let label = match field {
            Field::Motion => "动画速度",
            Field::DayGain => "晨雾强度增益",
            Field::Transition => "光带切换时长",
            Field::Strength => "光照强度",
            Field::Width => {
                if area {
                    "灯面宽度"
                } else {
                    "光带宽度"
                }
            }
            Field::Offset => "光带位置",
            Field::Fill => "其他专辑亮度",
        };
        let output = match field {
            Field::Motion | Field::DayGain | Field::Strength => format!("{value:.2}×"),
            Field::Width => format!("{value:.2}{}", if area { "×" } else { " 排" }),
            Field::Transition => format!("{value:.2} 秒"),
            Field::Offset => format!("{}{value:.1} 排", if value > 0. { "+" } else { "" }),
            Field::Fill => format!("{:.0}%", value * 100.),
        };
        let focus = self.developer.focus[field.index()].clone();
        let bounds = self.developer.bounds[field.index()].clone();
        let ratio = (value - min) / (max - min);
        let night = self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night;
        let id = format!("rhine-dev-{}", field.key());
        let audit = id.clone();
        let mut range = div()
            .id(SharedString::from(id))
            .relative()
            .w_full()
            .h(px(20.))
            .role(Role::Slider)
            .aria_label(label)
            .aria_numeric_value(value as f64)
            .aria_min_numeric_value(min as f64)
            .aria_max_numeric_value(max as f64)
            .aria_numeric_value_step(step as f64)
            .aria_value(output.clone())
            .aria_disabled(disabled)
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .h(px(8.))
                    .w_full()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(if night { 0x6e6e6e } else { 0xc1c1c1 }))
                    .bg(rgb(if night { 0x3b3b3b } else { 0xf5f5f5 })),
            )
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .h(px(8.))
                    .w(relative(ratio))
                    .rounded_full()
                    .bg(p.accent),
            )
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(relative(ratio))
                    .ml(px(-16. * ratio))
                    .size(px(16.))
                    .rounded_full()
                    .bg(p.accent),
            );
        if disabled {
            range = range.opacity(0.3);
        } else {
            range = range
                .track_focus(&focus)
                .tab_stop(true)
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                        w.focus(&v.developer.focus[field.index()], cx);
                        let [left, width] = v.developer.bounds[field.index()].get();
                        let current = v.developer_value(field);
                        let center = left + 8. + (current - min) / (max - min) * (width - 16.);
                        let offset = if (f32::from(e.position.x) - center).abs() <= 8. {
                            f32::from(e.position.x) - center
                        } else {
                            0.
                        };
                        v.developer.drag = Some(Drag { field, offset });
                        v.developer_move(e.position, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    }),
                )
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                    if let Some(next) = field.key_value(&e.keystroke.key, v.developer_value(field))
                    {
                        v.developer_set(field, next, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }));
            if focus.is_focused(window) && window.last_input_was_keyboard() {
                range = range.child(
                    div()
                        .absolute()
                        .inset(px(-4.))
                        .border_2()
                        .border_color(p.accent),
                );
            }
        }
        div()
            .child(
                div()
                    .mt(px(5.))
                    .flex()
                    .justify_between()
                    .items_center()
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .child(label)
                    .child(div().text_color(p.muted).child(output)),
            )
            .child(
                div()
                    .on_children_prepainted(move |items, _, cx| {
                        if let Some(b) = items.first() {
                            bounds.set([f32::from(b.origin.x), f32::from(b.size.width)]);
                        }
                        twilight_ui::audit::record(audit.clone(), items, cx);
                    })
                    .child(range),
            )
    }
    fn developer_button(
        &self,
        id: &str,
        label: &str,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = Palette::from_tone(self.preferences.theme);
        self.button(
            id.to_owned(),
            label.to_owned(),
            UiAction::Developer(action),
            cx,
        )
        .px(px(10.))
        .py(px(6.))
        .text_size(px(10.))
        .line_height(px(15.))
        .border_1()
        .border_color(p.line)
        .rounded(px(2.))
    }
    fn developer_panel(
        &self,
        motion: bool,
        expanded: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let key = if motion { "motion" } else { "lighting" };
        let mut panel = div()
            .flex_shrink_0()
            .min_w_0()
            .border_1()
            .border_color(p.line)
            .rounded(px(5.))
            .bg(p.panel.opacity(0.93))
            .text_size(px(11.))
            .line_height(px(16.5))
            .shadow(vec![BoxShadow {
                inset: false,
                color: rgba(0x00000009).into(),
                offset: point(px(0.), px(8.)),
                blur_radius: px(30.),
                spread_radius: px(0.),
            }])
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .on_key_down(|e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "tab" {
                    if e.keystroke.modifiers.shift {
                        w.focus_prev(cx);
                    } else {
                        w.focus_next(cx);
                    }
                    w.prevent_default();
                }
                if e.keystroke.key != "escape" {
                    cx.stop_propagation();
                }
            })
            .on_key_up(|e: &KeyUpEvent, _, cx| {
                if e.keystroke.key != "escape" {
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        self.button(
                            format!("rhine-dev-{key}-heading"),
                            "",
                            UiAction::Developer(Action::Fold(motion, !expanded)),
                            cx,
                        )
                        .aria_expanded(expanded)
                        .flex_1()
                        .min_w_0()
                        .px_0()
                        .py_0()
                        .pl(px(15.))
                        .pr(px(7.))
                        .pt(px(13.))
                        .pb(px(11.))
                        .text_size(px(9.))
                        .line_height(px(13.5))
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(5.))
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.accent)
                                                .child("DEV"),
                                        )
                                        .child(if motion { "MOTION" } else { "LIGHTING" }),
                                )
                                .child(
                                    div()
                                        .mt(px(3.))
                                        .text_color(p.muted)
                                        .text_size(px(10.))
                                        .line_height(px(15.))
                                        .child(if motion {
                                            "整体切换速度"
                                        } else {
                                            "光效调试 · V0.3.1"
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(19.))
                                .text_color(p.muted)
                                .child(if expanded { "−" } else { "+" }),
                        ),
                    )
                    .child(
                        self.button(
                            format!("rhine-dev-{key}-close"),
                            "×",
                            UiAction::Developer(Action::Close(motion)),
                            cx,
                        )
                        .flex_shrink_0()
                        .w(px(32.))
                        .h(px(32.))
                        .px_0()
                        .py_0()
                        .mr(px(5.))
                        .text_center()
                        .text_color(p.muted)
                        .text_size(px(21.))
                        .line_height(px(32.)),
                    ),
            );
        if !expanded {
            return panel.into_any_element();
        }
        let note = |text: &str| {
            div()
                .mt(px(2.))
                .mb(px(10.))
                .text_color(p.muted)
                .text_size(px(10.))
                .line_height(px(16.))
                .child(text.to_owned())
        };
        let mut controls = div().px(px(15.)).pb(px(10.));
        if motion {
            controls=controls.child(self.developer_range(Field::Motion,window,cx))
                .child(div().flex().justify_between().mt(px(3.)).mb(px(10.)).text_size(px(9.)).line_height(px(13.5)).text_color(p.muted).child("慢 · 0.25×").child("快 · 3×"))
                .child(note("专辑、镜头、文字与光带同步变速。光带实际时长 = 光效面板时长 ÷ 此倍率。歌曲播放和开场片头不变。").mb_0())
                .child(div().mt(px(10.)).text_color(p.muted).text_size(px(10.)).line_height(px(15.)).child("实时生效 · 自动保存在本机"))
                .child(self.developer_button("rhine-dev-motion-reset","恢复 1×",Action::Reset(true),cx).w_full().mt(px(13.)).text_center());
        } else {
            controls = controls
                .child(self.developer_range(Field::DayGain, window, cx))
                .child(note("仅晨雾生效，1× 为原强度；即时生效并保存。"))
                .child(
                    self.developer_button(
                        "rhine-dev-replay",
                        "仅重播三维入场 ↗",
                        Action::Replay,
                        cx,
                    )
                    .w_full()
                    .py(px(8.))
                    .mb(px(12.))
                    .text_size(px(11.))
                    .text_color(p.accent),
                );
            let mode = self.preferences.lighting.mode.as_str();
            let mut modes = div().flex().flex_col().gap(px(5.));
            for row in [
                [("baseline", "0", "原版"), ("area", "A", "条形灯")],
                [("guided", "B", "排光场"), ("hybrid", "C", "混合")],
            ] {
                modes = modes.child(div().flex().gap(px(5.)).children(row.map(
                    |(value, code, label)| {
                        self.developer_button(
                            &format!("rhine-dev-mode-{value}"),
                            "",
                            Action::Mode(value),
                            cx,
                        )
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .flex()
                        .items_center()
                        .aria_toggled(if mode == value {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                        .when(mode == value, |d| {
                            d.bg(p.accent.opacity(0.11))
                                .border_color(p.accent.opacity(0.65))
                        })
                        .child(
                            div()
                                .w(px(19.))
                                .text_size(px(9.))
                                .text_color(if mode == value { p.accent } else { p.muted })
                                .child(code),
                        )
                        .child(label)
                    },
                )));
            }
            let (detail, tradeoff) = match mode {
                "baseline" => (
                    "保留原有环境光与封面照明，作为亮度对照。",
                    "观察整排是否从相邻专辑中分离。",
                ),
                "area" => (
                    "真实条形灯照亮玻璃顶边与端面。",
                    "反光自然，但会照到邻排；封面不直接响应这盏灯。",
                ),
                "hybrid" => (
                    "用排光场控制明暗，再以条形灯补充壳体高光。",
                    "兼顾清晰光带与反光层次，建议先比较。",
                ),
                _ => (
                    "整排高光保留，其他专辑按原版亮度补回。",
                    "其他专辑亮度100%接近原版；降低可加强对比。",
                ),
            };
            controls = controls
                .child(modes)
                .child(
                    div()
                        .mt(px(11.))
                        .mb(px(12.))
                        .min_h(px(67.))
                        .line_height(px(18.15))
                        .child(detail)
                        .child(
                            div()
                                .mt(px(4.))
                                .text_size(px(10.))
                                .line_height(px(16.5))
                                .text_color(p.muted)
                                .child(tradeoff),
                        ),
                )
                .child(self.developer_range(Field::Transition, window, cx))
                .child(note(
                    "越大越舒缓；默认 1.10 秒。这里是 1× 下的时长，同时受整体切换速度调节。",
                ));
            for field in [Field::Strength, Field::Width, Field::Offset, Field::Fill] {
                controls = controls.child(self.developer_range(field, window, cx));
            }
            let held = self.developer.comparing;
            let disabled = mode == "baseline";
            let audit = "rhine-dev-compare".to_owned();
            let compare = div()
                .on_children_prepainted(move |bounds, _, cx| {
                    twilight_ui::audit::record(audit.clone(), bounds, cx)
                })
                .id("rhine-dev-compare")
                .track_focus(&self.developer.compare_focus)
                .tab_stop(!disabled)
                .role(Role::Button)
                .aria_toggled(if held { Toggled::True } else { Toggled::False })
                .aria_disabled(disabled)
                .flex_1()
                .px(px(10.))
                .py(px(6.))
                .text_size(px(10.))
                .line_height(px(15.))
                .border_1()
                .rounded(px(2.))
                .border_color(if held { p.accent } else { p.line })
                .when(held, |d| d.bg(p.accent.opacity(0.08)).text_color(p.accent))
                .when(!disabled, |d| d.cursor_pointer())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, _, w, cx| {
                        if !disabled {
                            w.focus(&v.developer.compare_focus, cx);
                            v.developer_compare(true, cx);
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|v, _, _, cx| {
                        v.developer_compare(false, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|v, _, _, cx| v.developer_compare(false, cx)),
                )
                .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        v.developer_compare(true, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .on_key_up(cx.listener(|v, e: &KeyUpEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        v.developer_compare(false, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(if held {
                    "原版 · 松开恢复"
                } else {
                    "按住看原版"
                });
            controls = controls.child(div().flex().gap(px(7.)).mt(px(13.)).child(compare).child(
                self.developer_button("rhine-dev-lighting-reset", "重置", Action::Reset(false), cx),
            ));
            if self.mode != ReadingMode::Shelf {
                controls = controls.child(
                    div()
                        .mt(px(8.))
                        .text_color(p.muted)
                        .text_size(px(10.))
                        .child("专辑详情沿用原选中光；返回专辑架后恢复排光对比。"),
                );
            }
        }
        panel = panel.child(controls);
        panel.into_any_element()
    }
    pub(super) fn developer_view(
        &mut self,
        w: f32,
        h: f32,
        portrait: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.developer.observers.is_empty() {
            let focus = self.developer.compare_focus.clone();
            self.developer
                .observers
                .push(cx.on_blur(&focus, window, |v, _, cx| v.developer_compare(false, cx)));
            self.developer
                .observers
                .push(cx.observe_window_activation(window, |v, w, cx| {
                    if !w.is_window_active() {
                        v.developer_release(cx);
                    }
                }));
            self.developer.observers.push(cx.observe_window_visibility(
                window,
                |v, visibility, _, cx| {
                    if !visibility.is_visible() {
                        v.developer_release(cx);
                    }
                },
            ));
        }
        let expanded = self.developer.expanded(w, h);
        if (!expanded || !self.preferences.developer_mode) && self.developer.comparing {
            self.developer_compare(false, cx);
        }
        let p = Palette::from_tone(self.preferences.theme);
        let left = if w <= 540. {
            20.
        } else if w <= 1100. {
            25.
        } else {
            40.
        };
        let top = if portrait {
            150.
        } else if w >= 1800. {
            190.
        } else if w <= 540. {
            125.
        } else if w <= 1100. {
            140.
        } else {
            160.
        };
        let width = if w <= 760. || h <= 650. {
            248f32.min(w - 40.)
        } else if w <= 1100. {
            254.
        } else {
            272.
        };
        let height = (h - if portrait {
            235.
        } else if w >= 1800. {
            290.
        } else {
            260.
        })
        .max(50.);
        let max = f32::from(self.developer.scroll.max_offset().y).max(0.);
        let has_scroll = max > 0.5;
        let mut stack = div()
            .id("rhine-dev-stack")
            .w_full()
            .max_h(px(height))
            .pb(px(3.))
            .overflow_y_scroll()
            .track_scroll(&self.developer.scroll)
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(has_scroll, |d| d.pr(px(10.)))
            .on_scroll(|_, _, cx| cx.stop_propagation());
        if self.preferences.motion_debug {
            stack =
                stack.child(self.developer_panel(true, self.developer.motion_expanded, window, cx));
        }
        if self.preferences.developer_mode {
            stack = stack.child(self.developer_panel(false, expanded, window, cx));
        }
        let mut root = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .max_h(px(height))
            .child(stack);
        if has_scroll {
            let thumb = (height * height / (height + max)).max(24.);
            let travel = (height - thumb).max(1.);
            let offset = f32::from(self.developer.scroll.offset().y);
            root = root.child(
                div()
                    .id("rhine-dev-scrollbar")
                    .absolute()
                    .top_0()
                    .right_0()
                    .w(px(10.))
                    .h(px(height))
                    .bg(p.panel)
                    .child(
                        div()
                            .absolute()
                            .top(px((-offset / max).clamp(0., 1.) * travel))
                            .left(px(2.))
                            .w(px(6.))
                            .h(px(thumb))
                            .rounded(px(3.))
                            .bg(p.muted),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            v.developer.bar_drag = Some((
                                f32::from(e.position.y),
                                v.developer.scroll.offset().y.into(),
                                max / travel,
                            ));
                            w.prevent_default();
                            cx.stop_propagation();
                        }),
                    ),
            );
        }
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            let values = Field::ALL.map(|f| (f.key(), self.developer_value(f)));
            let disabled = Field::ALL
                .into_iter()
                .filter(|f| self.developer_range_disabled(*f))
                .map(|f| f.key())
                .collect::<Vec<_>>();
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("rhine-developer".into(),serde_json::json!({"values":values,"disabled":disabled,"lighting":self.preferences.lighting,"effective":self.scene.lighting,"motionSpeed":self.preferences.motion_speed,"lightingEnabled":self.preferences.developer_mode,"motionEnabled":self.preferences.motion_debug,"lightingExpanded":expanded,"motionExpanded":self.developer.motion_expanded,"comparing":self.developer.comparing,"compareFocused":self.developer_compare_focused(window),"dragging":self.developer.drag.is_some(),"scroll":offset_or_zero(&self.developer.scroll)}).to_string());
        }
        root.into_any_element()
    }
}
fn offset_or_zero(scroll: &ScrollHandle) -> f32 {
    f32::from(scroll.offset().y)
}

#[cfg(test)]
mod tests {
    use super::Field;
    #[test]
    fn source_slider_steps_and_endpoints() {
        assert_eq!(Field::Motion.key_value("right", 1.), Some(1.05));
        assert_eq!(Field::DayGain.key_value("left", 11.), Some(10.9));
        assert_eq!(Field::Offset.key_value("left", -6.), Some(-6.));
        assert_eq!(Field::Width.key_value("end", 1.35), Some(2.5));
        assert_eq!(Field::Transition.key_value("home", 1.1), Some(0.4));
    }
}
