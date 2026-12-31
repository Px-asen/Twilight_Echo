//! Welcome and setup, as one continuous experience.
//!
//! The wordmark glides up to make room for the interface choice. The welcome has its own
//! theme-tinted background, independent of any optical materials enabled in the app.
//!
//! On a fresh install, or when replayed from Settings, the same background carries the setup
//! chapters. The wordmark docks into a quiet rail of chapter names and each chapter slides in
//! beside it. Appearance changes land on the app underneath straight away; the glass recolours
//! itself with the theme, and a newly chosen accent drops into it like dye. The last chapter
//! brings the wordmark back to the centre, and finishing melts the glass away over an app that
//! is already set up. An upgrade from the classic interface only asks the first question.
mod art;
mod cards;
mod chapters;
mod kit;
mod lettering;
mod veil;

use crate::dialogs::onboarding::{Action, Model};
use gpui::{
    AnyElement, App, Bounds, BoxShadow, ClickEvent, Context, ContentMask, Element, ElementId, EventEmitter,
    FocusHandle, Focusable, FontWeight, GlobalElementId, Hsla, InspectorElementId, InteractiveElement, IntoElement,
    KeyDownEvent, LayoutId, MouseButton, ParentElement, Pixels, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Task, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::FluentBuilder, px, rgb, svg,
};
use std::{
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};
use twilight_core::onboarding::Scene;
use twilight_gpu_fx::backdrop_blur::BackdropBlurCache;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use twilight_gpu_fx::{
    backdrop_blur::BackdropBlurSurface,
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
    /// A fresh install; the setup chapters follow the interface choice.
    FirstRun,
    /// The first launch after updating from a build without the new interface.
    Upgrade,
    /// Opened again from Settings.
    Replay,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WelcomeEvent {
    /// The selection changed; show it behind the glass without saving it.
    Preview(Edition),
    /// The interface was chosen; save it.
    Choose(Edition),
    /// A setup action, stamped with the serial of the chapter it came from.
    Setup(u64, Action),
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

// Turning between pages: the old page drifts away, then the new one settles in block by block.
const TURN_OUT: f32 = 0.2;
const TURN_OUT_STAGGER: f32 = 0.012;
const TURN_AT: f32 = 0.27;
const TURN_IN: f32 = 0.8;
const TURN_STAGGER: f32 = 0.05;
/// The wordmark moving between the centre and the rail.
const DOCK_SECS: f32 = 1.05;
/// A new accent spreading through the glass.
const DYE_SECS: f32 = 1.9;
/// Blur caches for the blocks of a page, plus the footer, rail and header.
const SLOTS: usize = 24;
const FOOTER_SLOT: usize = 20;
const CHROME_SLOT: usize = 21;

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
    curve: CubicBezier,
}

impl Fade {
    fn new(value: f32) -> Self {
        Self { from: value, to: value, at: Instant::now(), secs: 0., curve: EASE_SWITCH }
    }
    fn with(value: f32, curve: CubicBezier) -> Self {
        Self { curve, ..Self::new(value) }
    }
    fn progress(&self) -> f32 {
        if self.secs <= 0. { 1. } else { (self.at.elapsed().as_secs_f32() / self.secs).min(1.) }
    }
    fn value(&self) -> f32 {
        lerp(self.from, self.to, self.curve.sample(self.progress()))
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

/// A colour easing towards its latest target.
#[derive(Clone, Copy)]
struct Tint {
    from: Hsla,
    to: Hsla,
    at: Instant,
    secs: f32,
}

impl Tint {
    fn new(c: Hsla) -> Self {
        Self { from: c, to: c, at: Instant::now(), secs: 0. }
    }
    fn value(&self) -> Hsla {
        let u = if self.secs <= 0. { 1. } else { (self.at.elapsed().as_secs_f32() / self.secs).min(1.) };
        mix(self.from, self.to, EASE_SWITCH.sample(u))
    }
    /// Returns whether the target changed.
    fn set(&mut self, to: Hsla, secs: f32) -> bool {
        if to == self.to {
            return false;
        }
        self.from = self.value();
        self.to = to;
        self.at = Instant::now();
        self.secs = secs;
        true
    }
}

/// One page of the experience: the interface choice, then the setup chapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Edition,
    Scene(Scene),
}

/// What happens once the current page has drifted away.
#[derive(Clone)]
enum Then {
    /// Back to the interface choice.
    Edition,
    /// From the interface choice into the chapter where setup was left.
    Resume,
    Act(Action),
}

pub struct WelcomeView {
    focus: FocusHandle,
    reason: WelcomeReason,
    selected: Edition,
    /// 0 with Nova selected, 1 with Classic; moves between them.
    pick: Fade,
    hover: HashMap<SharedString, Fade>,
    /// Values that glide between positions: segmented thumbs, switches, previews.
    glide: HashMap<SharedString, Fade>,
    opened: Instant,
    /// When skipping began and the timeline position at that moment.
    warp: Option<(Instant, f32)>,
    leaving: Option<Instant>,
    reduced: bool,
    veil: veil::Caches,
    rise: Vec<BackdropBlurCache>,
    /// Where the wordmark rests on the interface choice and the last chapter.
    hero: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where it docks while the chapters are showing.
    sig: Rc<Cell<Option<Bounds<Pixels>>>>,
    exit: Option<Task<()>>,
    setup: Option<Model>,
    on_edition: bool,
    /// The current page drifting away, and in which direction.
    turning: Option<(Instant, f32)>,
    pending: Option<Then>,
    turn_task: Option<Task<()>>,
    /// The current page settling in, and from which side.
    entered: Option<(Instant, f32)>,
    /// 0 with the wordmark centred, 1 docked.
    dock: Fade,
    /// The rail or header around the chapters.
    chrome: Fade,
    /// 0 on light glass, 1 on dark.
    night: Fade,
    accent: Tint,
    /// Where the last accent was picked, for the dye to start from.
    tap: Option<(Point<Pixels>, Instant)>,
    dye: Option<(Point<Pixels>, Instant, Hsla)>,
    scroll: ScrollHandle,
    fields: [FocusHandle; 2],
}

impl EventEmitter<WelcomeEvent> for WelcomeView {}

impl Focusable for WelcomeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub(super) fn accent_color(id: &str) -> Hsla {
    rgb(match id {
        "violet" => 0x8b5cf6,
        "emerald" => 0x10b981,
        "rose" => 0xe11d48,
        "amber" => 0xf59e0b,
        "slate" => 0x64748b,
        _ => 0x2563eb,
    })
    .into()
}

fn accent_of(m: &Model, dark: bool) -> Hsla {
    accent_color(m.live[if dark { "darkAccentColor" } else { "lightAccentColor" }].as_str().unwrap_or("blue"))
}

impl WelcomeView {
    /// `current` is the interface in use now. New and upgrading installs start on Nova;
    /// replaying from Settings starts on whatever is in use. `setup` carries the chapters that
    /// follow the interface choice; without it the choice is the whole screen.
    pub fn new(reason: WelcomeReason, current: Edition, setup: Option<Model>, cx: &mut Context<Self>) -> Self {
        let selected = match reason {
            WelcomeReason::Replay => current,
            _ => Edition::Nova,
        };
        let dark = ActiveThemeState::try_global(cx).is_none_or(|s| s.palette.is_dark);
        let accent = setup.as_ref().map_or_else(|| accent_color("blue"), |m| accent_of(m, dark));
        Self {
            focus: cx.focus_handle(),
            reason,
            selected,
            pick: Fade::new(selected.index() as f32),
            hover: HashMap::new(),
            glide: HashMap::new(),
            opened: Instant::now(),
            warp: None,
            leaving: None,
            reduced: cx.reduce_motion(),
            veil: Default::default(),
            rise: (0..SLOTS).map(|_| BackdropBlurCache::default()).collect(),
            hero: Default::default(),
            sig: Default::default(),
            exit: None,
            setup,
            on_edition: true,
            turning: None,
            pending: None,
            turn_task: None,
            entered: None,
            dock: Fade::with(0., EASE_GLIDE),
            chrome: Fade::new(0.),
            night: Fade::new(if dark { 1. } else { 0. }),
            accent: Tint::new(accent),
            tap: None,
            dye: None,
            scroll: ScrollHandle::new(),
            fields: [cx.focus_handle(), cx.focus_handle()],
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

    /// The setup this screen is carrying, while it is still taking actions.
    pub fn setup(&self) -> Option<&Model> {
        self.setup.as_ref().filter(|_| self.leaving.is_none())
    }

    /// Takes the setup's latest state. A new chapter settles in from the side it came from.
    pub fn set_setup(&mut self, m: Model, cx: &mut Context<Self>) {
        if self.setup.as_ref() == Some(&m) {
            return;
        }
        let moved = self.setup.as_ref().is_some_and(|old| old.flow.scene != m.flow.scene);
        if moved && !self.on_edition {
            self.entered = Some((Instant::now(), if m.flow.backward { -1. } else { 1. }));
            self.turning = None;
            self.pending = None;
            self.scroll = ScrollHandle::new();
        }
        self.setup = Some(m);
        cx.notify();
    }

    /// Melts the glass away, then reports `Finished`.
    pub fn depart(&mut self, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            return;
        }
        self.leaving = Some(Instant::now());
        let secs = if self.reduced { LEAVE_REDUCED_SECS } else { LEAVE_SECS };
        self.exit = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f32(secs)).await;
            let _ = this.update(cx, |_, cx| cx.emit(WelcomeEvent::Finished));
        }));
        cx.notify();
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

    fn busy(&self) -> bool {
        self.setup.as_ref().is_some_and(|m| m.busy)
    }

    /// Whether controls should answer right now.
    fn live(&self) -> bool {
        self.ready() && self.turning.is_none() && !self.busy()
    }

    fn page(&self) -> Page {
        match &self.setup {
            Some(m) if !self.on_edition => Page::Scene(m.flow.scene),
            _ => Page::Edition,
        }
    }

    /// The interface choice, then every chapter the current answers lead through.
    fn pages(&self) -> Vec<Page> {
        let mut v = vec![Page::Edition];
        if let Some(m) = &self.setup {
            v.extend(m.flow.steps().into_iter().map(Page::Scene));
        }
        v
    }

    /// Where a pending turn is heading.
    fn heading(&self) -> Option<Page> {
        let m = self.setup.as_ref()?;
        let steps = m.flow.steps();
        let i = m.flow.index();
        Some(match self.pending.as_ref()? {
            Then::Edition => Page::Edition,
            Then::Resume => Page::Scene(m.flow.scene),
            Then::Act(Action::Next) => Page::Scene(*steps.get(i + 1)?),
            Then::Act(Action::Back) => Page::Scene(*steps.get(i.checked_sub(1)?)?),
            Then::Act(Action::Go(s)) => Page::Scene(*s),
            Then::Act(_) => return None,
        })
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

    /// Sends a setup action for the chapter on screen.
    fn act(&mut self, a: Action, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            return;
        }
        if let Some(m) = &self.setup
            && !m.busy
        {
            cx.emit(WelcomeEvent::Setup(m.flow.serial, a));
        }
    }

    /// Lets the current page drift away, then does `then` and settles the next one in.
    fn turn(&mut self, then: Then, back: bool, cx: &mut Context<Self>) {
        if !self.live() {
            return;
        }
        let dir = if back { -1. } else { 1. };
        self.turning = Some((Instant::now(), dir));
        self.pending = Some(then);
        let secs = if self.reduced { 0.1 } else { TURN_AT };
        self.turn_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f32(secs)).await;
            let _ = this.update(cx, |view, cx| view.perform(cx));
        }));
        cx.notify();
    }

    fn perform(&mut self, cx: &mut Context<Self>) {
        let Some((_, dir)) = self.turning.take() else {
            return;
        };
        match self.pending.take() {
            Some(Then::Edition) => self.on_edition = true,
            Some(Then::Resume) => {
                self.on_edition = false;
                cx.emit(WelcomeEvent::Choose(self.selected));
            }
            Some(Then::Act(a)) => self.act(a, cx),
            None => {}
        }
        self.entered = Some((Instant::now(), dir));
        self.scroll = ScrollHandle::new();
        cx.notify();
    }

    /// The main button on the interface choice.
    fn proceed(&mut self, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            return;
        }
        if !self.ready() {
            self.skip(cx);
            return;
        }
        if self.setup.is_some() {
            self.turn(Then::Resume, false, cx)
        } else {
            self.settle(cx)
        }
    }

    /// Saves the interface and leaves without going through setup.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        cx.emit(WelcomeEvent::Choose(self.selected));
        self.depart(cx);
    }

    /// Ends setup early. A fresh install still records what has been chosen so far, so the
    /// wizard does not come back on the next launch.
    fn skip_all(&mut self, cx: &mut Context<Self>) {
        if !self.live() {
            return;
        }
        if self.on_edition {
            cx.emit(WelcomeEvent::Choose(self.selected));
        }
        let finish = self.setup.is_some() && (!self.on_edition || self.reason == WelcomeReason::FirstRun);
        if finish { self.act(Action::Finish(None), cx) } else { self.depart(cx) }
    }

    fn advance(&mut self, cx: &mut Context<Self>) {
        let Some(m) = &self.setup else {
            return;
        };
        if m.flow.scene == Scene::Finish {
            if self.live() {
                self.act(Action::Finish(None), cx)
            }
        } else if m.flow.can_next() {
            self.turn(Then::Act(Action::Next), false, cx)
        }
    }

    fn retreat(&mut self, cx: &mut Context<Self>) {
        let Some(m) = &self.setup else {
            return;
        };
        if m.flow.index() == 0 {
            self.turn(Then::Edition, true, cx)
        } else {
            self.turn(Then::Act(Action::Back), true, cx)
        }
    }

    fn jump(&mut self, page: Page, cx: &mut Context<Self>) {
        let pages = self.pages();
        let here = pages.iter().position(|p| *p == self.page()).unwrap_or(0);
        let there = pages.iter().position(|p| *p == page).unwrap_or(0);
        if here == there {
            return;
        }
        match page {
            Page::Edition => self.turn(Then::Edition, true, cx),
            Page::Scene(s) => self.turn(Then::Act(Action::Go(s)), there < here, cx),
        }
    }

    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        // A field inside the glass keeps its own keys.
        if !self.focus.is_focused(w) {
            return;
        }
        cx.stop_propagation();
        if self.leaving.is_some() {
            return;
        }
        if !self.ready() {
            self.skip(cx);
            return;
        }
        let key = e.keystroke.key.as_str();
        match self.page() {
            Page::Edition => match key {
                "left" | "up" => self.select(Edition::Nova, cx),
                "right" | "down" => self.select(Edition::Classic, cx),
                "tab" => self.select(
                    if self.selected == Edition::Nova { Edition::Classic } else { Edition::Nova },
                    cx,
                ),
                "enter" | "space" => self.proceed(cx),
                "escape" if self.reason == WelcomeReason::Replay => self.settle(cx),
                _ => {}
            },
            Page::Scene(scene) => match key {
                "enter" => self.advance(cx),
                "right" if scene != Scene::Finish => self.advance(cx),
                "escape" | "left" => self.retreat(cx),
                _ => {}
            },
        }
    }

    /// How a block of the page is posed this frame: rising in with the intro, settling in
    /// after a turn, drifting away before one, and sinking as the glass melts.
    fn pose(&self, i: usize, grow: f32, k: f32, t: f32, leave: f32) -> Pose {
        let reduced = self.reduced;
        let mut p = match self.entered {
            None => {
                let u = span(t, UI_AT + i as f32 * STAGGER, RISE_SECS);
                let e = EASE_OUT.sample(u);
                Pose {
                    dx: 0.,
                    lift: 26. * k * (1. - e),
                    scale: 1. - grow * (1. - e),
                    alpha: EASE_OUT.sample((u * 1.6).min(1.)),
                    blur: if reduced { 0. } else { 9. * (1. - e) },
                }
            }
            Some((at, dir)) => {
                let (secs, stagger) = if reduced { (0.28, 0.) } else { (TURN_IN, TURN_STAGGER) };
                let u = span(at.elapsed().as_secs_f32(), i.min(10) as f32 * stagger, secs);
                let e = EASE_OUT.sample(u);
                Pose {
                    dx: if reduced { 0. } else { dir * 46. * k * (1. - e) },
                    lift: 0.,
                    scale: 1. - grow * (1. - e),
                    alpha: EASE_OUT.sample((u * 1.7).min(1.)),
                    blur: if reduced { 0. } else { 7. * (1. - e) },
                }
            }
        };
        if let Some((at, dir)) = self.turning {
            let secs = if reduced { 0.1 } else { TURN_OUT };
            let q = EASE_LEAVE.sample(span(at.elapsed().as_secs_f32(), i.min(10) as f32 * TURN_OUT_STAGGER, secs));
            p.alpha *= 1. - q;
            if !reduced {
                p.dx -= dir * 26. * k * q;
                p.blur += 5. * q;
            }
        }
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
    }
}

