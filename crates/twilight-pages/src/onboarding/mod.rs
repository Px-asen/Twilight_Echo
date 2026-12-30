//! Native full-window first-run scenes. The Core owns the draft/visited contract;
//! the desktop owns live actions, device changes and the final settings transaction.
use super::*;
use gpui::{
    App, Div, ElementId, Hsla, IntoElement, StatefulInteractiveElement,
};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};
use twilight_core::onboarding::{Flow, Scene};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrSlider, UiLocale, l};
mod scenes;
mod rise;
mod finish;
mod usage;
mod scene_motion;
mod scene_number;
mod primary_button;
mod sky;
mod parallax;
pub use sky::CaptureTime as SkyCaptureTime;
pub use scene_number::NumberCaptureTime;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub flow: Flow,
    pub session: u64,
    pub live: Value,
    pub playing: bool,
    pub expanded: bool,
    pub busy: bool,
    pub tone: bool,
    pub message: String,
    pub devices: Value,
    pub discover: bool,
    pub audio_error: String,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Next,
    Back,
    Go(Scene),
    Finish(Option<String>),
    Pick(String, Value),
    Live(String, Value),
    PlayerPage(bool),
    Expand,
    Folder,
    Remove(String),
    Picture,
    Devices,
    Device(String),
    Tone,
    Volume(f64),
    Gain,
    Lyrics,
    Close,
}
fn col() -> Div {
    div().flex().flex_col().min_w_0().flex_shrink_0()
}
fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .min_w_0()
        .flex_shrink_0()
}
const PANEL_RADIUS: f32 = 16.;

// Each full-width row paints its own hover fill inside the panel's 1px border.
fn panel_row(width: f32) -> Div {
    row()
        .w(px(width - 2.))
        .rounded(px(PANEL_RADIUS - 1.))
        .justify_between()
        .px(px(20.))
}
fn txt(s: impl Into<String>, size: f32, c: Hsla) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.52))
        .text_color(c)
        .child(s.into())
}
fn glyph(id: &str, size: f32, ink: Hsla) -> AnyElement {
    let name = match id {
        "server" => "hard-drives",
        "link" => "circles-three-plus",
        "qrcode" => "qr-code",
        "sliders-h" => "sliders-horizontal",
        "minus" => "minus-square",
        "bars" => "rows",
        "th-large" => "circles-four",
        "bolt" => "lightning",
        "power-off" => "power",
        "inbox" => "tray",
        "window-maximize" => "picture-in-picture",
        "circle" => "circle-half",
        "moon" => "moon-stars",
        "times" => "x",
        v => v,
    };
    twilight_ui::icons::phosphor_glyph_svg(name, twilight_theme::ThemeIconFamily::Outline)
        .map(|svg| ui_svg_icon(svg, px(size), ink))
        .unwrap_or_else(|| twilight_ui::icons::prime_icon(id, px(size), ink))
}
fn shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> gpui::BoxShadow {
    gpui::BoxShadow {
        inset: false,
        color,
        offset: gpui::point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
    }
}
fn accent_hex(id: &str) -> u32 {
    match id {
        "violet" => 0x8b5cf6,
        "emerald" => 0x10b981,
        "rose" => 0xe11d48,
        "amber" => 0xf59e0b,
        "slate" => 0x334155,
        _ => 0x2563eb,
    }
}
fn color(x: u32) -> Hsla {
    rgb(x).into()
}
// Keep the modal tab order independent of the obscured application window.
type FocusEntry = (
    FocusHandle,
    Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
);
type Order = Rc<RefCell<Vec<FocusEntry>>>;
struct Ui<'a> {
    rise:rise::Stage,
    m: &'a Model,
    bus: &'a DialogsActions,
    order: Order,
    locale: UiLocale,
    accent: Hsla,
    ink: Hsla,
    muted: Hsla,
    faint: Hsla,
    card: Hsla,
    line: Hsla,
    dark: bool,
    width: f32,
    body: f32,
}

