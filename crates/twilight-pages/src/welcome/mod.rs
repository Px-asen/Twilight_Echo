//! Welcome. Shown on a fresh install and once after upgrading from the classic interface.
//!
//! The window frosts over, the wordmark writes itself across the glass, then glides up to make
//! room for the one question that matters here: which interface to use. The app behind the glass
//! follows the selection as it changes, so the choice previews itself before it is confirmed.
//! Confirming melts the glass away and leaves the chosen interface in place.
mod cards;
mod lettering;
mod veil;

use gpui::{
    AnyElement, App, Bounds, BoxShadow, ClickEvent, Context, ContentMask, Element, ElementId, EventEmitter,
    FocusHandle, Focusable, FontWeight, GlobalElementId, Hsla, InspectorElementId, InteractiveElement, IntoElement,
    KeyDownEvent, LayoutId, MouseButton, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Task, Window, WindowControlArea, WindowsSurfaceSource, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::FluentBuilder, px, rgb, svg,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use twilight_gpu_fx::{
    backdrop_blur::{BackdropBlurCache, BackdropBlurSurface},
    lyric_viewport_mask::GroupOpacitySurface,
};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, CubicBezier, UiLocale, l, surface_motion::WindowMotionExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edition {
    Nova,
    Classic,
}

impl Edition {
    fn index(self) -> usize {
        match self {
            Self::Nova => 0,
            Self::Classic => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeReason {
    /// A fresh install; the setup wizard follows.
    FirstRun,
    /// The first launch after updating from a build without the new interface.
    Upgrade,
    /// Opened again from Settings.
    Replay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeEvent {
    /// The selection changed; show it behind the glass without saving it.
    Preview(Edition),
    /// The person chose; save it. The screen is now leaving.
    Confirm(Edition),
    /// The screen has gone and can be dropped.
    Finished,
}

// Timeline, in seconds from opening.
const FROST_SECS: f32 = 0.9;
const WRITE_AT: f32 = 0.4;
const WRITE_SECS: f32 = 2.4;
const GLIDE_AT: f32 = 2.5;
const GLIDE_SECS: f32 = 1.3;
const SHEEN_AT: f32 = 2.9;
const SHEEN_SECS: f32 = 1.4;
const UI_AT: f32 = 2.8;
const STAGGER: f32 = 0.1;
const RISE_SECS: f32 = 1.1;
const END: f32 = UI_AT + STAGGER * 5. + RISE_SECS;
const LEAVE_SECS: f32 = 0.95;
const LEAVE_REDUCED_SECS: f32 = 0.24;
/// How much faster the intro runs once someone asks to skip it.
const WARP: f32 = 5.;

const EASE_OUT: CubicBezier = CubicBezier { x1: 0.16, y1: 1., x2: 0.3, y2: 1. };
const EASE_PEN: CubicBezier = CubicBezier { x1: 0.42, y1: 0.06, x2: 0.42, y2: 1. };
const EASE_GLIDE: CubicBezier = CubicBezier { x1: 0.6, y1: 0., x2: 0.18, y2: 1. };
const EASE_IN_OUT: CubicBezier = CubicBezier { x1: 0.45, y1: 0., x2: 0.25, y2: 1. };
const EASE_LEAVE: CubicBezier = CubicBezier { x1: 0.4, y1: 0., x2: 0.2, y2: 1. };
const EASE_SWITCH: CubicBezier = CubicBezier { x1: 0.3, y1: 0., x2: 0.1, y2: 1. };

fn span(t: f32, at: f32, secs: f32) -> f32 {
    ((t - at) / secs).clamp(0., 1.)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A value easing towards its latest target.
#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    at: Instant,
    secs: f32,
}

impl Fade {
    fn new(value: f32) -> Self {
        Self { from: value, to: value, at: Instant::now(), secs: 0. }
    }
    fn progress(&self) -> f32 {
        if self.secs <= 0. { 1. } else { (self.at.elapsed().as_secs_f32() / self.secs).min(1.) }
    }
    fn value(&self) -> f32 {
        lerp(self.from, self.to, EASE_SWITCH.sample(self.progress()))
    }
    fn set(&mut self, to: f32, secs: f32) {
        if to != self.to {
            self.from = self.value();
            self.to = to;
            self.at = Instant::now();
            self.secs = secs;
        }
    }
}

pub struct WelcomeView {
    focus: FocusHandle,
    reason: WelcomeReason,
    selected: Edition,
    /// 0 with Nova selected, 1 with Classic; moves between them.
    pick: Fade,
    hover: [Fade; 2],
    button_hover: Fade,
    opened: Instant,
    /// When skipping began and the timeline position at that moment.
    warp: Option<(Instant, f32)>,
    leaving: Option<Instant>,
    reduced: bool,
    veil: veil::Caches,
    rise: [BackdropBlurCache; 5],
    /// Where the wordmark comes to rest, as laid out this frame.
    slot: Rc<Cell<Option<Bounds<Pixels>>>>,
    exit: Option<Task<()>>,
}

impl EventEmitter<WelcomeEvent> for WelcomeView {}

impl Focusable for WelcomeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WelcomeView {
    /// `current` is the interface in use now. New and upgrading installs start on Nova;
    /// replaying from Settings starts on whatever is in use.
    pub fn new(reason: WelcomeReason, current: Edition, cx: &mut Context<Self>) -> Self {
        let selected = match reason {
            WelcomeReason::Replay => current,
            _ => Edition::Nova,
        };
        Self {
            focus: cx.focus_handle(),
            reason,
            selected,
            pick: Fade::new(selected.index() as f32),
            hover: [Fade::new(0.), Fade::new(0.)],
            button_hover: Fade::new(0.),
            opened: Instant::now(),
            warp: None,
            leaving: None,
            reduced: cx.reduce_motion(),
            veil: Default::default(),
            rise: Default::default(),
            slot: Default::default(),
            exit: None,
        }
    }

    pub fn reason(&self) -> WelcomeReason {
        self.reason
    }

    pub fn selected(&self) -> Edition {
        self.selected
    }

    pub fn is_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    fn clock(&self) -> f32 {
        if self.reduced {
            return END + self.opened.elapsed().as_secs_f32();
        }
        let real = self.opened.elapsed().as_secs_f32();
        match self.warp {
            None => real,
            Some((at, from)) => {
                let since = at.elapsed().as_secs_f32();
                let fast = from + since * WARP;
                if fast < END { fast } else { END + since - (END - from) / WARP }
            }
        }
    }

    fn leave(&self) -> f32 {
        let secs = if self.reduced { LEAVE_REDUCED_SECS } else { LEAVE_SECS };
        self.leaving.map_or(0., |at| (at.elapsed().as_secs_f32() / secs).min(1.))
    }

    fn ready(&self) -> bool {
        self.leaving.is_none() && self.clock() >= UI_AT
    }

    fn skip(&mut self, cx: &mut Context<Self>) {
        let t = self.clock();
        if self.warp.is_none() && t < UI_AT {
            self.warp = Some((Instant::now(), t));
            cx.notify();
        }
    }

    fn select(&mut self, edition: Edition, cx: &mut Context<Self>) {
        if self.leaving.is_some() || edition == self.selected {
            return;
        }
        self.selected = edition;
        self.pick.set(edition.index() as f32, if self.reduced { 0.12 } else { 0.56 });
        cx.emit(WelcomeEvent::Preview(edition));
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            return;
        }
        if !self.ready() {
            self.skip(cx);
            return;
        }
        self.leaving = Some(Instant::now());
        cx.emit(WelcomeEvent::Confirm(self.selected));
        let secs = if self.reduced { LEAVE_REDUCED_SECS } else { LEAVE_SECS };
        self.exit = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f32(secs)).await;
            let _ = this.update(cx, |_, cx| cx.emit(WelcomeEvent::Finished));
        }));
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.leaving.is_some() {
            return;
        }
        if !self.ready() {
            self.skip(cx);
            return;
        }
        match e.keystroke.key.as_str() {
            "left" | "up" => self.select(Edition::Nova, cx),
            "right" | "down" => self.select(Edition::Classic, cx),
            "tab" => self.select(
                if self.selected == Edition::Nova { Edition::Classic } else { Edition::Nova },
                cx,
            ),
            "enter" | "space" => self.confirm(cx),
            "escape" if self.reason == WelcomeReason::Replay => self.confirm(cx),
            _ => {}
        }
    }
}