/// Colours for the glass. Each one blends between its light and dark value, so a theme change
/// made from inside the setup recolours the glass smoothly instead of all at once.
#[derive(Clone, Copy)]
pub(super) struct Tone {
    pub dark: bool,
    pub night: f32,
    pub ink: Hsla,
    pub soft: Hsla,
    pub faint: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub edge: Hsla,
    pub hair: Hsla,
    pub well: Hsla,
    pub thumb: Hsla,
    pub track: Hsla,
    pub button: Hsla,
    pub button_hover: Hsla,
    pub button_ink: Hsla,
    pub accent: Hsla,
    pub danger: Hsla,
}

impl Tone {
    fn new(dark: bool) -> Self {
        let hex = |c: u32| -> Hsla { rgb(c).into() };
        let accent = accent_color("blue");
        if dark {
            Self {
                dark,
                night: 1.,
                ink: hex(0xf5f5f7),
                soft: hex(0xebebf5).opacity(0.62),
                faint: gpui::white().opacity(0.3),
                surface: gpui::white().opacity(0.055),
                surface_hover: gpui::white().opacity(0.09),
                edge: gpui::white().opacity(0.1),
                hair: gpui::white().opacity(0.075),
                well: gpui::white().opacity(0.065),
                thumb: gpui::white().opacity(0.17),
                track: gpui::white().opacity(0.17),
                button: hex(0xf5f5f7),
                button_hover: hex(0xffffff),
                button_ink: hex(0x1d1d1f),
                accent,
                danger: hex(0xff6b7a),
            }
        } else {
            Self {
                dark,
                night: 0.,
                ink: hex(0x1d1d1f),
                soft: hex(0x3c3c43).opacity(0.66),
                faint: gpui::black().opacity(0.26),
                surface: gpui::white().opacity(0.52),
                surface_hover: gpui::white().opacity(0.74),
                edge: gpui::black().opacity(0.07),
                hair: gpui::black().opacity(0.065),
                well: gpui::black().opacity(0.05),
                thumb: gpui::white().opacity(0.97),
                track: gpui::black().opacity(0.13),
                button: hex(0x1d1d1f),
                button_hover: hex(0x000000),
                button_ink: hex(0xffffff),
                accent,
                danger: hex(0xd92d43),
            }
        }
    }