fn scene_label(step: Scene, locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => step.label(),
        UiLocale::EnUs => match step {
            Scene::Welcome => "Welcome",
            Scene::Usage => "Listening Habits",
            Scene::Local => "Local Library",
            Scene::Streaming => "Streaming",
            Scene::Player => "Player Layout",
            Scene::Audio => "Audio Output",
            Scene::System => "Taskbar & Background",
            Scene::Finish => "Finish",
        },
    }
}
impl Ui<'_> {
    fn focus_entry(&self, key: &str, w: &mut Window, cx: &mut App) -> FocusEntry {
        let handle = w
            .use_keyed_state(ElementId::from(format!("focus-{key}")), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let entry = (handle, Rc::new(std::cell::Cell::new(None)));
        self.order.borrow_mut().push(entry.clone());
        entry
    }
    fn action(
        &self,
        id: &str,
        label: &str,
        action: Action,
        enabled: bool,
        role: gpui::Role,
        selected: Option<bool>,
        mut base: Div,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let key = format!("onb-{id}");
        let track = key.clone();
        let seq = self.m.flow.serial;
        let bus = self.bus.clone();
        let keybus = bus.clone();
        let kb = action.clone();
        let on = enabled && !self.m.busy;
        let ring = self.accent;
        let primary = id == "primary";
        let usage_card = id.starts_with("usage-");
        let feature = self.m.flow.scene == Scene::Finish && id == "lyrics";
        let ghost = self.m.flow.scene == Scene::Finish && id == "other-home";
        let tint = ring.opacity(if ghost { 0.06 } else { 0.10 });
        let hover_fill = base.style().background.as_ref()
            .and_then(|fill| fill.color()?.as_solid())
            .filter(|fill| fill.a > 0.)
            .map_or(tint, |fill| fill.blend(tint));
        let el = base
            .outset_shadow_cutout()
            .id(key.clone())
            .accessibility_id(key.clone())
            .role(role)
            .aria_label(label.to_owned())
            .when_some(selected, |e, v| e.aria_toggled(v.into()));
        let entry = on.then(|| self.focus_entry(&key, w, cx));
        let mark = entry.as_ref().map(|(_, b)| b.clone());
        let inside =
            !matches!(id, "primary" | "back" | "skip" | "close") && !id.starts_with("progress-");
        let el = if let Some((f, _)) = entry {
            el.track_focus(&f)
                .tab_stop(true)
                .cursor_pointer()
                .focus_visible(move |s| {
                    s.shadow(vec![gpui::BoxShadow {
                        inset: false,
                        color: ring,
                        offset: gpui::point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(2.),
                    }])
                })
                .when(!primary && !usage_card && !feature, |e| {
                    e.hover(move |s| s.bg(hover_fill))
                })
                .when(feature, |e| e.hover(move |s| s.border_color(ring.opacity(0.5))))
                .on_click(move |_, w, cx| {
                    f.focus(w, cx);
                    bus.dispatch(&DialogsAction::Onboarding(seq, action.clone()));
                    cx.stop_propagation()
                })
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        keybus.dispatch(&DialogsAction::Onboarding(seq, kb.clone()));
                        w.prevent_default();
                        cx.stop_propagation()
                    }
                })
        } else {
            el.opacity(if primary||selected == Some(true) { 1. } else { 0.46 })
        };
        let el=if primary {primary_button::bind(el,w,cx)}else{el};
        div()
            .flex()
            .min_w_0()
            .on_children_prepainted(move |bounds, _, cx| {
                if inside && let Some(m) = &mark {
                    m.set(bounds.first().copied())
                }
                twilight_ui::audit::record(track.clone(), bounds, cx)
            })
            .child(el)
            .into_any_element()
    }
    fn button(
        &self,
        id: &str,
        label: &str,
        a: Action,
        on: bool,
        sel: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let button=if id=="primary"{primary_button::button(self,label,on&&!self.m.busy,w,cx)}else{
            row().justify_center().gap(px(8.)).px(px(18.)).min_h(px(if id=="back"{42.}else{36.}))
                .rounded_full().border_1().border_color(if sel{self.accent}else{self.line}).bg(if sel{self.accent}else{self.card})
                .text_color(if sel{color(0xffffff)}else{self.ink}).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(label.to_owned())
        };
        self.action(id, label, a, on, gpui::Role::Button, None, button, w, cx)
    }

    fn surface(&self) -> Div {
        col()
            .w_full()
            .rounded(px(PANEL_RADIUS))
            .border_1()
            .border_color(self.line)
            .bg(self.card)
    }
    fn pick(&self, k: &str, v: impl Into<Value>) -> Action {
        Action::Pick(k.into(), v.into())
    }
    fn live(&self, k: &str, v: impl Into<Value>) -> Action {
        Action::Live(k.into(), v.into())
    }
    fn head(&self, kicker: &str, before: &str, em: &str, after: &str, desc: &str) -> Div {
        let sz = (self.width * 0.046).clamp(30., 52.);
        let ink = self.ink;
        let a = self.accent;
        let k = row()
            .gap(px(12.))
            .child(div().w(px(24.)).h(px(1.)).bg(a.opacity(0.32)))
            .child(txt(kicker, 13., a).font_weight(FontWeight::SEMIBOLD))
            .child(div().w(px(24.)).h(px(1.)).bg(a.opacity(0.32)));
        let mut h = col().items_center().gap(px(13.)).child(self.rise.row("p","onb-kicker",k)).child(self.rise.row("h1","onb-title",row()
                .justify_center()
                .flex_wrap()
                .child(txt(before, sz, ink).line_height(px(sz * 1.14)))
                .child(txt(em, sz, a).line_height(px(sz * 1.14)))
                .child(txt(after, sz, ink).line_height(px(sz * 1.14)))
                .font_weight(FontWeight::BOLD)));
        if !desc.is_empty() {
            h = h.child(self.rise.row("p","onb-subtitle",txt(desc, 15., self.muted)
                    .text_center()
                    .max_w(px(self.width.min(545.)))))
        }
        h
    }
    fn choice(
        &self,
        id: &str,
        title: &str,
        description: &str,
        icon: &str,
        selected: Option<bool>,
        width: f32,
        a: Action,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let hot = selected == Some(true);
        if self.m.flow.scene==Scene::Usage{return usage::card(self,id,title,description,icon,hot,a,w,cx);}
        let available = id != "exclusive" || self.m.devices["exclusiveAvailable"] == true;
        let mut card = col()
            .relative()
            .items_center()
            .justify_center()
            .w(px(width))
            .min_h(px(if self.width < 640. { 110. } else { 150. }))
            .px(px(if self.width < 640. { 10. } else { 18. }))
            .py(px(if self.width < 640. { 14. } else { 24. }))
            .gap(px(10.))
            .rounded(px(20.))
            .border_2()
            .border_color(if hot { self.accent } else { self.line })
            .bg(if hot {
                self.accent.opacity(0.13)
            } else {
                self.card
            })
            .shadow(self.choice_shadows(hot, cx))
            .child(glyph(icon, 36., self.accent))
            .child(
                txt(title, 17., self.ink)
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(txt(description, 12., self.muted).text_center());
        if hot {
            card = card.child(
                div()
                    .absolute()
                    .top(px(9.))
                    .right(px(9.))
                    .size(px(19.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(self.accent)
                    .child(twilight_ui::icons::prime_icon(
                        "check",
                        px(10.),
                        color(0xffffff),
                    )),
            )
        }
        self.rise.card(hot,true,self.action(
            id,
            title,
            a,
            available,
            gpui::Role::RadioButton,
            Some(hot),
            card,
            w,
            cx,
        ))
    }
    fn choice_shadows(&self, selected: bool, cx: &App) -> Vec<gpui::BoxShadow> {
        let mut shadows = if self.dark {
            vec![shadow(color(0).opacity(0.42), 20., 70., 0.)]
        } else {
            cx.global::<ActiveThemeState>().runtime.css_variables.get("--te-glass-shadow")
                .map(|value| twilight_ui::theme_cx::parse_css_shadows(value))
                .unwrap_or_else(|| vec![shadow(color(0x5646a0).opacity(0.16), 20., 70., 0.)])
        };
        if selected {
            shadows.push(shadow(self.accent.opacity(0.12), 0., 0., 4.));
            shadows.push(shadow(self.accent.opacity(0.22), 14., 44., 0.));
        }
        // CSS blur lengths are diameters. GPUI paints out to three Gaussian sigmas.
        for shadow in &mut shadows {
            shadow.blur_radius = shadow.blur_radius * 0.5;
        }
        self.rise.include_card_shadows(&shadows);
        shadows
    }
    fn toggle(
        &self,
        id: &str,
        title: &str,
        desc: &str,
        on: bool,
        a: Action,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let track = row()
            .w(px(39.))
            .h(px(22.))
            .px(px(3.))
            .rounded_full()
            .bg(if on {
                self.accent
            } else {
                self.faint.opacity(0.32)
            })
            .when(on, |e| e.justify_end())
            .child(div().size(px(16.)).rounded_full().bg(rgb(0xffffff)));
        self.action(
            id,
            title,
            a,
            true,
            gpui::Role::Switch,
            Some(on),
            panel_row(self.body)
                .gap(px(14.))
                .py(px(12.))
                .child(
                    col()
                        .flex_1()
                        .child(txt(title, 15., self.ink).font_weight(FontWeight::SEMIBOLD))
                        .child(txt(desc, 12., self.muted)),
                )
                .child(track),
            w,
            cx,
        )
    }
    fn pills(
        &self,
        key: &str,
        opts: &[(&str, &str)],
        cur: &str,
        live: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> Div {
        let mut r = row()
            .flex_wrap()
            .justify_center()
            .p(px(4.))
            .gap(px(3.))
            .rounded(px(22.))
            .bg(self.card)
            .border_1()
            .border_color(self.line);
        for &(v, title) in opts {
            let on = v == cur;
            let a = if live {
                self.live(key, v)
            } else {
                self.pick(key, v)
            };
            let disabled = (key == "playerBar.visibility"
                || key == "playerBar.playingPageVisibility")
                && v == "autoHide"
                && self.bar_mode() == "standard";
            r = r.child(
                self.action(
                    &format!("{key}-{v}"),
                    title,
                    a,
                    !disabled,
                    gpui::Role::RadioButton,
                    Some(on),
                    row()
                        .min_h(px(29.))
                        .px(px(13.))
                        .rounded_full()
                        .justify_center()
                        .bg(if on {
                            self.accent
                        } else {
                            self.card.opacity(0.)
                        })
                        .child(txt(title, 12., if on { color(0xffffff) } else { self.ink })),
                    w,
                    cx,
                ),
            )
        }
        r
    }
    fn bar_mode(&self) -> &str {
        let d = &self.m.flow.draft["playerBar"];
        if self.m.playing && d["playingPageMode"] != "inherit" {
            d["playingPageMode"].as_str().unwrap_or("compact")
        } else {
            d["mode"].as_str().unwrap_or("standard")
        }
    }
    fn section(&self) -> Div {
        col().w(px(self.body)).items_center().gap(px(13.))
    }
    fn note(&self, s: &str) -> Div {
        txt(s, 12., self.faint).text_center()
    }
}
pub(super) fn render(
    m: &Model,
    bus: &DialogsActions,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let dark = match m.live["theme"].as_str() {
        Some("pureWhite" | "light") => false,
        Some("dark") => true,
        _ => cx.global::<ActiveThemeState>().system_is_dark,
    };
    let width = f32::from(w.viewport_size().width);
    let height = f32::from(w.viewport_size().height);
    let ax = m.live[if dark {
        "darkAccentColor"
    } else {
        "lightAccentColor"
    }]
    .as_str()
    .unwrap_or("blue");
    let accent = accent_hex(ax);
    let u = Ui {
        rise:rise::Stage::new(m,dark,w,cx),
        m,
        bus,
        order: Rc::new(RefCell::new(Vec::new())),
        locale,
        accent: color(accent),
        ink: color(if dark { 0xf2f0e9 } else { 0x172033 }),
        muted: color(if dark { 0xafaeb2 } else { 0x5b6472 }),
        faint: color(if dark { 0x88888c } else { 0x777e8c }),
        card: color(if dark { 0x202024 } else { 0xfafafb }).opacity(0.9),
        line: color(if dark { 0xffffff } else { 0x172033 }).opacity(0.11),
        width,
        body: (width - 56.).clamp(210., 560.),
        dark,
    };
    let scene = m.flow.scene;
    let idx = m.flow.index();
    let steps = m.flow.steps();
    let serial = m.flow.serial;
    let mut dots = row().justify_center().gap(px(10.)).pt(px(21.)).pb(px(6.));
    for (i, step) in steps.iter().enumerate() {
        dots = dots.child(
            u.action(
                &format!("progress-{i}"),
                scene_label(*step, locale),
                Action::Go(*step),
                i != idx && m.flow.visited.contains(step),
                gpui::Role::Button,
                Some(i == idx),
                row().h(px(18.)).rounded_full().items_center().child(
                    div()
                        .w(px(if idx == i { 30. } else { 8. }))
                        .h(px(8.))
                        .rounded_full()
                        .bg(u
                            .accent
                            .opacity(if idx == i || i < idx { 0.94 } else { 0.3 })),
                ),
                w,
                cx,
            ),
        );
    }
    let prefix=u.order.borrow().len();
    let mut main = u.scene(w,cx);
    u.rise.resolve(w,cx);
    if !m.message.is_empty() && scene != Scene::Finish {
        main = main.child(twilight_shell::user_notice::setup_message(locale, &m.message, "wizard-message").text_size(px(13.)).text_color(color(0xf06473)).text_center())
    }
    let motion = m.live["motionPreference"] != "off"
        && m.live["motionPreference"] != "reduced"
        && !(m.live["motionPreference"] == "system" && m.live["reducedMotion"] == true);
    let [mx,my]=parallax::follow(motion,w,cx);
    let bg=backdrop(m,dark,accent,[-28.*mx,-20.*my],w,cx);
    let (main,leaving)=scene_motion::present(main.into_any_element(),m.session,scene,m.flow.backward,motion,m.live["blurEffect"]!=false,w,cx);
    if leaving {u.order.borrow_mut().truncate(prefix);}
    let scroll = w
        .use_keyed_state(
            ElementId::from(format!("onb-scroll-{}-{serial}", m.session)),
            cx,
            |_, _| gpui::ScrollHandle::new(),
        )
        .read(cx)
        .clone();
    let undecided = m.flow.draft["usage"].is_null();
    let primary = if m.busy {
        l(locale, "正在保存…", "Saving…")
    } else if scene != Scene::Finish {
        l(locale, "继续  →", "Continue  →")
    } else {
        let f = m.flow.finish("local", None);
        if f.destination == "streaming-login" {
            l(locale, "保存并登录", "Save & Sign In")
        } else if f.market {
            l(locale, "打开扩展中心", "Open Extensions")
        } else if f.mini {
            l(locale, "打开迷你播放器", "Open Mini Player")
        } else if f.destination == "streaming" {
            l(locale, "打开在线音乐", "Open Streaming")
        } else {
            l(locale, "打开本地曲库", "Open Local Library")
        }
    };
    let mut right = row().gap(px(10.));
    if idx > 0 {
        right = right.child(u.button(
            "back",
            l(locale, "返回", "Back"),
            Action::Back,
            true,
            false,
            w,
            cx,
        ))
    }
    right = right.child(u.button(
        "primary",
        primary,
        if scene == Scene::Finish {
            Action::Finish(None)
        } else {
            Action::Next
        },
        m.flow.can_next(),
        true,
        w,
        cx,
    ));
    let mut foot = row()
        .w_full()
        .justify_between()
        .px(px((width * 0.06).clamp(24., 72.)))
        .pt(px(if height<=880.{10.}else{14.}))
        .pb(px(if height<=880.{18.}else{26.}));
    if scene != Scene::Finish {
        let skip_label = if undecided {
            l(locale, "跳过引导", "Skip Setup")
        } else {
            l(locale, "保存并开始使用", "Save & Start")
        };
        foot = foot.child(u.action(
            "skip",
            skip_label,
            Action::Finish(None),
            true,
            gpui::Role::Button,
            None,
            div().rounded_full().p(px(8.)).child(txt(skip_label, 12., u.faint)),
            w,
            cx,
        ))
    } else {
        foot = foot.child(div())
    }
    let close = u.action(
        "close",
        l(locale, "关闭窗口", "Close Window"),
        Action::Close,
        true,
        gpui::Role::Button,
        None,
        div()
            .size(px(40.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .child(twilight_ui::icons::prime_icon("times", px(12.), u.ink)),
        w,
        cx,
    );
    let scope = w
        .use_keyed_state(
            ElementId::from(format!("onb-scope-{}-{serial}", m.session)),
            cx,
            |w, cx| {
                let f = cx.focus_handle();
                f.focus(w, cx);
                f
            },
        )
        .read(cx)
        .clone();
    let hint = if !m.message.is_empty() && scene == Scene::Finish {
        twilight_shell::user_notice::setup_message(locale, &m.message, "finish-message").text_size(px(13.)).text_color(color(0xf06473))
    } else {
        txt(
            l(
                locale,
                "回车键继续 · 方向键切换",
                "Enter to continue · Arrow keys to switch",
            ),
            12.,
            u.faint,
        )
    };
    let finish_scene=scene==Scene::Finish;
    let short=w.viewport_size().height.as_f32()<=880.;
    let order = u.order;
    let keybus = bus.clone();
    let number=scene_number::render(m,idx,steps.len(),motion,u.accent,w,cx);
    div()
        .bg(
            m.live["appBackground"]["global"][if dark { "dark" } else { "light" }]
                .as_str()
                .and_then(twilight_ui::theme_cx::parse_css_color)
                .unwrap_or_else(|| color(if dark { 0x17181a } else { 0xf4f4f7 })),
        )
        .id("onboarding-full-window")
        .when(motion,|d|d.on_mouse_move(|_,w,_|w.refresh()))
        .size_full()
        .relative()
        .occlude()
        .role(gpui::Role::Dialog)
        .aria_label(l(locale, "首次使用引导", "Welcome Wizard"))
        .track_focus(&scope)
        .overflow_hidden()
        .child(bg)
        .child(
            number.absolute()
                .right(px((width * 0.05).clamp(20., 64.) - 14. * mx))
                .bottom(px((height * 0.12).clamp(64., 120.) - 10. * my)),
        )
        .child(
            col()
                .size_full()
                .pt(px(25.))
                .child(dots)
                .child(
                    div()
                        .id("onb-viewport")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .child(
                            col()
                                .min_h_full()
                                .w_full()
                                .items_center()
                                .pt(px(if finish_scene&&short{18.}else{24.}))
                                .pb(px(if finish_scene&&short{12.}else{16.}))
                                .when(!finish_scene,|d|d.child(div().flex_1()))
                                .child(main)
                                .child(div().flex_1()),
                        ),
                )
                .child(foot.when(width > 650., |b| b.child(hint)).child(right)),
        )
        .child(div().absolute().top_0().right_0().child(close))
        .on_key_down(move |e, w, cx| {
            match e.keystroke.key.as_str() {
                "tab" => {
                    let stops = order.borrow();
                    if !stops.is_empty() {
                        let cur = w
                            .focused(cx)
                            .and_then(|f| stops.iter().position(|(h, _)| *h == f));
                        let n = stops.len();
                        let (handle, mark) = &stops[if e.keystroke.modifiers.shift {
                            cur.map_or(n - 1, |i| (i + n - 1) % n)
                        } else {
                            cur.map_or(0, |i| (i + 1) % n)
                        }];
                        handle.focus(w, cx);
                        if let Some(b) = mark.get() {
                            let view = scroll.bounds();
                            let dy = if b.top() < view.top() {
                                view.top() - b.top() + px(5.)
                            } else if b.bottom() > view.bottom() {
                                view.bottom() - b.bottom() - px(5.)
                            } else {
                                px(0.)
                            };
                            if dy != px(0.) {
                                let mut offset = scroll.offset();
                                offset.y += dy;
                                scroll.set_offset(offset);
                                w.refresh();
                            }
                        }
                    }
                }
                "right" if scope.is_focused(w) && scene != Scene::Finish => {
                    keybus.dispatch(&DialogsAction::Onboarding(serial, Action::Next))
                }
                "enter" if scope.is_focused(w) => keybus.dispatch(&DialogsAction::Onboarding(
                    serial,
                    if scene == Scene::Finish {
                        Action::Finish(None)
                    } else {
                        Action::Next
                    },
                )),
                "left" if scope.is_focused(w) => {
                    keybus.dispatch(&DialogsAction::Onboarding(serial, Action::Back))
                }
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation()
        })
        .into_any_element()
}
fn backdrop(m: &Model, dark: bool, accent: u32, parallax:[f32;2], w: &mut Window, cx: &mut App) -> AnyElement {
    let global = &m.live["appBackground"]["global"];
    if global["kind"] == "image"
        && let Some(path) = m.live["imagePath"].as_str().filter(|v| !v.is_empty())
    {
        return div()
            .size_full()
            .absolute()
            .child(
                gpui::img(twilight_ui::icons::resolve_image_source(path))
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgb(if dark { 0x101319 } else { 0xffffff }).opacity(0.72)),
            )
            .into_any_element();
    }
    sky::render(m,dark,accent,parallax,w,cx)
}