/// Colours for the glass, picked per theme.
#[derive(Clone, Copy)]
struct Tone {
    dark: bool,
    ink: Hsla,
    soft: Hsla,
    faint: Hsla,
    surface: Hsla,
    surface_hover: Hsla,
    edge: Hsla,
    button: Hsla,
    button_hover: Hsla,
    button_ink: Hsla,
}

impl Tone {
    fn new(dark: bool) -> Self {
        let hex = |c: u32| -> Hsla { rgb(c).into() };
        if dark {
            Self {
                dark,
                ink: hex(0xf5f5f7),
                soft: hex(0xebebf5).opacity(0.62),
                faint: gpui::white().opacity(0.3),
                surface: gpui::white().opacity(0.055),
                surface_hover: gpui::white().opacity(0.085),
                edge: gpui::white().opacity(0.1),
                button: hex(0xf5f5f7),
                button_hover: hex(0xffffff),
                button_ink: hex(0x1d1d1f),
            }
        } else {
            Self {
                dark,
                ink: hex(0x1d1d1f),
                soft: hex(0x3c3c43).opacity(0.66),
                faint: gpui::black().opacity(0.22),
                surface: gpui::white().opacity(0.52),
                surface_hover: gpui::white().opacity(0.72),
                edge: gpui::black().opacity(0.07),
                button: hex(0x1d1d1f),
                button_hover: hex(0x000000),
                button_ink: hex(0xffffff),
            }
        }
    }
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    cards::mix(a.into(), b.into(), t).into()
}