    fn at(n: f32, accent: Hsla) -> Self {
        let (a, b) = (Self::new(false), Self::new(true));
        let m = |x: Hsla, y: Hsla| mix(x, y, n);
        Self {
            dark: n > 0.5,
            night: n,
            ink: m(a.ink, b.ink),
            soft: m(a.soft, b.soft),
            faint: m(a.faint, b.faint),
            surface: m(a.surface, b.surface),
            surface_hover: m(a.surface_hover, b.surface_hover),
            edge: m(a.edge, b.edge),
            hair: m(a.hair, b.hair),
            well: m(a.well, b.well),
            thumb: m(a.thumb, b.thumb),
            track: m(a.track, b.track),
            button: m(a.button, b.button),
            button_hover: m(a.button_hover, b.button_hover),
            button_ink: m(a.button_ink, b.button_ink),
            accent,
            danger: m(a.danger, b.danger),
        }
    }
}

pub(super) fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    cards::mix(a.into(), b.into(), t).into()
}

/// The wordmark's ramp, between its light and dark tuning.
fn blend_stops(n: f32) -> [[f32; 4]; 12] {
    let (a, b) = (lettering::themed_stops(false), lettering::themed_stops(true));
    let mut out = a;
    for (o, (x, y)) in out.iter_mut().zip(a.iter().zip(b.iter())) {
        for j in 0..4 {
            o[j] = lerp(x[j], y[j], n);
        }
    }
    out
}

/// Everything a page needs to know about this frame.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub k: f32,
    pub tone: Tone,
    pub locale: UiLocale,
    /// Seconds, for idle motion.
    pub clock: f32,
    /// Width of the column the page is laid out in.
    pub width: f32,
    /// Whether controls answer.
    pub live: bool,
    pub reduced: bool,
}

impl Render for WelcomeView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.clock();
        let idle = if self.reduced { 6. } else { t };
        let leave = self.leave();
        let reduced = self.reduced;
        let locale = ActiveLocaleState::current(cx);
        let dark = ActiveThemeState::try_global(cx).is_none_or(|s| s.palette.is_dark);
        self.night.set(if dark { 1. } else { 0. }, if reduced { 0.15 } else { 0.75 });
        let n = self.night.value();

        // A new accent eases in, and when it was picked by hand it drops into the glass where
        // the pointer was.
        if let Some(m) = &self.setup {
            let target = accent_of(m, dark);
            if self.accent.set(target, if reduced { 0.15 } else { 0.6 })
                && let Some((at, when)) = self.tap.take()
                && when.elapsed().as_secs_f32() < 1.
                && !reduced
            {
                self.dye = Some((at, Instant::now(), target));
            }
        }
        let tone = Tone::at(n, self.accent.value());
        let stops = blend_stops(n);

        let viewport = w.viewport_size();
        let (vw, vh) = (viewport.width.as_f32(), viewport.height.as_f32());
        let k = (vh / 800.).min(vw / 900.).clamp(0.7, 1.12);
        let page = self.page();
        let wide = vw >= 940.;
        let hero_page = matches!(page, Page::Edition | Page::Scene(Scene::Finish));
        let to_hero = self.turning.is_some() && matches!(self.heading(), Some(Page::Edition | Page::Scene(Scene::Finish)));
        self.dock.set(if hero_page { 0. } else { 1. }, if reduced { 0.2 } else { DOCK_SECS });
        let chrome = !hero_page && !to_hero;
        self.chrome.set(if chrome { 1. } else { 0. }, if reduced { 0.12 } else if chrome { 0.75 } else { 0.22 });

        let dye = self.dye.and_then(|(at, since, color)| {
            let u = since.elapsed().as_secs_f32() / DYE_SECS;
            (u < 1.).then(|| {
                let reach = vw.max(vh) * 1.2;
                (at, reach * EASE_OUT.sample(u), color.opacity((1. - u).powf(1.5) * lerp(0.36, 0.3, n)))
            })
        });
        if dye.is_none() {
            self.dye = None;
        }

        let look = Look { k, tone, locale, clock: idle, width: vw, live: self.live(), reduced };
        let content = match (page, self.setup.clone()) {
            (Page::Scene(Scene::Finish), Some(m)) => self.finish_page(look, &m, vw, t, leave, cx),
            (Page::Scene(scene), Some(m)) => self.chapter_page(look, &m, scene, wide, vw, t, leave, cx),
            _ => self.edition_page(look, &stops, vw, t, leave, cx),
        };

        let stage = {
            let (hero, sig) = (self.hero.clone(), self.sig.clone());
            let caches = self.veil.clone();
            let dock = self.dock.value();
            let mark_w = edition_mark_w(vw, k);
            canvas(
                |_, _, _| {},
                move |b, _, w, _| {
                    let stage = Stage {
                        t,
                        idle,
                        leave,
                        reduced,
                        night: n,
                        stops,
                        hero: hero.get(),
                        sig: sig.get(),
                        dock,
                        mark_w,
                        dye,
                    };
                    paint_stage(w, b, stage, &caches);
                    w.request_animation_frame();
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };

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

fn edition_mark_w(vw: f32, k: f32) -> f32 {
    (430. * k).min(vw - 64.).max(120.)
}

fn slot(cell: &Rc<Cell<Option<Bounds<Pixels>>>>, width: f32) -> gpui::Div {
    let art = lettering::lettering();
    let cell = cell.clone();
    div()
        .w(px(width))
        .h(px(width * art.size[1] / art.size[0]))
        .flex_shrink_0()
        .child(canvas(move |b, _, _| cell.set(Some(b)), |_, _, _, _| {}).size_full())
}

impl WelcomeView {
    fn edition_page(
        &mut self,
        look: Look,
        stops: &[[f32; 4]; 12],
        vw: f32,
        t: f32,
        leave: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, locale, clock: idle, .. } = look;
        let ready = self.ready() && self.turning.is_none();
        let has_setup = self.setup.is_some();
        let mark = slot(&self.hero, edition_mark_w(vw, k));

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
        let go = match (self.reason, has_setup) {
            (WelcomeReason::Upgrade, _) => l(locale, "开始使用", "Get Started"),
            (_, true) => l(locale, "继续", "Continue"),
            _ => l(locale, "完成", "Done"),
        };

        let headline_el = Posed::new(
            div()
                .text_size(px(34. * k))
                .line_height(px(34. * k * 1.22))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tone.ink)
                .text_center()
                .child(headline),
            self.pose(0, 0., k, t, leave),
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
            self.pose(1, 0., k, t, leave),
            self.rise[1].clone(),
        );

        let card_w = (316. * k).min((vw - 64. - 20. * k) * 0.5);
        let mut cards_row = div().flex().flex_row().gap(px(20. * k));
        for edition in [Edition::Nova, Edition::Classic] {
            let i = edition.index();
            let sel = (1. - (self.pick.value() - i as f32).abs()).clamp(0., 1.);
            let key = SharedString::from(if i == 0 { "edition-nova" } else { "edition-classic" });
            let hover = self.hover_of(&key);
            let mut p = self.pose(2 + i, 0.05, k, t, leave);
            p.lift -= 3. * k * hover;
            p.scale *= 1. + 0.012 * hover;
            let card = self.card(edition, CardLook { sel, hover, idle, width: card_w, k, tone, locale, ready }, stops, cx);
            cards_row = cards_row.child(Posed::new(card, p, self.rise[2 + i].clone()));
        }

        let button = self.primary(
            look,
            "welcome-continue",
            go,
            true,
            kit::Flair::Plain { arrow: has_setup },
            |this, cx| this.proceed(cx),
            cx,
        );
        let skip = has_setup.then(|| {
            let text = match self.reason {
                WelcomeReason::FirstRun => l(locale, "跳过引导，直接开始", "Skip setup and start"),
                _ => l(locale, "只更换界面", "Just switch the interface"),
            };
            self.link(look, "welcome-skip", text, |this, cx| this.skip_all(cx), cx)
        });
        let actions = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14. * k))
            .child(button)
            .when_some(skip, |d, s| d.child(s));

        div()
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
            .child(div().h(px(34. * k)).flex_shrink_0())
            .child(Posed::new(actions, self.pose(4, 0.04, k, t, leave), self.rise[4].clone()))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn chapter_page(
        &mut self,
        look: Look,
        m: &Model,
        scene: Scene,
        wide: bool,
        vw: f32,
        t: f32,
        leave: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use twilight_shell::title_bar::TITLEBAR_CONTROL_HEIGHT_PX as CAPTION;
        let Look { k, tone, locale, .. } = look;
        let rail_w = if wide { (250. * k).min(vw * 0.26) } else { 0. };
        let pad = if wide { 56. * k } else { 24. };
        let col_w = (vw - rail_w - pad * 2.).min(680. * k).max(240.);
        let look = Look { width: col_w, ..look };
        let (title, sub) = chapters::chapter_words(scene, locale);

        let mut blocks: Vec<AnyElement> = vec![
            div()
                .text_size(px(30. * k))
                .line_height(px(30. * k * 1.25))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tone.ink)
                .child(title)
                .into_any_element(),
            div()
                .mt(px(8. * k))
                .max_w(px(col_w * 0.92))
                .text_size(px(14.5 * k))
                .line_height(px(14.5 * k * 1.6))
                .text_color(tone.soft)
                .child(sub)
                .into_any_element(),
        ];
        blocks.extend(self.chapter_blocks(look, m, scene, cx));
        let count = blocks.len();
        let mut column = div().w(px(col_w)).flex().flex_col();
        for (i, block) in blocks.into_iter().enumerate() {
            let gap = match i {
                0 | 1 => 0.,
                2 => 30. * k,
                _ => 16. * k,
            };
            column = column.child(Posed::new(
                div().pt(px(gap)).child(block),
                self.pose(i, 0., k, t, leave),
                self.rise[i.min(FOOTER_SLOT - 1)].clone(),
            ));
        }
        if !m.message.is_empty() {
            column = column.child(
                div()
                    .pt(px(14. * k))
                    .text_size(px(12.5 * k))
                    .line_height(px(12.5 * k * 1.5))
                    .text_color(tone.danger)
                    .child(twilight_shell::user_notice::setup_message(locale, &m.message, "welcome-message")),
            );
        }

        let body = div()
            .id(ElementId::Name(format!("welcome-scroll-{}", m.flow.serial).into()))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .min_h_full()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .py(px(26. * k))
                    .child(column),
            );

        let pages = self.pages();
        let here = pages.iter().position(|p| *p == Page::Scene(scene)).unwrap_or(0);
        let first = m.flow.index() == 0;
        let back = self.ghost(look, "welcome-back", l(locale, "返回", "Back"), move |this, cx| {
            if first { this.jump(Page::Edition, cx) } else { this.retreat(cx) }
        }, cx);
        let can = m.flow.can_next();
        let primary = self.primary(
            look,
            "welcome-next",
            l(locale, "继续", "Continue"),
            can,
            kit::Flair::Plain { arrow: true },
            |this, cx| this.advance(cx),
            cx,
        );
        let skip_text = if m.flow.draft["usage"].is_null() {
            l(locale, "跳过引导", "Skip Setup")
        } else {
            l(locale, "保存并退出", "Save & Exit")
        };
        let mut footer = div().w(px(col_w)).flex().flex_row().items_center().gap(px(10. * k)).h(px(78. * k));
        if !wide {
            footer = footer.child(self.link(look, "welcome-skip", skip_text, |this, cx| this.skip_all(cx), cx));
        }
        footer = footer.child(div().flex_1()).child(back).child(primary);
        let footer = Posed::new(footer, self.pose(count, 0., k, t, leave), self.rise[FOOTER_SLOT].clone());

        let f = self.chrome.value();
        let mut chrome_pose = Pose { dx: -26. * k * (1. - f), lift: 0., scale: 1., alpha: f, blur: if look.reduced { 0. } else { 6. * (1. - f) } };
        if leave > 0. {
            chrome_pose.alpha *= 1. - EASE_LEAVE.sample((leave * 1.45).min(1.));
        }

        let mut main = div().flex_1().h_full().min_w_0().flex().flex_col().items_center().pt(px(CAPTION));
        if !wide {
            let mut header = div().w(px(col_w)).flex().flex_row().items_center().h(px(52. * k)).child(slot(&self.sig, 104. * k)).child(div().flex_1());
            header = header.child(self.progress(look, &pages, here));
            chrome_pose.dx = 0.;
            main = main.child(Posed::new(header, chrome_pose, self.rise[CHROME_SLOT].clone()));
        }
        main = main.child(body).child(footer);

        let mut root = div().absolute().top_0().left_0().size_full().flex().flex_row();
        if wide {
            let rail = self.rail(look, m, &pages, here, rail_w, skip_text, cx);
            root = root.child(Posed::new(rail, chrome_pose, self.rise[CHROME_SLOT].clone()));
        }
        root.child(main).into_any_element()
    }

    /// The chapter list down the left: the wordmark at its head, a hairline through every
    /// chapter, and a bead of the accent gliding to the one on screen.
    #[allow(clippy::too_many_arguments)]
    fn rail(
        &mut self,
        look: Look,
        m: &Model,
        pages: &[Page],
        here: usize,
        width: f32,
        skip_text: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use twilight_shell::title_bar::TITLEBAR_CONTROL_HEIGHT_PX as CAPTION;
        let Look { k, tone, locale, .. } = look;
        let row_h = 40. * k;
        let bead = self.glide("rail-bead", here as f32, 0.7);
        let count = pages.len();
        let node_x = 7. * k;
        let line = canvas(|_, _, _| {}, move |b, _, w, _| {
            let x = b.origin.x.as_f32() + node_x;
            let y0 = b.origin.y.as_f32() + row_h * 0.5;
            let y1 = y0 + row_h * (count.saturating_sub(1)) as f32;
            cards::block(w, cards::rect(x - 0.5, y0, 1., y1 - y0), 0.5, tone.hair);
            let yc = y0 + row_h * bead;
            let fill = linear_gradient(
                180.,
                linear_color_stop(tone.accent.opacity(0.1), 0.),
                linear_color_stop(tone.accent.opacity(0.7), 1.),
            );
            cards::block(w, cards::rect(x - 1., y0, 2., (yc - y0).max(0.)), 1., fill);
            cards::disc(w, x, yc, 10. * k, tone.accent.opacity(0.12));
            cards::disc(w, x, yc, 6.5 * k, tone.accent.opacity(0.22));
            cards::disc(w, x, yc, 4. * k, tone.accent);
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let mut list = div().relative().flex().flex_col().child(line);
        for (j, page) in pages.iter().enumerate() {
            let visited = match page {
                Page::Edition => true,
                Page::Scene(s) => m.flow.visited.contains(s),
            };
            let near = (1. - (bead - j as f32).abs()).clamp(0., 1.);
            let key = SharedString::from(format!("rail-{j}"));
            let hv = if visited && j != here { self.hover_of(&key) } else { 0. };
            let color = if visited { mix(mix(tone.soft, tone.ink, hv), tone.ink, near) } else { tone.faint };
            let dot = if visited { tone.ink.opacity(0.5) } else { tone.faint };
            let hollow = !visited;
            let node = canvas(|_, _, _| {}, move |b, _, w, _| {
                let c = b.center();
                let (x, y) = (c.x.as_f32(), c.y.as_f32());
                if hollow {
                    cards::ring(w, x, y, 3. * k, 1., dot);
                } else {
                    cards::disc(w, x, y, 2.6 * k, dot);
                }
            })
            .w(px(node_x * 2.))
            .h_full()
            .flex_shrink_0();
            let page = *page;
            let mut item = div()
                .id(ElementId::Name(key.clone()))
                .h(px(row_h))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14. * k))
                .child(node)
                .child(
                    div()
                        .ml(px(2. * k * hv))
                        .text_size(px(14. * k))
                        .text_color(color)
                        .font_weight(if j == here { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                        .child(chapters::page_name(page, locale)),
                );
            if visited && j != here && look.live {
                item = item.cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.jump(page, cx)));
                item = self.hovering(item, key, cx);
            }
            list = list.child(item);
        }

        div()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .pl(px(44. * k))
            .pt(px(CAPTION + 18. * k))
            .pb(px(26. * k))
            .child(slot(&self.sig, 128. * k))
            .child(div().h(px(46. * k)).flex_shrink_0())
            .child(list)
            .child(div().flex_1())
            .child(self.link(look, "welcome-skip", skip_text, |this, cx| this.skip_all(cx), cx))
            .into_any_element()
    }

    /// A compact progress line for narrow windows.
    fn progress(&mut self, look: Look, pages: &[Page], here: usize) -> AnyElement {
        let Look { k, tone, .. } = look;
        let v = self.glide("rail-bead", here as f32, 0.7);
        let mut row = div().flex().flex_row().items_center().gap(px(5. * k));
        for j in 0..pages.len() {
            let near = (1. - (v - j as f32).abs()).clamp(0., 1.);
            let done = (v - j as f32).clamp(0., 1.);
            row = row.child(
                div()
                    .w(px(8. * k + 16. * k * near))
                    .h(px(4. * k))
                    .rounded_full()
                    .bg(mix(mix(tone.track, tone.accent.opacity(0.5), done), tone.accent, near)),
            );
        }
        row.into_any_element()
    }

    fn finish_page(&mut self, look: Look, m: &Model, vw: f32, t: f32, leave: f32, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, tone, locale, .. } = look;
        let col_w = (vw - 48.).min(620. * k);
        let look = Look { width: col_w, ..look };
        let (title, sub) = chapters::chapter_words(Scene::Finish, locale);
        let mut blocks: Vec<AnyElement> = vec![
            div()
                .text_size(px(34. * k))
                .line_height(px(34. * k * 1.22))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tone.ink)
                .text_center()
                .child(title)
                .into_any_element(),
            div()
                .mt(px(10. * k))
                .text_size(px(15. * k))
                .line_height(px(15. * k * 1.6))
                .text_color(tone.soft)
                .text_center()
                .child(sub)
                .into_any_element(),
        ];
        blocks.extend(self.finish_blocks(look, m, cx));
        let count = blocks.len();

        let busy = m.busy;
        let f = m.flow.finish("local", None);
        let go = if busy {
            l(locale, "正在保存…", "Saving…")
        } else if f.destination == "streaming-login" {
            l(locale, "保存并登录", "Save & Sign In")
        } else if f.market {
            l(locale, "打开扩展中心", "Open Extensions")
        } else if f.mini {
            l(locale, "打开迷你播放器", "Open Mini Player")
        } else if f.destination == "streaming" {
            l(locale, "打开在线音乐", "Open Streaming")
        } else {
            l(locale, "开始聆听", "Start Listening")
        };
        let back = self.ghost(look, "welcome-back", l(locale, "返回", "Back"), |this, cx| this.retreat(cx), cx);
        let primary = self.primary(look, "welcome-finish", go, true, kit::Flair::Festive, |this, cx| this.advance(cx), cx);
        let footer = div().flex().flex_row().items_center().justify_center().gap(px(10. * k)).child(back).child(primary);

        let mut column = div().w(px(col_w)).flex().flex_col().items_center().child(slot(&self.hero, (300. * k).min(vw - 64.))).child(div().h(px(22. * k)));
        for (i, block) in blocks.into_iter().enumerate() {
            let gap = match i {
                0 | 1 => 0.,
                2 => 30. * k,
                _ => 14. * k,
            };
            column = column.child(Posed::new(
                div().pt(px(gap)).flex().flex_col().items_center().child(block),
                self.pose(i, 0.02, k, t, leave),
                self.rise[i.min(FOOTER_SLOT - 1)].clone(),
            ));
        }
        if !m.message.is_empty() {
            column = column.child(
                div()
                    .pt(px(14. * k))
                    .text_size(px(12.5 * k))
                    .text_color(tone.danger)
                    .text_center()
                    .child(twilight_shell::user_notice::setup_message(look.locale, &m.message, "welcome-finish-message")),
            );
        }
        column = column.child(div().h(px(34. * k))).child(Posed::new(footer, self.pose(count, 0.04, k, t, leave), self.rise[FOOTER_SLOT].clone()));

        div()
            .id(ElementId::Name(format!("welcome-scroll-{}", m.flow.serial).into()))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(div().min_h_full().w_full().flex().flex_col().items_center().justify_center().py(px(48. * k)).child(column))
            .into_any_element()
    }

    fn card(&mut self, edition: Edition, look: CardLook, stops: &[[f32; 4]; 12], cx: &mut Context<Self>) -> AnyElement {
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
            shadows.push(shadow(glow.opacity(sel * lerp(0.26, 0.22, tone.night)), 16. * k, 46. * k));
        }
        let accent: Hsla = lettering::ramp(stops, 0.36).into();
        let pill = div()
            .px(px(7. * k))
            .py(px(1.5 * k))
            .rounded_full()
            .bg(accent.opacity(lerp(0.13, 0.16, tone.night)))
            .text_color(accent)
            .text_size(px(11. * k))
            .line_height(px(11. * k * 1.45))
            .font_weight(FontWeight::SEMIBOLD)
            .child(l(locale, "推荐", "Recommended"));
        let ring_a: Hsla = lettering::ramp(stops, 0.04).into();
        let ring_b: Hsla = lettering::ramp(stops, 0.62).into();
        let edge = tone.edge;
        let check_tone = tone;
        let key = SharedString::from(if nova { "edition-nova" } else { "edition-classic" });
        let mut el = div()
            .id(ElementId::Name(key.clone()))
            .relative()
            .w(px(width))
            .flex()
            .flex_col()
            .p(px(pad))
            .rounded(px(radius))
            .bg(mix(tone.surface, tone.surface_hover, hover.max(sel * 0.5)))
            .cursor_pointer();
        if ready {
            el = el.on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                this.select(edition, cx);
                if e.click_count() >= 2 {
                    this.proceed(cx);
                }
            }));
            el = self.hovering(el, key, cx);
        }
        let _ = i;
        el.child(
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
                        cards::paint_ring(w, b, radius, 1., edge.opacity(1. - sel).into());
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

pub(super) fn shadow(color: Hsla, y: f32, blur: f32) -> BoxShadow {
    BoxShadow { inset: false, color, offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(0.) }
}

struct Stage {
    t: f32,
    idle: f32,
    leave: f32,
    reduced: bool,
    night: f32,
    stops: [[f32; 4]; 12],
    hero: Option<Bounds<Pixels>>,
    sig: Option<Bounds<Pixels>>,
    dock: f32,
    mark_w: f32,
    dye: Option<(Point<Pixels>, f32, Hsla)>,
}

/// The glass, then the wordmark on it.
fn paint_stage(w: &mut Window, b: Bounds<Pixels>, s: Stage, caches: &veil::Caches) {
    let Stage { t, idle, leave, reduced, night, stops, hero, sig, dock, mark_w, dye } = s;
    let gone = EASE_LEAVE.sample(leave);
    let frost = EASE_OUT.sample(span(t, 0., FROST_SECS)) * (1. - gone);
    let lights = EASE_IN_OUT.sample(span(t, 0.15, 2.1)) * (1. - EASE_LEAVE.sample((leave * 1.3).min(1.)));
    veil::paint(w, b, veil::Veil { frost, lights, clock: idle, night, stops: &stops, dye }, caches);

    let art = lettering::lettering();
    let (vw, vh) = (b.size.width.as_f32(), b.size.height.as_f32());
    let write_w = (vw * 0.6).clamp(480., 920.).min(vw - 96.).min(vh * 0.42 * art.size[0] / art.size[1]).max(mark_w);
    let s0 = write_w / art.size[0];
    let c0 = (b.origin.x.as_f32() + vw * 0.5, b.origin.y.as_f32() + vh * 0.46);
    let rest = |r: Bounds<Pixels>| (r.size.width.as_f32() / art.size[0], (r.center().x.as_f32(), r.center().y.as_f32()));
    let home = hero.map_or((s0, c0), rest);
    // Between the centre and the rail, as the chapters come and go.
    let (s1, c1) = match sig.filter(|_| dock > 0.001) {
        Some(r) => {
            let (ss, sc) = rest(r);
            (lerp(home.0, ss, dock), (lerp(home.1.0, sc.0, dock), lerp(home.1.1, sc.1, dock)))
        }
        None => home,
    };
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
    let halo = lerp(0.62, 0.24, settle) * touch * lerp(0.55, 1., night) * (1. - 0.75 * dock);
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
            halo_white: lerp(0.1, 0.35, night),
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
    use twilight_shell::title_bar::TITLEBAR_CONTROL_HEIGHT_PX as H;
    let bar = div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(H))
        .flex()
        .flex_row();
    let drag = div()
        .id("welcome-drag")
        .flex_1()
        .h_full()
        .map(twilight_shell::title_bar::caption_drag_area);
    // macOS keeps its native traffic lights; only Windows/Linux draw caption buttons here.
    #[cfg(target_os = "macos")]
    {
        let _ = (w, tone, leave);
        bar.child(drag)
    }
    #[cfg(not(target_os = "macos"))]
    {
        use gpui::WindowControlArea;
        use twilight_shell::title_bar::TITLEBAR_CONTROL_WIDTH_PX as W;
        const MIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M2 8.5h12"/></svg>"#;
        const MAX: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><rect x="2.5" y="2.5" width="11" height="11"/></svg>"#;
        const RESTORE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M4.5 4.5v-2h9v9h-2M2.5 4.5h9v9h-9Z"/></svg>"#;
        const CLOSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="m2.5 2.5 11 11m0-11-11 11"/></svg>"#;
        let ink = tone.ink.opacity(0.72 * (1. - leave));
        let hover = mix(gpui::black().opacity(0.06), gpui::white().opacity(0.08), tone.night);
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
        bar.child(drag)
            .child(button("welcome-min", MIN, WindowControlArea::Min, false))
            .child(button("welcome-max", if w.is_maximized() { RESTORE } else { MAX }, WindowControlArea::Max, false))
            .child(button("welcome-close", CLOSE, WindowControlArea::Close, true))
    }
}