impl Render for WelcomeView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.clock();
        let idle = if self.reduced { 6. } else { t };
        let leave = self.leave();
        let reduced = self.reduced;
        let ready = self.ready();
        let locale = ActiveLocaleState::current(cx);
        let dark = ActiveThemeState::try_global(cx).is_none_or(|s| s.palette.is_dark);
        let tone = Tone::new(dark);
        let stops = lettering::themed_stops(dark);
        let art = lettering::lettering();

        let viewport = w.viewport_size();
        let (vw, vh) = (viewport.width.as_f32(), viewport.height.as_f32());
        let k = (vh / 800.).min(vw / 900.).clamp(0.7, 1.12);
        let mark_w = (430. * k).min(vw - 64.).max(120.);
        let mark_h = mark_w * art.size[1] / art.size[0];

        // Each block rises through a soft focus pull, one after another, and sinks a little
        // on the way out.
        let pose = |i: usize, grow: f32| -> Pose {
            let u = span(t, UI_AT + i as f32 * STAGGER, RISE_SECS);
            let e = EASE_OUT.sample(u);
            let mut p = Pose {
                lift: 26. * k * (1. - e),
                scale: 1. - grow * (1. - e),
                alpha: EASE_OUT.sample((u * 1.6).min(1.)),
                blur: if reduced { 0. } else { 9. * (1. - e) },
            };
            if leave > 0. {
                let q = EASE_LEAVE.sample((leave * 1.45).min(1.));
                p.alpha *= 1. - q;
                if !reduced {
                    p.lift -= 12. * k * q;
                    p.scale *= 1. - 0.025 * q;
                    p.blur += 7. * q;
                }
            }
            p
        };

        let headline = match self.reason {
            WelcomeReason::Upgrade => l(locale, "全新的界面，已经就绪", "A new look is ready"),
            _ => l(locale, "选一个你喜欢的样子", "Choose your look"),
        };
        let subtitle = match self.reason {
            WelcomeReason::Upgrade => l(
                locale,
                "曲库、歌单与设置都原样保留。更习惯原来的样子，也可以继续使用经典版。",
                "Your library, playlists and settings are just as you left them. Prefer the familiar layout? Classic is still here.",
            ),
            _ => l(
                locale,
                "两种界面共用同一个曲库与设置，之后也可以随时在设置中切换。",
                "Both share the same library and settings, and you can switch any time in Settings.",
            ),
        };
        let go = match self.reason {
            WelcomeReason::FirstRun => l(locale, "继续", "Continue"),
            WelcomeReason::Upgrade => l(locale, "开始使用", "Get Started"),
            WelcomeReason::Replay => l(locale, "完成", "Done"),
        };

        let slot = self.slot.clone();
        let stage = {
            let slot = self.slot.clone();
            let caches = self.veil.clone();
            canvas(
                |_, _, _| {},
                move |b, _, w, _| {
                    paint_stage(w, b, Stage { t, idle, leave, reduced, dark, stops, slot: slot.get(), mark_w }, &caches);
                    w.request_animation_frame();
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let mark = div().w(px(mark_w)).h(px(mark_h)).flex_shrink_0().child(
            canvas(move |b, _, _| slot.set(Some(b)), |_, _, _, _| {}).size_full(),
        );

        let headline_el = Posed::new(
            div()
                .text_size(px(34. * k))
                .line_height(px(34. * k * 1.22))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tone.ink)
                .text_center()
                .child(headline),
            pose(0, 0.),
            self.rise[0].clone(),
        );
        let subtitle_el = Posed::new(
            div()
                .max_w(px(540. * k))
                .text_size(px(15. * k))
                .line_height(px(15. * k * 1.6))
                .text_color(tone.soft)
                .text_center()
                .child(subtitle),
            pose(1, 0.),
            self.rise[1].clone(),
        );

        let card_w = (316. * k).min((vw - 64. - 20. * k) * 0.5);
        let mut cards_row = div().flex().flex_row().gap(px(20. * k));
        for edition in [Edition::Nova, Edition::Classic] {
            let i = edition.index();
            let sel = (1. - (self.pick.value() - i as f32).abs()).clamp(0., 1.);
            let hover = self.hover[i].value();
            let mut p = pose(2 + i, 0.05);
            p.lift -= 3. * k * hover;
            p.scale *= 1. + 0.012 * hover;
            let card = self.card(edition, CardLook { sel, hover, idle, width: card_w, k, tone, locale, ready }, &stops, cx);
            cards_row = cards_row.child(Posed::new(card, p, self.rise[2 + i].clone()));
        }

        let bh = self.button_hover.value();
        let mut button_pose = pose(4, 0.04);
        button_pose.scale *= 1. + 0.02 * bh;
        let button = Posed::new(
            div()
                .id("welcome-continue")
                .h(px(46. * k))
                .min_w(px(196. * k))
                .px(px(34. * k))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(mix(tone.button, tone.button_hover, bh))
                .text_color(tone.button_ink)
                .text_size(px(15. * k))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .active(|s| s.opacity(0.82))
                .when(ready, |d| {
                    d.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.confirm(cx))).on_hover(cx.listener(
                        |this, hovered: &bool, _, cx| {
                            this.button_hover.set(if *hovered { 1. } else { 0. }, 0.22);
                            cx.notify();
                        },
                    ))
                })
                .child(go),
            button_pose,
            self.rise[4].clone(),
        );

        let content = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(32.))
            .child(mark)
            .child(div().h(px(30. * k)).flex_shrink_0())
            .child(headline_el)
            .child(div().h(px(10. * k)).flex_shrink_0())
            .child(subtitle_el)
            .child(div().h(px(38. * k)).flex_shrink_0())
            .child(cards_row)
            .child(div().h(px(36. * k)).flex_shrink_0())
            .child(button);

        div()
            .id("welcome")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .track_focus(&self.focus)
            .role(gpui::Role::Dialog)
            .aria_label(l(locale, "欢迎", "Welcome"))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.skip(cx)))
            .child(stage)
            .child(content)
            .child(caption(w, tone, leave))
    }
}