#[derive(Clone, Copy)]
struct Pose {
    dx: f32,
    lift: f32,
    scale: f32,
    alpha: f32,
    blur: f32,
}

/// Paints its child shifted, scaled, faded and out of focus as a single group, leaving layout
/// and hit testing where they are.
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
        let still = p.scale == 1. && p.lift.abs() < 0.01 && p.dx.abs() < 0.01;
        if flat && still {
            child.paint(w, cx);
            return;
        }
        let offset = point(px(p.dx), px(p.lift));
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
        #[cfg(windows)]
        let cache = self.cache.clone();
        w.with_content_mask(Some(ContentMask { bounds: clip }), |w| {
            if !cfg!(windows) || p.blur <= 0.05 {
                w.paint_opacity_layer(p.alpha, |w| {
                    w.paint_transformed_layer(center, p.scale, offset, |w| child.paint(w, cx))
                });
                return;
            }
            #[cfg(windows)]
            {
            let [begin, end] = GroupOpacitySurface::filtered_pair(p.alpha);
            let blur = BackdropBlurSurface::new(p.blur * w.scale_factor(), cache).clamp_to_bounds(true);
            w.paint_transformed_layer(Point::default(), 1., Point::default(), |w| {
                twilight_ui::paint_gpu_surface(w, clip, Default::default(), begin);
                w.paint_transformed_layer(center, p.scale, offset, |w| child.paint(w, cx));
                twilight_ui::paint_gpu_surface(w, clip, Default::default(), Arc::new(blur));
                twilight_ui::paint_gpu_surface(w, clip, Default::default(), end);
            });
            }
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

    #[test]
    fn a_turn_finishes_leaving_before_the_next_page_arrives() {
        // Every block that drifts away has gone before the next page starts settling in.
        assert!(TURN_OUT + 6. * TURN_OUT_STAGGER <= TURN_AT + 0.01);
        assert!(TURN_AT < TURN_IN);
        assert!((FOOTER_SLOT..SLOTS).contains(&CHROME_SLOT));
    }

    #[test]
    fn tone_blends_between_light_and_dark() {
        let blue = accent_color("blue");
        let (light, dark) = (Tone::at(0., blue), Tone::at(1., blue));
        assert!(!light.dark && dark.dark);
        assert!(light.ink.l < 0.2 && dark.ink.l > 0.9);
        let half = Tone::at(0.5, blue);
        assert!(half.ink.l > light.ink.l && half.ink.l < dark.ink.l);
    }
}