impl WelcomeView {
    fn card(&self, edition: Edition, look: CardLook, stops: &[[f32; 4]; 12], cx: &mut Context<Self>) -> AnyElement {
        let CardLook { sel, hover, idle, width, k, tone, locale, ready } = look;
        let i = edition.index();
        let nova = edition == Edition::Nova;
        let radius = 22. * k;
        let pad = 10. * k;
        let art_h = (width - pad * 2.) * 0.6;
        let (title, body) = match (edition, self.reason) {
            (Edition::Nova, _) => (
                l(locale, "新版", "Nova"),
                l(
                    locale,
                    "封面的色彩铺满整页，海报般的排版，让每首歌都带着自己的颜色。",
                    "Cover colours fill the page in a poster-like layout, so every song arrives in its own palette.",
                ),
            ),
            (Edition::Classic, WelcomeReason::Upgrade) => (
                l(locale, "经典版", "Classic"),
                l(
                    locale,
                    "熟悉的侧栏与卡片布局，一切都在原来的位置。",
                    "The familiar sidebar and cards, everything right where you left it.",
                ),
            ),
            (Edition::Classic, _) => (
                l(locale, "经典版", "Classic"),
                l(
                    locale,
                    "侧栏与卡片网格的经典布局，安静克制，一目了然。",
                    "The classic sidebar and card grid: calm, quiet and clear at a glance.",
                ),
            ),
        };
        let glow: Hsla = lettering::ramp(stops, 0.36).into();
        let mut shadows = vec![];
        if !tone.dark {
            shadows.push(shadow(gpui::black().opacity(0.07 + 0.04 * hover), 10. * k, 30. * k));
        }
        if sel > 0.01 {
            shadows.push(shadow(glow.opacity(sel * if tone.dark { 0.22 } else { 0.26 }), 16. * k, 46. * k));
        }
        let accent: Hsla = lettering::ramp(stops, 0.36).into();
        let pill = div()
            .px(px(7. * k))
            .py(px(1.5 * k))
            .rounded_full()
            .bg(accent.opacity(if tone.dark { 0.16 } else { 0.13 }))
            .text_color(accent)
            .text_size(px(11. * k))
            .line_height(px(11. * k * 1.45))
            .font_weight(FontWeight::SEMIBOLD)
            .child(l(locale, "推荐", "Recommended"));
        let ring_a: Hsla = lettering::ramp(stops, 0.04).into();
        let ring_b: Hsla = lettering::ramp(stops, 0.62).into();
        let edge = tone.edge;
        let check_tone = tone;
        let id = SharedString::from(if nova { "welcome-card-nova" } else { "welcome-card-classic" });
        div()
            .id(ElementId::Name(id))
            .relative()
            .w(px(width))
            .flex()
            .flex_col()
            .p(px(pad))
            .rounded(px(radius))
            .bg(mix(tone.surface, tone.surface_hover, hover.max(sel * 0.5)))
            .cursor_pointer()
            .when(ready, |d| {
                d.on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                    this.select(edition, cx);
                    if e.click_count() >= 2 {
                        this.confirm(cx);
                    }
                }))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.hover[i].set(if *hovered { 1. } else { 0. }, 0.28);
                    cx.notify();
                }))
            })
            .child(
                div().w_full().h(px(art_h)).flex_shrink_0().child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, w, _| {
                            let sketch = cards::Sketch { dark: tone.dark, clock: idle, pastel: &lettering::lettering().stops };
                            if nova { cards::paint_nova(w, b, &sketch) } else { cards::paint_classic(w, b, &sketch) }
                        },
                    )
                    .size_full(),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(8. * k))
                    .pt(px(15. * k))
                    .pb(px(9. * k))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8. * k))
                            .child(
                                div()
                                    .text_size(px(17. * k))
                                    .line_height(px(17. * k * 1.3))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tone.ink)
                                    .child(title),
                            )
                            .when(nova, |d| d.child(pill))
                            .child(div().flex_1())
                            .child(
                                div().size(px(20. * k)).flex_shrink_0().child(
                                    canvas(
                                        |_, _, _| {},
                                        move |b, _, w, _| {
                                            cards::paint_check(
                                                w,
                                                b,
                                                sel,
                                                check_tone.faint,
                                                check_tone.ink,
                                                check_tone.button_ink,
                                            )
                                        },
                                    )
                                    .size_full(),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(6. * k))
                            .text_size(px(13. * k))
                            .line_height(px(13. * k * 1.6))
                            .text_color(tone.soft)
                            .child(body),
                    ),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, w, _| {
                        // Outside the card only, so the translucent face stays clean.
                        w.paint_css_outset_shadows(b, gpui::Corners::all(px(radius)), &shadows);
                        if sel < 0.999 {
                            cards::paint_ring(w, b, radius, 1., edge.opacity(edge.a * (1. - sel)).into());
                        }
                        if sel > 0.001 {
                            let paint =
                                linear_gradient(120., linear_color_stop(ring_a.opacity(sel), 0.), linear_color_stop(ring_b.opacity(sel), 1.));
                            cards::paint_ring(w, b, radius, 2., paint);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
struct CardLook {
    sel: f32,
    hover: f32,
    idle: f32,
    width: f32,
    k: f32,
    tone: Tone,
    locale: UiLocale,
    ready: bool,
}

fn shadow(color: Hsla, y: f32, blur: f32) -> BoxShadow {
    BoxShadow { inset: false, color, offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(0.) }
}

struct Stage {
    t: f32,
    idle: f32,
    leave: f32,
    reduced: bool,
    dark: bool,
    stops: [[f32; 4]; 12],
    slot: Option<Bounds<Pixels>>,
    mark_w: f32,
}

/// The glass, then the wordmark on it.
fn paint_stage(w: &mut Window, b: Bounds<Pixels>, s: Stage, caches: &veil::Caches) {
    let Stage { t, idle, leave, reduced, dark, stops, slot, mark_w } = s;
    let gone = EASE_LEAVE.sample(leave);
    let frost = EASE_OUT.sample(span(t, 0., FROST_SECS)) * (1. - gone);
    let lights = EASE_IN_OUT.sample(span(t, 0.15, 2.1)) * (1. - EASE_LEAVE.sample((leave * 1.3).min(1.)));
    veil::paint(w, b, veil::Veil { frost, lights, clock: idle, dark, stops: &stops }, caches);

    let art = lettering::lettering();
    let (vw, vh) = (b.size.width.as_f32(), b.size.height.as_f32());
    let write_w = (vw * 0.6).clamp(480., 920.).min(vw - 96.).min(vh * 0.42 * art.size[0] / art.size[1]).max(mark_w);
    let s0 = write_w / art.size[0];
    let c0 = (b.origin.x.as_f32() + vw * 0.5, b.origin.y.as_f32() + vh * 0.46);
    let (s1, c1) = slot.map_or((s0, c0), |r| {
        (r.size.width.as_f32() / art.size[0], (r.center().x.as_f32(), r.center().y.as_f32()))
    });
    let g = if reduced { 1. } else { EASE_GLIDE.sample(span(t, GLIDE_AT, GLIDE_SECS)) };
    let scale = lerp(s0, s1, g);
    let (cx, mut cy) = (lerp(c0.0, c1.0, g), lerp(c0.1, c1.1, g));
    if !reduced {
        cy -= 14. * gone;
    }
    let origin = point(px(cx - art.size[0] * scale * 0.5), px(cy - art.size[1] * scale * 0.5));

    let pen = if reduced { art.duration + 2. } else { (art.duration + 2.) * EASE_PEN.sample(span(t, WRITE_AT, WRITE_SECS)) };
    let written = WRITE_AT + WRITE_SECS;
    let touch = span(t, WRITE_AT, 0.35);
    let settle = EASE_IN_OUT.sample(span(t, written, 1.2));
    let halo = lerp(0.62, 0.24, settle) * touch * if dark { 1. } else { 0.55 };
    let nib_light = if reduced { 0. } else { touch * (1. - span(t, written - 0.05, 0.4)) };
    let sheen = if reduced {
        (0., 0.)
    } else {
        let first = span(t, SHEEN_AT, SHEEN_SECS);
        if first > 0. && first < 1. {
            (-0.2 + 1.4 * EASE_IN_OUT.sample(first), (first * std::f32::consts::PI).sin() * 0.9)
        } else {
            // Every so often the light catches the word again, more softly.
            let since = t - (SHEEN_AT + 6.);
            let q = if since > 0. { since % 8. } else { -1. };
            if (0. ..1.3).contains(&q) {
                let u = q / 1.3;
                (-0.2 + 1.4 * EASE_IN_OUT.sample(u), (u * std::f32::consts::PI).sin() * 0.45)
            } else {
                (0., 0.)
            }
        }
    };
    lettering::paint(
        w,
        lettering::Look {
            origin,
            scale,
            stops,
            halo,
            halo_white: if dark { 0.35 } else { 0.1 },
            nib_light,
            sheen,
            opacity: 1. - gone,
        },
        pen,
    );
}

/// The window's own caption, since the glass covers the title bar: drag anywhere along the top,
/// and the three buttons hand their clicks to the system.
fn caption(w: &Window, tone: Tone, leave: f32) -> impl IntoElement {
    use twilight_shell::title_bar::{TITLEBAR_CONTROL_HEIGHT_PX as H, TITLEBAR_CONTROL_WIDTH_PX as W};
    const MIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M2 8.5h12"/></svg>"#;
    const MAX: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><rect x="2.5" y="2.5" width="11" height="11"/></svg>"#;
    const RESTORE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M4.5 4.5v-2h9v9h-2M2.5 4.5h9v9h-9Z"/></svg>"#;
    const CLOSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="m2.5 2.5 11 11m0-11-11 11"/></svg>"#;
    let ink = tone.ink.opacity(0.72 * (1. - leave));
    let hover = if tone.dark { gpui::white().opacity(0.08) } else { gpui::black().opacity(0.06) };
    let button = |id: &'static str, icon: &'static [u8], area: WindowControlArea, close: bool| {
        div()
            .id(id)
            .group(id)
            .w(px(W))
            .h(px(H))
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(area)
            .hover(move |s| s.bg(if close { rgb(0xc42b1c).into() } else { hover }))
            .child(
                svg()
                    .data(icon)
                    .size(px(16.))
                    .text_color(ink)
                    .when(close, |s| s.group_hover(id, |s| s.text_color(gpui::white()))),
            )
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(H))
        .flex()
        .flex_row()
        .child(div().id("welcome-drag").flex_1().h_full().window_control_area(WindowControlArea::Drag))
        .child(button("welcome-min", MIN, WindowControlArea::Min, false))
        .child(button("welcome-max", if w.is_maximized() { RESTORE } else { MAX }, WindowControlArea::Max, false))
        .child(button("welcome-close", CLOSE, WindowControlArea::Close, true))
}

#[derive(Clone, Copy)]
struct Pose {
    lift: f32,
    scale: f32,
    alpha: f32,
    blur: f32,
}

/// Paints its child lifted, scaled, faded and out of focus as a single group, leaving layout and
/// hit testing where they are.
struct Posed {
    child: AnyElement,
    pose: Pose,
    cache: BackdropBlurCache,
}

impl Posed {
    fn new(child: impl IntoElement, pose: Pose, cache: BackdropBlurCache) -> Self {
        Self { child: child.into_any_element(), pose, cache }
    }
}

impl Element for Posed {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let p = self.pose;
        if p.alpha <= 0.003 {
            return;
        }
        let child = &mut self.child;
        let flat = p.alpha >= 0.999 && p.blur <= 0.05;
        let still = p.scale == 1. && p.lift.abs() < 0.01;
        if flat && still {
            child.paint(w, cx);
            return;
        }
        let offset = point(px(0.), px(p.lift));
        let center = b.center();
        if flat {
            w.paint_transformed_layer(center, p.scale, offset, |w| child.paint(w, cx));
            return;
        }
        let moved = Bounds::new(b.origin + offset, b.size);
        let clip = w.content_mask().bounds.intersect(&moved.dilate(px(120. + p.blur * 3.)));
        if clip.is_empty() {
            return;
        }
        let cache = self.cache.clone();
        w.with_content_mask(Some(ContentMask { bounds: clip }), |w| {
            if p.blur <= 0.05 {
                w.paint_opacity_layer(p.alpha, |w| {
                    w.paint_transformed_layer(center, p.scale, offset, |w| child.paint(w, cx))
                });
                return;
            }
            let [begin, end] = GroupOpacitySurface::filtered_pair(p.alpha);
            let blur = BackdropBlurSurface::new(p.blur * w.scale_factor(), cache).clamp_to_bounds(true);
            w.paint_transformed_layer(Point::default(), 1., Point::default(), |w| {
                w.paint_surface(clip, WindowsSurfaceSource::Custom(begin));
                w.paint_transformed_layer(center, p.scale, offset, |w| child.paint(w, cx));
                w.paint_surface(clip, WindowsSurfaceSource::Custom(Arc::new(blur)));
                w.paint_surface(clip, WindowsSurfaceSource::Custom(end));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_hands_over_before_the_word_is_finished() {
        // The glide starts while the last letters are still being written, and the question
        // appears as the word lands, so the intro never stops to wait.
        assert!(GLIDE_AT < WRITE_AT + WRITE_SECS);
        assert!(UI_AT <= WRITE_AT + WRITE_SECS);
        assert!(END < 4.6);
        assert!(EASE_PEN.sample(1.) >= 1. && EASE_GLIDE.sample(0.) <= 0.);
    }

    #[test]
    fn fade_lands_on_its_target() {
        let mut f = Fade::new(0.);
        f.set(1., 0.);
        assert_eq!(f.value(), 1.);
    }
}
