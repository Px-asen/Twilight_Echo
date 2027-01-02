//! The default preset's DSP workbench.
//!
//! Every page of the workbench has a flat colour field of its own with a drawing of what it is
//! about (the live spectrum, the EQ curve, the chain, the resampler, the library), the page rail's
//! plate glides from one page to the next, and a page settles in when it opens. Every control of
//! the classic workbench is kept with its ids, audit records and callbacks; only the layout and
//! the look change.
//!
//! Other presets, workshop themes, the embedded console and `TWILIGHT_GPUI_LEGACY_DSP` keep the
//! classic look.

use super::*;
use gpui::{AnyElement, BoxShadow, Div, Hsla, Rgba, Stateful};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::time::Instant;

mod library;
mod motif;
mod output;
mod overview;
mod rack;

const HEI: &str = "MiSans";
const NUM: &str = "Inter";
const HOVER_SECS: f32 = 0.24;
/// How long a page's drawing takes to settle.
const DRAW_SECS: f32 = 1.9;
/// Height of the page rail's cells.
const CELL_H: f32 = 40.;

/// Whether the workbench wears the default preset's look.
pub(super) fn on(cx: &App) -> bool {
    if std::env::var_os("TWILIGHT_GPUI_LEGACY_DSP").is_some() || crate::classic_frontend(cx) {
        return false;
    }
    crate::ActiveThemeState::try_global(cx).is_some_and(crate::ActiveThemeState::supports_nova_layout)
}

/// A fixed point in time for deterministic captures.
fn visual_frame() -> Option<f32> {
    std::env::var_os("TWILIGHT_GPUI_PROFILE")
        .is_some()
        .then(|| std::env::var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS").ok())
        .flatten()
        .and_then(|v| v.trim().parse().ok())
}

fn key(s: String) -> ElementId {
    ElementId::Name(SharedString::from(s))
}

type Cb<T> = Option<Rc<dyn Fn(T, &mut Window, &mut App)>>;

/// Calls a workbench action with `v`, if the host wired one.
fn send<T: Clone + 'static>(cb: &Cb<T>, v: T) -> impl Fn(&mut Window, &mut App) + 'static {
    let cb = cb.clone();
    move |w, cx| {
        if let Some(cb) = &cb {
            cb(v.clone(), w, cx);
        }
    }
}

/// Calls a workbench action that takes no value, if the host wired one.
fn fire(cb: &Option<Rc<dyn Fn(&mut Window, &mut App)>>) -> impl Fn(&mut Window, &mut App) + 'static {
    let cb = cb.clone();
    move |w, cx| {
        if let Some(cb) = &cb {
            cb(w, cx);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Page {
    tab: AudioWorkspaceTab,
    /// The id suffix the classic header used for this page's tab.
    id: &'static str,
    zh: &'static str,
    en: &'static str,
    group_zh: &'static str,
    group_en: &'static str,
    desc_zh: &'static str,
    desc_en: &'static str,
    hue: u32,
    spark: u32,
    glyph: Glyph,
}

const PAGES: [Page; 5] = [
    Page {
        tab: AudioWorkspaceTab::Overview,
        id: "ov",
        zh: "总览",
        en: "Overview",
        group_zh: "实时监测",
        group_en: "Live monitor",
        desc_zh: "声音此刻的样子：频谱、响度，以及整条信号链是否健康。",
        desc_en: "What the sound looks like right now: spectrum, loudness and the health of the chain.",
        hue: 0x272c6e,
        spark: 0xffcf70,
        glyph: Glyph::Pulse,
    },
    Page {
        tab: AudioWorkspaceTab::Equalizer,
        id: "eq",
        zh: "均衡器",
        en: "Equalizer",
        group_zh: "音色塑形",
        group_en: "Tone shaping",
        desc_zh: "用曲线雕刻音色，或载入耳机校正，让声音回到中性。",
        desc_en: "Sculpt the tone with a curve, or load a headphone correction to bring it back to neutral.",
        hue: 0x2f5bcc,
        spark: 0xffd5a6,
        glyph: Glyph::Sliders,
    },
    Page {
        tab: AudioWorkspaceTab::DspRack,
        id: "rack",
        zh: "效果链",
        en: "DSP Rack",
        group_zh: "处理链路",
        group_en: "Processing chain",
        desc_zh: "按场景组织处理器，拖动即可排序，保存后实时生效。",
        desc_en: "Organise processors by scene, drag to reorder, and hear it live once saved.",
        hue: 0x0b8172,
        spark: 0xffc4ab,
        glyph: Glyph::Chain,
    },
    Page {
        tab: AudioWorkspaceTab::Output,
        id: "out",
        zh: "输出",
        en: "Output",
        group_zh: "设备与格式",
        group_en: "Device & format",
        desc_zh: "决定声音以怎样的采样率、精度与余量抵达你的设备。",
        desc_en: "Decide the rate, precision and headroom your sound reaches the device with.",
        hue: 0xc0322f,
        spark: 0xcdd0ff,
        glyph: Glyph::Speaker,
    },
    Page {
        tab: AudioWorkspaceTab::Library,
        id: "lib",
        zh: "资料库",
        en: "Library",
        group_zh: "资料与插件",
        group_en: "Assets & plug-ins",
        desc_zh: "脉冲响应、EQ 校正与 VST3 插件集中管理，一键绑定到效果链。",
        desc_en: "Impulse responses, EQ corrections and VST3 plug-ins in one place, bound to the chain in a click.",
        hue: 0x6941cf,
        spark: 0xffd0ef,
        glyph: Glyph::Stack,
    },
];

fn page_of(tab: AudioWorkspaceTab) -> (usize, &'static Page) {
    let i = PAGES.iter().position(|p| p.tab == tab).unwrap_or(0);
    (i, &PAGES[i])
}

// ---------------------------------------------------------------------------------------------
// Colour
// ---------------------------------------------------------------------------------------------

fn hex(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    let t = t.clamp(0., 1.);
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }.into()
}

fn white() -> Hsla {
    hex(0xffffff)
}

fn tint(c: Hsla, a: f32) -> Hsla {
    c.opacity(c.a * a)
}

/// The field behind a page's hero; a little deeper at night so it does not glow.
fn field(p: &Page, dark: bool) -> Hsla {
    let h = hex(p.hue);
    if dark { mix(h, hex(0x0b0b0f), 0.26) } else { h }
}

/// The page colour as it reads on the page itself.
fn ink_of(p: &Page, dark: bool) -> Hsla {
    let h = hex(p.hue);
    match (p.tab, dark) {
        (AudioWorkspaceTab::Overview, true) => mix(h, white(), 0.55),
        (_, true) => mix(h, white(), 0.32),
        _ => h,
    }
}

/// The colours one page is printed in.
#[derive(Clone, Copy)]
struct Kit {
    dark: bool,
    ink: Hsla,
    muted: Hsla,
    faint: Hsla,
    line: Hsla,
    card: Hsla,
    /// Sunken wells and quiet buttons.
    well: Hsla,
    hover: Hsla,
    /// The page colour as it reads on the page.
    hue: Hsla,
    /// Filled surfaces in the page colour: primary buttons, the lit segment, selected tiles.
    deep: Hsla,
    /// A pale wash of the page colour.
    tone: Hsla,
    spark: Hsla,
    green: Hsla,
    amber: Hsla,
    red: Hsla,
    blue: Hsla,
}

fn kit(pal: &WorkspacePalette, p: &Page) -> Kit {
    let dark = pal.is_dark;
    let ink = pal.fg;
    let hue = ink_of(p, dark);
    let h = hex(p.hue);
    let deep = if dark {
        mix(h, white(), if p.tab == AudioWorkspaceTab::Overview { 0.3 } else { 0.12 })
    } else {
        h
    };
    Kit {
        dark,
        ink,
        muted: pal.fg_muted,
        faint: tint(pal.fg_muted, 0.62),
        line: ink.opacity(crate::nova::hair(if dark { 0.09 } else { 0.075 })),
        card: if dark { white().opacity(0.045) } else { white() },
        well: if dark { white().opacity(0.06) } else { ink.opacity(0.045) },
        hover: if dark { white().opacity(0.1) } else { ink.opacity(0.08) },
        hue,
        deep,
        tone: hue.opacity(if dark { 0.17 } else { 0.1 }),
        spark: hex(p.spark),
        green: if dark { hex(0x52d08f) } else { hex(0x149a55) },
        amber: if dark { hex(0xf4b44a) } else { hex(0xc27408) },
        red: if dark { hex(0xff6f6f) } else { hex(0xd5303a) },
        blue: if dark { hex(0x86a9ff) } else { hex(0x2f5bcc) },
    }
}

/// The soft lift light cards and plates sit on.
fn lift(dark: bool) -> Vec<BoxShadow> {
    if dark {
        Vec::new()
    } else {
        vec![BoxShadow {
            color: hex(0x1a1f3d).opacity(0.065),
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(-8.),
            inset: false,
        }]
    }
}

fn plate_shadow(dark: bool) -> Vec<BoxShadow> {
    if dark {
        Vec::new()
    } else {
        vec![BoxShadow {
            color: hex(0x1a1f3d).opacity(0.08),
            offset: point(px(0.), px(4.)),
            blur_radius: px(14.),
            spread_radius: px(-4.),
            inset: false,
        }]
    }
}

// ---------------------------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------------------------

fn expo(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t >= 1. { 1. } else { 1. - 2f32.powf(-10. * t) }
}

fn cubic_io(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 { 4. * t * t * t } else { 1. - (-2. * t + 2.).powi(3) / 2. }
}

/// Ease-out with a small overshoot, for marks that pop into place.
fn back(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let (c1, c3) = (1.70158, 2.70158);
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}

/// One render's motion: when the open page changed, and whether anything still moves.
#[derive(Clone)]
struct Frame {
    /// Anything animates at all.
    motion: bool,
    /// Reduced motion: fades stay, travel goes.
    soft: bool,
    /// Seconds since the open page last changed.
    since: f32,
    /// The field colour the hero is fading from.
    from_field: Hsla,
    want: Rc<Cell<bool>>,
}

impl Frame {
    fn lin(&self, delay: f32, dur: f32) -> f32 {
        if !self.motion {
            return 1.;
        }
        let x = ((self.since - delay) / dur).clamp(0., 1.);
        if x < 1. {
            self.want.set(true);
        }
        x
    }
    fn out(&self, delay: f32, dur: f32) -> f32 {
        expo(self.lin(delay, dur))
    }
    fn pop(&self, delay: f32, dur: f32) -> f32 {
        back(self.lin(delay, dur))
    }
    /// Distance for an entrance lift; none under reduced motion.
    fn travel(&self, d: f32) -> f32 {
        if self.soft { 0. } else { d }
    }
    /// Seconds for drawings, which hold still under reduced motion.
    fn draw_t(&self, span: f32) -> f32 {
        if !self.motion || self.soft {
            return 1e4;
        }
        if self.since < span {
            self.want.set(true);
        }
        self.since
    }
}

struct Switch {
    to: usize,
    at: Instant,
    from_field: Hsla,
    shown: Hsla,
}

fn frame(id: &ElementId, index: usize, target: Hsla, tier: u32, w: &mut Window, cx: &mut App) -> Frame {
    let state = w.use_keyed_state(key(format!("{id}-nova-switch")), cx, |_, _| Switch {
        to: index,
        at: Instant::now(),
        // The first open grows out of the page itself.
        from_field: target,
        shown: target,
    });
    let (since, from_field) = state.update(cx, |s, _| {
        if s.to != index {
            s.to = index;
            s.at = Instant::now();
            s.from_field = s.shown;
        }
        (s.at.elapsed().as_secs_f32(), s.from_field)
    });
    let fixed = visual_frame();
    let f = Frame {
        motion: tier > 0 && fixed.is_none(),
        soft: tier <= 120,
        since: fixed.unwrap_or(since),
        from_field,
        want: Rc::new(Cell::new(false)),
    };
    let shown = mix(from_field, target, cubic_io(f.lin(0., 0.55)));
    state.update(cx, |s, _| s.shown = shown);
    f
}

/// Asks for another frame while anything in this pass is still moving.
fn settle(f: &Frame, w: &mut Window) {
    if f.want.get() {
        w.request_animation_frame();
    }
}

struct Reveal {
    open: bool,
    at: Instant,
}

/// A copy of `f` whose clock starts when `open` last turned true, for panels that unfold.
fn reveal(id: String, open: bool, f: &Frame, w: &mut Window, cx: &mut App) -> Frame {
    let state = w.use_keyed_state(key(id), cx, |_, _| Reveal { open: false, at: Instant::now() });
    let since = state.update(cx, |s, _| {
        if open && !s.open {
            s.at = Instant::now();
        }
        s.open = open;
        s.at.elapsed().as_secs_f32()
    });
    Frame { since: if f.motion && visual_frame().is_none() { since } else { 1e4 }, ..f.clone() }
}

struct Glide {
    from: f32,
    to: f32,
    at: Instant,
}

/// A value easing towards `target` over `dur` seconds whenever the target changes.
fn glide(id: String, target: f32, dur: f32, f: &Frame, w: &mut Window, cx: &mut App) -> f32 {
    let state = w.use_keyed_state(key(id), cx, |_, _| Glide { from: target, to: target, at: Instant::now() });
    let on = f.motion;
    let (v, moving) = state.update(cx, |s, _| {
        let sample = |s: &Glide| s.from + (s.to - s.from) * cubic_io(s.at.elapsed().as_secs_f32() / dur);
        if (target - s.to).abs() > 1e-4 {
            s.from = sample(s);
            s.to = target;
            s.at = Instant::now();
        }
        if !on {
            return (s.to, false);
        }
        (sample(s), s.at.elapsed().as_secs_f32() < dur && s.from != s.to)
    });
    if moving {
        f.want.set(true);
    }
    v
}

struct Hover {
    over: bool,
    from: f32,
    to: f32,
    at: Instant,
}

/// A pointer hover that eases in and out.
fn hover(id: String, f: &Frame, w: &mut Window, cx: &mut App) -> (gpui::Entity<Hover>, f32) {
    let state = w.use_keyed_state(key(id), cx, |_, _| Hover { over: false, from: 0., to: 0., at: Instant::now() });
    let touch = w.last_input_was_touch();
    let on = f.motion;
    let (v, moving) = state.update(cx, |s, _| {
        let sample = |s: &Hover| s.from + (s.to - s.from) * expo(s.at.elapsed().as_secs_f32() / HOVER_SECS);
        let target = if s.over && !touch { 1. } else { 0. };
        if target != s.to {
            s.from = sample(s);
            s.to = target;
            s.at = Instant::now();
        }
        if !on {
            return (s.to, false);
        }
        (sample(s), s.at.elapsed().as_secs_f32() < HOVER_SECS && s.from != s.to)
    });
    if moving {
        f.want.set(true);
    }
    (state, v)
}

fn track_hover(state: &gpui::Entity<Hover>) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |over, w, cx| {
        state.update(cx, |s, _| s.over = *over);
        w.refresh();
    }
}

/// Where the pointer is over the hero, from -1 to 1 on both axes, eased.
struct Tilt {
    x: f32,
    y: f32,
    tx: f32,
    ty: f32,
    last: Instant,
}

/// Fades and lifts an element into place.
fn rise(el: impl IntoElement, k: f32, dist: f32) -> Div {
    let d = div().relative().child(el);
    if k >= 1. { d } else { d.top(px(dist * (1. - k))).opacity(k.max(0.)) }
}

// ---------------------------------------------------------------------------------------------
// Flat geometry
// ---------------------------------------------------------------------------------------------

type P = (f32, f32);

fn circle(c: P, r: f32) -> Vec<P> {
    let n = ((r * 1.4) as usize).clamp(20, 120);
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * TAU;
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })
        .collect()
}

fn arc(c: P, r: f32, a0: f32, a1: f32) -> Vec<P> {
    let n = (((a1 - a0).abs() / TAU) * 140.).ceil().max(2.) as usize;
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })
        .collect()
}

fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<P> {
    let r = r.min(w / 2.).min(h / 2.).max(0.);
    let mut pts = Vec::with_capacity(40);
    for (cx, cy, a0) in [(x + w - r, y + r, -PI / 2.), (x + w - r, y + h - r, 0.), (x + r, y + h - r, PI / 2.), (x + r, y + r, PI)] {
        for i in 0..=8 {
            let a = a0 + PI / 2. * i as f32 / 8.;
            pts.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    pts
}

/// A rounded rectangle turned by `angle` around its centre.
fn turned(c: P, w: f32, h: f32, r: f32, angle: f32) -> Vec<P> {
    let (s, co) = angle.sin_cos();
    rrect(-w / 2., -h / 2., w, h, r)
        .into_iter()
        .map(|(x, y)| (c.0 + x * co - y * s, c.1 + x * s + y * co))
        .collect()
}

fn fill(w: &mut Window, polys: &[Vec<P>], color: impl Into<gpui::Background>) {
    let color = color.into();
    let mut pb = PathBuilder::fill();
    let mut any = false;
    for poly in polys.iter().filter(|p| p.len() >= 3) {
        let pts: Vec<_> = poly.iter().map(|(x, y)| point(px(*x), px(*y))).collect();
        pb.add_polygon(&pts, true);
        any = true;
    }
    if any && let Ok(path) = pb.build() {
        w.paint_path(path, color);
    }
}

fn paint(w: &mut Window, polys: &[Vec<P>], color: Hsla) {
    if color.a > 0.003 {
        fill(w, polys, color);
    }
}

fn line(w: &mut Window, pts: &[P], closed: bool, width: f32, color: Hsla) {
    if color.a <= 0.003 || pts.len() < 2 || width <= 0.05 {
        return;
    }
    let mut pb = PathBuilder::stroke(px(width));
    let pts: Vec<_> = pts.iter().map(|(x, y)| point(px(*x), px(*y))).collect();
    pb.add_polygon(&pts, closed);
    if let Ok(path) = pb.build() {
        w.paint_path(path, color);
    }
}

fn dashed(w: &mut Window, pts: &[P], width: f32, dash: f32, gap: f32, color: Hsla) {
    if color.a <= 0.003 || pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::stroke(px(width)).dash_array(&[px(dash), px(gap)]);
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 {
            pb.move_to(point(px(*x), px(*y)));
        } else {
            pb.line_to(point(px(*x), px(*y)));
        }
    }
    if let Ok(path) = pb.build() {
        w.paint_path(path, color);
    }
}

fn disc(w: &mut Window, c: P, r: f32, color: Hsla) {
    if r > 0.1 {
        paint(w, &[circle(c, r)], color);
    }
}

fn ring(w: &mut Window, c: P, r: f32, width: f32, color: Hsla) {
    if r > 0.5 {
        line(w, &circle(c, r), true, width, color);
    }
}

/// A bar with round ends, `len` long from `(x, y)` (its left middle).
fn bar(w: &mut Window, x: f32, y: f32, len: f32, thick: f32, color: Hsla) {
    if len > 0.2 {
        let len = len.max(thick);
        paint(w, &[rrect(x, y - thick / 2., len, thick, thick / 2.)], color);
    }
}

/// A four-pointed twinkle.
fn star(w: &mut Window, c: P, r: f32, color: Hsla) {
    if r <= 0.2 {
        return;
    }
    let mut pts = Vec::with_capacity(16);
    for i in 0..8 {
        let a = -PI / 2. + i as f32 * PI / 4.;
        let rr = if i % 2 == 0 { r } else { r * 0.28 };
        pts.push((c.0 + rr * a.cos(), c.1 + rr * a.sin()));
    }
    paint(w, &[pts], color);
}

fn arrow_head(w: &mut Window, tip: P, dir: P, size: f32, color: Hsla) {
    let len = (dir.0 * dir.0 + dir.1 * dir.1).sqrt().max(1e-4);
    let d = (dir.0 / len, dir.1 / len);
    let base = (tip.0 - d.0 * size, tip.1 - d.1 * size);
    let n = (-d.1, d.0);
    paint(w, &[vec![tip, (base.0 + n.0 * size * 0.62, base.1 + n.1 * size * 0.62), (base.0 - n.0 * size * 0.62, base.1 - n.1 * size * 0.62)]], color);
}

/// Seconds-based entrance inside a drawing: 0 before `delay`, eased to 1 over `dur`.
fn k(t: f32, delay: f32, dur: f32) -> f32 {
    expo((t - delay) / dur)
}

fn kb(t: f32, delay: f32, dur: f32) -> f32 {
    back((t - delay) / dur)
}

// ---------------------------------------------------------------------------------------------
// Pictograms
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Pulse,
    Sliders,
    Chain,
    Speaker,
    Stack,
    Undo,
    Redo,
    Plus,
    Close,
    ChevronDown,
    ChevronUp,
    Arrow,
    Check,
    Pin,
    Play,
    Pause,
    Refresh,
    Popout,
    Dock,
    Path,
    Export,
    Import,
    More,
    Up,
    Down,
    Power,
    Trash,
    Folder,
    Wave,
    Plug,
    Spark,
    Gauge,
}

fn paint_glyph(w: &mut Window, b: Bounds<Pixels>, g: Glyph, col: Hsla) {
    let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
    let s = bw.min(bh);
    if s < 4. {
        return;
    }
    let ox = b.origin.x.as_f32() + (bw - s) / 2.;
    let oy = b.origin.y.as_f32() + (bh - s) / 2.;
    let p = |u: f32, v: f32| (ox + u * s, oy + v * s);
    let sw = (s * 0.1).max(1.4);
    let ln = |w: &mut Window, pts: &[(f32, f32)]| {
        let pts: Vec<P> = pts.iter().map(|(u, v)| p(*u, *v)).collect();
        line(w, &pts, false, sw, col);
    };
    match g {
        Glyph::Pulse => {
            for (i, hgt) in [0.38, 0.74, 0.52, 0.9].iter().enumerate() {
                let x = 0.2 + i as f32 * 0.2;
                let (x0, y0) = p(x - 0.06, 0.5 - hgt / 2.);
                paint(w, &[rrect(x0, y0, s * 0.12, s * hgt, s * 0.06)], col);
            }
        }
        Glyph::Sliders => {
            for (i, kn) in [0.64, 0.3, 0.54].iter().enumerate() {
                let x = 0.22 + i as f32 * 0.28;
                line(w, &[p(x, 0.14), p(x, 0.86)], false, sw * 0.8, tint(col, 0.5));
                disc(w, p(x, *kn), s * 0.11, col);
            }
        }
        Glyph::Chain => {
            line(w, &[p(0.14, 0.5), p(0.86, 0.5)], false, sw * 0.9, tint(col, 0.6));
            disc(w, p(0.17, 0.5), s * 0.1, col);
            disc(w, p(0.5, 0.5), s * 0.16, col);
            disc(w, p(0.83, 0.5), s * 0.1, col);
        }
        Glyph::Speaker => {
            paint(w, &[vec![p(0.1, 0.38), p(0.28, 0.38), p(0.5, 0.18), p(0.5, 0.82), p(0.28, 0.62), p(0.1, 0.62)]], col);
            line(w, &arc(p(0.5, 0.5), s * 0.18, -PI / 4., PI / 4.), false, sw, col);
            line(w, &arc(p(0.5, 0.5), s * 0.34, -PI / 3.6, PI / 3.6), false, sw, tint(col, 0.7));
        }
        Glyph::Stack => {
            let (x0, y0) = p(0.3, 0.12);
            line(w, &rrect(x0, y0, s * 0.56, s * 0.48, s * 0.1), true, sw * 0.9, tint(col, 0.6));
            let (x1, y1) = p(0.14, 0.36);
            paint(w, &[rrect(x1, y1, s * 0.58, s * 0.5, s * 0.1)], col);
        }
        Glyph::Undo | Glyph::Redo => {
            let c = p(0.5, 0.55);
            let r = s * 0.3;
            let (a0, a1) = (PI * 1.02, PI * 2.25);
            let flip = |pt: P| if g == Glyph::Redo { (2. * c.0 - pt.0, pt.1) } else { pt };
            let pts: Vec<P> = arc(c, r, a0, a1).into_iter().map(flip).collect();
            line(w, &pts, false, sw, col);
            let start = (c.0 + r * a0.cos(), c.1 + r * a0.sin());
            let dir = (a0.sin(), -a0.cos());
            let tip = flip((start.0 + dir.0 * s * 0.14, start.1 + dir.1 * s * 0.14));
            let dir = if g == Glyph::Redo { (-dir.0, dir.1) } else { dir };
            arrow_head(w, tip, dir, s * 0.26, col);
        }
        Glyph::Plus => {
            ln(w, &[(0.5, 0.18), (0.5, 0.82)]);
            ln(w, &[(0.18, 0.5), (0.82, 0.5)]);
        }
        Glyph::Close => {
            ln(w, &[(0.24, 0.24), (0.76, 0.76)]);
            ln(w, &[(0.76, 0.24), (0.24, 0.76)]);
        }
        Glyph::ChevronDown => ln(w, &[(0.24, 0.38), (0.5, 0.64), (0.76, 0.38)]),
        Glyph::ChevronUp => ln(w, &[(0.24, 0.62), (0.5, 0.36), (0.76, 0.62)]),
        Glyph::Arrow => {
            ln(w, &[(0.16, 0.5), (0.8, 0.5)]);
            ln(w, &[(0.56, 0.26), (0.82, 0.5), (0.56, 0.74)]);
        }
        Glyph::Check => ln(w, &[(0.18, 0.52), (0.4, 0.74), (0.82, 0.28)]),
        Glyph::Pin => {
            ring(w, p(0.5, 0.5), s * 0.26, sw, col);
            disc(w, p(0.5, 0.5), s * 0.08, col);
            ln(w, &[(0.5, 0.06), (0.5, 0.2)]);
            ln(w, &[(0.5, 0.8), (0.5, 0.94)]);
            ln(w, &[(0.06, 0.5), (0.2, 0.5)]);
            ln(w, &[(0.8, 0.5), (0.94, 0.5)]);
        }
        Glyph::Play => paint(w, &[vec![p(0.28, 0.16), p(0.28, 0.84), p(0.84, 0.5)]], col),
        Glyph::Pause => {
            for x in [0.24, 0.6] {
                let (x0, y0) = p(x, 0.18);
                paint(w, &[rrect(x0, y0, s * 0.17, s * 0.64, s * 0.05)], col);
            }
        }
        Glyph::Refresh => {
            let c = p(0.5, 0.5);
            let r = s * 0.31;
            let (a0, a1) = (-PI * 0.32, PI * 1.32);
            line(w, &arc(c, r, a0, a1), false, sw, col);
            let end = (c.0 + r * a1.cos(), c.1 + r * a1.sin());
            let dir = (-a1.sin(), a1.cos());
            arrow_head(w, (end.0 + dir.0 * s * 0.14, end.1 + dir.1 * s * 0.14), dir, s * 0.26, col);
        }
        Glyph::Popout | Glyph::Dock => {
            ln(w, &[(0.44, 0.18), (0.18, 0.18), (0.18, 0.82), (0.82, 0.82), (0.82, 0.56)]);
            if g == Glyph::Popout {
                ln(w, &[(0.46, 0.54), (0.84, 0.16)]);
                ln(w, &[(0.58, 0.16), (0.84, 0.16), (0.84, 0.42)]);
            } else {
                ln(w, &[(0.84, 0.16), (0.48, 0.52)]);
                ln(w, &[(0.48, 0.26), (0.48, 0.52), (0.74, 0.52)]);
            }
        }
        Glyph::Path => {
            ln(w, &[(0.16, 0.7), (0.38, 0.3), (0.62, 0.7), (0.84, 0.3)]);
            disc(w, p(0.16, 0.7), s * 0.1, col);
            disc(w, p(0.84, 0.3), s * 0.1, col);
        }
        Glyph::Export | Glyph::Import => {
            ln(w, &[(0.16, 0.6), (0.16, 0.84), (0.84, 0.84), (0.84, 0.6)]);
            if g == Glyph::Export {
                ln(w, &[(0.5, 0.66), (0.5, 0.14)]);
                ln(w, &[(0.3, 0.34), (0.5, 0.14), (0.7, 0.34)]);
            } else {
                ln(w, &[(0.5, 0.12), (0.5, 0.64)]);
                ln(w, &[(0.3, 0.44), (0.5, 0.64), (0.7, 0.44)]);
            }
        }
        Glyph::More => {
            for x in [0.2, 0.5, 0.8] {
                disc(w, p(x, 0.5), s * 0.09, col);
            }
        }
        Glyph::Up => {
            ln(w, &[(0.5, 0.84), (0.5, 0.18)]);
            ln(w, &[(0.26, 0.42), (0.5, 0.18), (0.74, 0.42)]);
        }
        Glyph::Down => {
            ln(w, &[(0.5, 0.16), (0.5, 0.82)]);
            ln(w, &[(0.26, 0.58), (0.5, 0.82), (0.74, 0.58)]);
        }
        Glyph::Power => {
            line(w, &arc(p(0.5, 0.55), s * 0.31, -PI / 2. + 0.72, -PI / 2. + TAU - 0.72), false, sw, col);
            ln(w, &[(0.5, 0.1), (0.5, 0.5)]);
        }
        Glyph::Trash => {
            ln(w, &[(0.16, 0.26), (0.84, 0.26)]);
            ln(w, &[(0.38, 0.26), (0.38, 0.14), (0.62, 0.14), (0.62, 0.26)]);
            ln(w, &[(0.26, 0.26), (0.31, 0.86), (0.69, 0.86), (0.74, 0.26)]);
        }
        Glyph::Folder => {
            let pts: Vec<P> = [(0.12, 0.24), (0.4, 0.24), (0.5, 0.36), (0.88, 0.36), (0.88, 0.8), (0.12, 0.8)].iter().map(|(u, v)| p(*u, *v)).collect();
            line(w, &pts, true, sw, col);
        }
        Glyph::Wave => {
            let pts: Vec<P> = (0..=24)
                .map(|i| {
                    let u = i as f32 / 24.;
                    p(0.1 + u * 0.8, 0.5 - (u * TAU * 1.5).sin() * 0.24 * (1. - (u - 0.5).abs()))
                })
                .collect();
            line(w, &pts, false, sw, col);
        }
        Glyph::Plug => {
            let (x0, y0) = p(0.2, 0.36);
            line(w, &rrect(x0, y0, s * 0.6, s * 0.42, s * 0.12), true, sw, col);
            ln(w, &[(0.38, 0.36), (0.38, 0.14)]);
            ln(w, &[(0.62, 0.36), (0.62, 0.14)]);
            ln(w, &[(0.5, 0.78), (0.5, 0.94)]);
        }
        Glyph::Spark => star(w, p(0.5, 0.5), s * 0.46, col),
        Glyph::Gauge => {
            line(w, &arc(p(0.5, 0.62), s * 0.36, PI, TAU), false, sw, tint(col, 0.55));
            line(w, &arc(p(0.5, 0.62), s * 0.36, PI, PI * 1.62), false, sw, col);
            ln(w, &[(0.5, 0.62), (0.68, 0.36)]);
            disc(w, p(0.5, 0.62), s * 0.08, col);
        }
    }
}

fn glyph(g: Glyph, size: f32, col: Hsla) -> gpui::Canvas<()> {
    canvas(|_, _, _| (), move |b, _, w, _| paint_glyph(w, b, g, col)).size(px(size)).flex_shrink_0()
}

// ---------------------------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------------------------

fn tnum() -> gpui::FontFeatures {
    gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// Figures set in Inter with tabular digits.
fn num(el: Div) -> Div {
    el.font_family(crate::nova::num()).font_features(tnum())
}

fn card(k: &Kit) -> Div {
    div()
        .rounded(crate::nova::rad(24.))
        .bg(k.card)
        .shadow(lift(k.dark))
        .p(px(22.))
        .flex()
        .flex_col()
        .gap(px(16.))
}

/// A section title, with an optional count or remark in figures beside it.
fn heading(k: &Kit, title: impl Into<SharedString>, aside: Option<String>) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(px(10.))
        .min_w_0()
        .child(
            div()
                .text_size(px(18.))
                .line_height(px(crate::nova::leading(24.).round()))
                .font_weight(crate::nova::weight(FontWeight::SEMIBOLD))
                .text_color(k.ink)
                .whitespace_nowrap()
                .child(title.into()),
        )
        .when_some(aside, |d, a| d.child(num(div()).text_size(px(13.)).text_color(k.muted).whitespace_nowrap().child(a)))
}

fn caption(k: &Kit, text: impl Into<SharedString>) -> Div {
    div().text_size(px(13.)).line_height(px(crate::nova::leading(20.).round())).text_color(k.muted).child(text.into())
}

/// A quiet statement chip with a coloured dot.
fn chip(k: &Kit, text: impl Into<SharedString>, dot: Option<Hsla>) -> Div {
    div()
        .h(px(28.))
        .px(px(12.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(7.))
        .rounded_full()
        .bg(k.well)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(k.muted)
        .whitespace_nowrap()
        .when_some(dot, |d, c| d.child(div().size(px(7.)).rounded_full().bg(c)))
        .child(text.into())
}

/// A large figure with its unit and what it measures.
fn figure(k: &Kit, value: impl Into<SharedString>, unit: impl Into<SharedString>, label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .min_w_0()
        .child(div().text_size(px(12.5)).text_color(k.muted).whitespace_nowrap().child(label.into()))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(5.))
                .child(num(div()).text_size(px(crate::nova::title(26.))).line_height(px(crate::nova::title(32.))).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).whitespace_nowrap().child(value.into()))
                .child(div().text_size(px(12.5)).text_color(k.muted).whitespace_nowrap().child(unit.into())),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    /// A quiet filled pill.
    Plain,
    /// Text only until hovered.
    Quiet,
    /// Selected: a wash of the page colour.
    Lit,
    /// The page's main action.
    Solid,
    Danger,
}

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A round flat button. Keeps the classic control's id and audit records.
#[derive(IntoElement)]
struct Pill {
    id: String,
    audits: Vec<String>,
    label: Option<SharedString>,
    glyph: Option<Glyph>,
    trail: Option<Glyph>,
    look: Look,
    kit: Kit,
    height: f32,
    disabled: bool,
    /// Looks unavailable but still acts, as the classic control did.
    dim: bool,
    press: bool,
    grow: bool,
    act: Option<Act>,
}

impl Pill {
    fn new(k: &Kit, id: impl Into<String>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            audits: Vec::new(),
            label: Some(label.into()),
            glyph: None,
            trail: None,
            look: Look::Plain,
            kit: *k,
            height: 34.,
            disabled: false,
            dim: false,
            press: false,
            grow: false,
            act: None,
        }
    }
    /// A round button with only a pictogram.
    fn icon(k: &Kit, id: impl Into<String>, g: Glyph) -> Self {
        Self { label: None, glyph: Some(g), ..Self::new(k, id, "") }
    }
    fn glyph(mut self, g: Glyph) -> Self {
        self.glyph = Some(g);
        self
    }
    fn trail(mut self, g: Glyph) -> Self {
        self.trail = Some(g);
        self
    }
    fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }
    fn lit(self, on: bool) -> Self {
        if on { self.look(Look::Lit) } else { self }
    }
    fn small(mut self) -> Self {
        self.height = 28.;
        self
    }
    fn tall(mut self) -> Self {
        self.height = 40.;
        self
    }
    fn grow(mut self) -> Self {
        self.grow = true;
        self
    }
    fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    fn dim(mut self, d: bool) -> Self {
        self.dim = d;
        self
    }
    fn audit(mut self, a: impl Into<String>) -> Self {
        self.audits.push(a.into());
        self
    }
    fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.act = Some(Rc::new(f));
        self
    }
    /// Acts on the press itself, as the classic control did.
    fn on_press(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.press = true;
        self.act = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Pill {
    fn render(self, _w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let k = self.kit;
        let (bg, fg, hov) = match self.look {
            Look::Plain => (k.well, k.ink, k.hover),
            Look::Quiet => (gpui::transparent_black(), k.muted, k.well),
            Look::Lit => (k.tone, k.hue, k.hue.opacity(if k.dark { 0.26 } else { 0.16 })),
            Look::Solid => (k.deep, white(), mix(k.deep, white(), 0.12)),
            Look::Danger => (k.red.opacity(0.1), k.red, k.red.opacity(0.17)),
        };
        let h = self.height;
        let small = h < 30.;
        let mut audits = self.audits;
        audits.insert(0, self.id.clone());
        let label = self.label.clone();
        let mut el = div()
            .on_children_prepainted(move |b, _, cx| {
                for a in &audits {
                    crate::audit::record(a.clone(), b.clone(), cx);
                }
            })
            .id(key(self.id))
            .h(px(h))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap(px(if small { 6. } else { 7. }))
            .rounded_full()
            .bg(bg)
            .text_color(fg)
            .text_size(px(if small { 12.5 } else { 13. }))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .role(gpui::Role::Button);
        if let Some(l) = &label {
            el = el.px(px(if small { 11. } else { 15. })).aria_label(l.clone());
        } else {
            el = el.w(px(h));
        }
        if self.grow {
            el = el.flex_1().min_w_0();
        }
        if self.disabled {
            el = el.opacity(0.4);
        } else {
            if self.dim {
                el = el.opacity(0.45);
            }
            el = el.cursor_pointer().hover(move |s| s.bg(hov)).active(|s| s.opacity(0.78));
            if let Some(act) = self.act {
                if self.press {
                    el = el.on_mouse_down(MouseButton::Left, move |_, w, cx| act(w, cx));
                } else {
                    el = el.on_click(move |_, w, cx| act(w, cx));
                }
            }
        }
        let gsize = if label.is_some() { if small { 13. } else { 14. } } else { (h * 0.42).round() };
        el.when_some(self.glyph, |d, g| d.child(glyph(g, gsize, fg)))
            .when_some(label, |d, l| d.child(div().min_w_0().truncate().child(l)))
            .when_some(self.trail, |d, g| d.child(glyph(g, 12., tint(fg, 0.8))))
    }
}

/// A flat switch: the thumb glides, the track fills with the page colour.
#[allow(clippy::too_many_arguments)]
fn toggle(
    k: &Kit,
    f: &Frame,
    id: String,
    on: bool,
    disabled: bool,
    act: impl Fn(bool, &mut Window, &mut App) + 'static,
    w: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let kk = glide(format!("{id}-nova-k"), if on { 1. } else { 0. }, 0.3, f, w, cx);
    let off = if k.dark { white().opacity(0.16) } else { k.ink.opacity(0.16) };
    let audit = id.clone();
    let el = div()
        .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
        .id(key(id))
        .relative()
        .w(px(42.))
        .h(px(24.))
        .flex_shrink_0()
        .rounded_full()
        .bg(mix(off, k.deep, kk))
        .role(gpui::Role::Switch)
        .aria_toggled(if on { gpui::Toggled::True } else { gpui::Toggled::False })
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(3. + 18. * kk))
                .size(px(18.))
                .rounded_full()
                .bg(white())
                .shadow(plate_shadow(false)),
        );
    if disabled {
        el.opacity(0.4)
    } else {
        el.cursor_pointer().on_click(move |_, w, cx| act(!on, w, cx))
    }
}

/// One option of a segmented control.
struct Seg {
    id: String,
    label: SharedString,
    act: Act,
}

/// A row of options on a well; a plate glides to the chosen one.
fn segmented(k: &Kit, f: &Frame, id: String, items: Vec<Seg>, chosen: Option<usize>, w: &mut Window, cx: &mut App) -> Div {
    let n = items.len().max(1) as f32;
    let at = glide(format!("{id}-nova-seg"), chosen.unwrap_or(0) as f32, 0.42, f, w, cx);
    let moving = f.motion && !f.soft && chosen.is_some_and(|i| (at - i as f32).abs() > 0.001)
        && crate::ActiveThemeState::for_window(w, cx).is_some_and(crate::ActiveThemeState::floating_controls_glass);
    let shown = glide(format!("{id}-nova-seg-on"), if chosen.is_some() { 1. } else { 0. }, 0.3, f, w, cx);
    let plate = if k.dark { white().opacity(0.13) } else { white() };
    let mut row = div().relative().flex().w_full().child(
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(gpui::relative(at / n))
            .w(gpui::relative(1. / n))
            .rounded_full()
            .when(!moving, |d| d.bg(plate))
            .when(moving, |d| d.child(crate::LiquidGlassBox::floating(format!("{id}-moving"), px(16.))
                .follow_pointer(false).box_shadows(Vec::new()).absolute().inset_0().size_full()))
            .shadow(plate_shadow(k.dark))
            .opacity(shown),
    );
    for (i, item) in items.into_iter().enumerate() {
        let lit = cubic_io((1. - (at - i as f32).abs()).clamp(0., 1.)) * shown;
        let audit = item.id.clone();
        let act = item.act;
        row = row.child(
            div()
                .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
                .id(key(item.id))
                .flex_1()
                .min_w_0()
                .h(px(32.))
                .px(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .text_size(px(13.))
                .font_weight(if lit > 0.5 { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .text_color(mix(k.muted, k.ink, lit))
                .hover(|s| s.opacity(0.85))
                .role(gpui::Role::Button)
                .on_click(move |_, w, cx| act(w, cx))
                .child(div().truncate().child(item.label)),
        );
    }
    div().w_full().p(px(4.)).rounded_full().bg(k.well).child(row)
}

/// A horizontal meter bar on a well.
fn meter(k: &Kit, ratio: f32, color: Hsla, thick: f32) -> Div {
    div()
        .w_full()
        .h(px(thick))
        .rounded_full()
        .bg(k.well)
        .overflow_hidden()
        .child(div().h_full().w(gpui::relative(ratio.clamp(0., 1.))).rounded_full().bg(color))
}

// ---------------------------------------------------------------------------------------------
// The workbench frame
// ---------------------------------------------------------------------------------------------

/// Strings the header used to share between pages.
struct Facts {
    rate_khz: String,
    src_khz: String,
    mode_text: &'static str,
}

impl AudioWorkspaceView {
    fn nova_facts(&self, locale: crate::UiLocale) -> Facts {
        let model = &self.model;
        let sample = |rate: u32| format!("{} kHz", rate as f64 / 1000.);
        let rate_khz = model.output_stage.actual_sample_rate_hz.filter(|hz| *hz > 0).map(sample).unwrap_or_else(|| "—".into());
        let src_khz = model
            .output_stage
            .source_sample_rate_hz
            .filter(|hz| *hz > 0)
            .map(sample)
            .unwrap_or_else(|| crate::l(locale, "无输入", "No input").into());
        let mode_text = model.dsp_status(locale);
        Facts { rate_khz, src_khz, mode_text }
    }

    /// The page rail and the workbench switches.
    fn nova_bar(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let model = &self.model;
        let dark = k.dark;
        // One stride for every page keeps the sliding plate uniform; size it to the widest page
        // (the equalizer also carries its status dot) so no label truncates.
        let need = PAGES
            .iter()
            .map(|p| {
                let text = crate::l(locale, p.zh, p.en);
                let run = gpui::TextRun {
                    len: text.len(),
                    font: gpui::Font { family: crate::nova::hei(), weight: FontWeight::SEMIBOLD, ..Default::default() },
                    color: k.ink,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let label = w.text_system().shape_line(text.to_string().into(), px(14.), &[run], None).width.as_f32();
                let dot = if p.tab == AudioWorkspaceTab::Equalizer { 10. + 6. } else { 0. };
                // padding 6 + disc 28 + gap 10 + label + hover nudge 2 + dot + padding 12
                6. + 28. + 10. + label + 2. + dot + 12.
            })
            .fold(0., f32::max);
        let cell = need.ceil().max(if locale.is_en() { 138. } else { 112. });
        let (index, _) = page_of(model.active_tab);
        let x = glide(format!("{}-nova-rail", self.id), index as f32 * cell, 0.5, f, w, cx);
        let at = (x / cell).clamp(0., (PAGES.len() - 1) as f32);
        let plate = if dark { white().opacity(0.085) } else { white() };
        let mut rail = div()
            .relative()
            .flex()
            .flex_shrink_0()
            .p(px(4.))
            .rounded_full()
            .bg(if dark { white().opacity(0.04) } else { k.ink.opacity(0.045) })
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .left(px(4. + x))
                    .w(px(cell))
                    .h(px(CELL_H))
                    .rounded_full()
                    .bg(plate)
                    .shadow(plate_shadow(dark)),
            );
        for (i, p) in PAGES.iter().enumerate() {
            let lit = cubic_io((1. - (at - i as f32).abs()).clamp(0., 1.));
            let active = i == index;
            let (hs, hv) = hover(format!("{}-nova-tab-{}", self.id, p.id), f, w, cx);
            let tone = ink_of(p, dark);
            let deep = if dark { mix(hex(p.hue), white(), if p.tab == AudioWorkspaceTab::Overview { 0.3 } else { 0.16 }) } else { hex(p.hue) };
            let disc_bg = mix(tone.opacity(if dark { 0.15 } else { 0.1 } + 0.08 * hv), deep, lit);
            let mark = mix(tone, white(), lit);
            let label = mix(k.muted, k.ink, hv.max(lit));
            let id = format!("{}-tab-{}", self.id, p.id);
            let audit = id.clone();
            let tab = p.tab;
            let on_sel = self.actions.on_select_tab.clone();
            rail = rail.child(
                div()
                    .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
                    .id(key(id))
                    .w(px(cell))
                    .h(px(CELL_H))
                    .flex_shrink_0()
                    .pl(px(6.))
                    .pr(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded_full()
                    .cursor_pointer()
                    .role(gpui::Role::Tab)
                    .aria_label(crate::l(locale, p.zh, p.en))
                    .on_hover(track_hover(&hs))
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        if let Some(cb) = &on_sel {
                            cb(tab, w, cx);
                        }
                    })
                    .child(
                        div()
                            .size(px(28.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(disc_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(glyph(p.glyph, 13., mark)),
                    )
                    .child(
                        div()
                            .relative()
                            .left(px(2. * hv * (1. - lit)))
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                            .text_color(label)
                            .child(crate::l(locale, p.zh, p.en)),
                    )
                    .when(p.tab == AudioWorkspaceTab::Equalizer, |d| {
                        d.child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(if model.eq_live() { k.green } else { tint(k.muted, 0.4) }))
                    }),
            );
        }

        let on_toggle_dsp = self.actions.on_toggle_dsp.clone();
        let master = div()
            .h(px(CELL_H + 8.))
            .pl(px(8.))
            .pr(px(16.))
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(10.))
            .rounded_full()
            .bg(if dark { white().opacity(0.04) } else { k.ink.opacity(0.045) })
            .child(toggle(
                k,
                f,
                format!("{}-master-dsp", self.id),
                model.dsp_enabled,
                false,
                move |v, w, cx| {
                    if let Some(cb) = &on_toggle_dsp {
                        cb(v, w, cx);
                    }
                },
                w,
                cx,
            ))
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if model.dsp_enabled { k.ink } else { k.muted })
                    .whitespace_nowrap()
                    .child(crate::l(locale, "音效处理", "DSP")),
            );
        let open_sig = model.open_dropdown.as_deref() == Some("signal-path");
        let on_sig = self.actions.on_toggle_dropdown.clone();
        let sig = Pill::new(k, format!("{}-sigpath-btn", self.id), crate::l(locale, "信号路径", "Signal path"))
            .glyph(Glyph::Path)
            .tall()
            .lit(open_sig)
            .on_press(move |w, cx| {
                if let Some(cb) = &on_sig {
                    cb((!open_sig).then(|| "signal-path".into()), w, cx);
                }
            });
        let on_pop = if self.detached_host {
            self.actions.on_dock_detached.clone().or_else(|| self.actions.on_open_detached.clone())
        } else {
            self.actions.on_open_detached.clone()
        };
        let detach = Pill::new(
            k,
            format!("{}-detach-btn", self.id),
            if self.detached_host { crate::l(locale, "收回", "Dock") } else { crate::l(locale, "弹出窗口", "Pop out") },
        )
        .audit(format!("{}-popout-btn", self.id))
        .glyph(if self.detached_host { Glyph::Dock } else { Glyph::Popout })
        .tall()
        .on_press(move |w, cx| {
            if let Some(cb) = &on_pop {
                cb(w, cx);
            }
        });
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(rail)
            .child(div().flex().items_center().gap(px(8.)).child(master).child(sig).child(detach))
    }

    /// Short facts the hero states about its page.
    fn nova_hero_facts(&self, locale: crate::UiLocale, facts: &Facts) -> Vec<String> {
        let m = &self.model;
        let en = locale.is_en();
        let mut out = vec![facts.mode_text.to_string(), format!("{}  →  {}", facts.src_khz, facts.rate_khz)];
        match m.active_tab {
            AudioWorkspaceTab::Overview => {
                if let Some(v) = m.overview.lufs_integrated {
                    out.push(format!("{v:.1} LUFS"));
                }
                let active = m.nodes.iter().filter(|n| n.enabled).count();
                out.push(if en { format!("{active} active nodes") } else { format!("{active} 个活跃节点") });
            }
            AudioWorkspaceTab::Equalizer => {
                let on = m.eq_bands.iter().filter(|b| is_eq_band_active(b, m.eq_mode)).count();
                let mode = match m.eq_mode {
                    EqMode::Graphic => crate::l(locale, "图形均衡", "Graphic"),
                    EqMode::Parametric => crate::l(locale, "参数均衡", "Parametric"),
                };
                out.push(if en { format!("{mode} · {on} bands") } else { format!("{mode} · {on} 个频段") });
                out.push(if en { format!("Preamp {:+.1} dB", m.eq_preamp_db) } else { format!("前级 {:+.1} dB", m.eq_preamp_db) });
            }
            AudioWorkspaceTab::DspRack => {
                let processing = m.nodes.iter().filter(|n| n.active).count();
                out.push(if en {
                    format!("{} nodes · {processing} active", m.nodes.len())
                } else {
                    format!("{} 个节点 · {processing} 个处理中", m.nodes.len())
                });
            }
            AudioWorkspaceTab::Output => {
                out.push(format!(
                    "{} · {}",
                    m.output_stage.target_rate_mode.localized_label(locale),
                    m.output_stage.resampler_quality.localized_label(locale)
                ));
            }
            AudioWorkspaceTab::Library => {
                out.push(if en {
                    format!("{} assets · {} plug-ins", m.assets.len(), m.vst3_catalog.len())
                } else {
                    format!("{} 份资料 · {} 个插件", m.assets.len(), m.vst3_catalog.len())
                });
            }
        }
        if let Some(rev) = m.ack_revision {
            out.push(if en { format!("Synced #{rev}") } else { format!("已同步 #{rev}") });
        }
        out
    }

    /// The colour field heading the open page: kicker, title, description, a few facts and the
    /// page's drawing, all settling in when the page opens.
    #[allow(clippy::too_many_arguments)]
    fn nova_hero(
        &self,
        f: &Frame,
        page: &Page,
        dark: bool,
        compact: bool,
        locale: crate::UiLocale,
        facts: &Facts,
        live: motif::Live,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let target = field(page, dark);
        let bg = mix(f.from_field, target, cubic_io(f.lin(0., 0.55)));
        let ink = motif::Ink { field: bg, spark: hex(page.spark) };
        let height = if compact { 196. } else if page.tab == AudioWorkspaceTab::Overview { 236. } else { 212. };
        let t = f.draw_t(DRAW_SECS);

        // The drawing leans towards the pointer while it is over the hero.
        let tilt_state = w.use_keyed_state(key(format!("{}-nova-tilt", self.id)), cx, |_, _| Tilt { x: 0., y: 0., tx: 0., ty: 0., last: Instant::now() });
        let motion = f.motion && !f.soft;
        let tilt = tilt_state.update(cx, |s, _| {
            let dt = s.last.elapsed().as_secs_f32().min(0.1);
            s.last = Instant::now();
            if !motion {
                s.x = 0.;
                s.y = 0.;
                return (0., 0.);
            }
            let a = 1. - (-dt * 7.).exp();
            s.x += (s.tx - s.x) * a;
            s.y += (s.ty - s.y) * a;
            if (s.tx - s.x).abs() > 0.002 || (s.ty - s.y).abs() > 0.002 {
                f.want.set(true);
            }
            (s.x, s.y)
        });
        let bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
        let seen = bounds.clone();
        let mover = tilt_state.clone();
        let leaver = tilt_state.clone();

        let wh = white();
        let travel = f.travel(16.);
        let kicker = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(wh.opacity(0.78))
            .child(div().size(px(9.)).rounded_full().border_2().border_color(ink.spark))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(wh.opacity(0.92)).child(crate::l(locale, "DSP 工作台", "DSP Workbench")))
            .child(div().child("·"))
            .child(div().child(crate::l(locale, page.group_zh, page.group_en)));
        let title = div()
            .text_size(px(crate::nova::title(if compact { 34. } else { 42. })))
            .line_height(px(crate::nova::title(if compact { 42. } else { 52. })))
            .font_weight(FontWeight::BOLD)
            .text_color(wh)
            .whitespace_nowrap()
            .child(crate::l(locale, page.zh, page.en));
        let description = div()
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(wh.opacity(0.8))
            .child(crate::l(locale, page.desc_zh, page.desc_en));
        let mut chips = div().flex().flex_wrap().gap(px(8.));
        for (i, fact) in self.nova_hero_facts(locale, facts).into_iter().enumerate() {
            let kf = f.out(0.26 + i as f32 * 0.06, 0.7);
            chips = chips.child(rise(
                div()
                    .h(px(28.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .rounded_full()
                    .bg(wh.opacity(0.14))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(wh.opacity(0.94))
                    .max_w(px(320.))
                    .child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(if i == 0 { ink.spark } else { wh.opacity(0.7) }))
                    .child(num(div()).font_family(crate::nova::hei()).min_w_0().truncate().child(fact)),
                kf,
                f.travel(10.),
            ));
        }
        let words = div()
            .relative()
            .h_full()
            .flex()
            .flex_col()
            .justify_between()
            .px(px(if compact { 26. } else { 38. }))
            .py(px(if compact { 24. } else { 30. }))
            .max_w(gpui::relative(if compact { 0.86 } else { 0.56 }))
            .child(rise(kicker, f.out(0.04, 0.7), travel))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(rise(title, f.out(0.1, 0.8), travel * 1.2))
                    .child(rise(description, f.out(0.17, 0.8), travel))
                    .child(div().mt(px(8.)).child(chips)),
            );
        let tab = page.tab;
        let audit_id = format!("{}-nova-hero", self.id);
        let drawing = canvas(
            move |b, _, cx| {
                seen.set(Some(b));
                crate::audit::record(audit_id.clone(), vec![b], cx);
            },
            move |b, _, w, _| {
                let bx = b.origin.x.as_f32();
                let bw = b.size.width.as_f32();
                // The drawing owns the right side; on narrow heroes it shrinks to a corner.
                let left = if compact { bw * 0.6 } else { bw * 0.5 };
                let area = Bounds::new(point(px(bx + left), b.origin.y + px(14.)), gpui::size(px(bw - left - 30.), b.size.height - px(28.)));
                motif::paint_motif(w, area, tab, ink, t, tilt, &live);
            },
        )
        .absolute()
        .inset_0();
        div()
            .id(key(format!("{}-nova-hero-box", self.id)))
            .relative()
            .w_full()
            .h(px(height))
            .rounded(px(if compact { 26. } else { 32. }))
            .overflow_hidden()
            .bg(bg)
            .on_mouse_move(move |e: &MouseMoveEvent, w, cx| {
                let Some(b) = bounds.get() else { return };
                let x = ((e.position.x - b.origin.x).as_f32() / b.size.width.as_f32()).clamp(0., 1.) * 2. - 1.;
                let y = ((e.position.y - b.origin.y).as_f32() / b.size.height.as_f32()).clamp(0., 1.) * 2. - 1.;
                mover.update(cx, |s, _| {
                    s.tx = x;
                    s.ty = y;
                });
                w.refresh();
            })
            .on_hover(move |over, w, cx| {
                if !*over {
                    leaver.update(cx, |s, _| {
                        s.tx = 0.;
                        s.ty = 0.;
                    });
                    w.refresh();
                }
            })
            .child(drawing)
            .child(words)
            .into_any_element()
    }

    /// The state of the draft and the engine, on the pages that edit the chain.
    fn nova_notice(&self, k: &Kit, locale: crate::UiLocale) -> Div {
        let m = &self.model;
        let (dot, text): (Hsla, String) = if !m.status_message.is_empty() {
            (k.hue, m.status_message.clone())
        } else if m.dirty {
            (k.amber, crate::l(locale, "草稿尚未应用，请在机架中保存或还原。", "Draft changes not yet applied. Save or revert in the rack.").into())
        } else if m.ack_revision.is_none() {
            (k.amber, m.dsp_status(locale).into())
        } else if m.direct_mode || !m.dsp_enabled {
            (k.blue, crate::l(locale, "Direct 正在旁路音效，退出直通后才能听到调整。", "Direct mode is bypassing effects; disable Direct to hear adjustments.").into())
        } else {
            (k.green, m.dsp_status(locale).into())
        };
        div()
            .w_full()
            .px(px(18.))
            .py(px(12.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(crate::nova::rad(18.))
            .bg(dot.opacity(if k.dark { 0.12 } else { 0.08 }))
            .child(
                div()
                    .size(px(18.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(dot.opacity(0.22))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(8.)).rounded_full().bg(dot)),
            )
            .child(div().flex_1().min_w_0().text_size(px(13.5)).line_height(px(20.)).text_color(k.ink).child(text))
    }

    /// Where the sound goes, step by step, when the signal-path switch is open.
    fn nova_signal_path(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, facts: &Facts) -> Div {
        let m = &self.model;
        let out = &m.output_stage;
        let en = locale.is_en();
        let active: Vec<&'static str> =
            m.nodes.iter().filter(|n| n.enabled && !m.direct_mode && m.dsp_enabled).map(|n| n.kind.localized_label(locale)).collect();
        let headroom = if out.headroom_enabled {
            if en { format!("Headroom {:.1} dB", out.headroom_gain_db) } else { format!("余量 {:.1} dB", out.headroom_gain_db) }
        } else {
            crate::l(locale, "余量关闭", "Headroom off").into()
        };
        let (mode, quality) = if en {
            (out.target_rate_mode.localized_label(locale), out.resampler_quality.localized_label(locale))
        } else {
            (out.target_rate_mode.label(), out.resampler_quality.label())
        };
        // (title, detail, fill, ink)
        let mut steps: Vec<(String, Option<String>, Hsla, Hsla)> = Vec::new();
        steps.push((crate::l(locale, "源", "Source").into(), Some(facts.src_khz.clone()), k.tone, k.hue));
        if active.is_empty() {
            steps.push((crate::l(locale, "Direct 直通（无活跃 DSP 节点）", "Direct (no active DSP nodes)").into(), None, k.well, k.muted));
        } else {
            for name in active {
                steps.push((name.to_string(), None, k.well, k.ink));
            }
        }
        steps.push(("OutputStage".into(), Some(format!("{mode}, {quality}, {headroom}")), k.well, k.ink));
        steps.push((crate::l(locale, "输出", "Output").into(), Some(facts.rate_khz.clone()), k.deep, white()));
        let count = steps.len();
        let mut flow = div().flex().flex_wrap().items_center().gap(px(8.));
        for (i, (title, detail, bg, fg)) in steps.into_iter().enumerate() {
            let kk = f.out(0.04 + i as f32 * 0.05, 0.6);
            let step = div()
                .h(px(36.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded_full()
                .bg(bg)
                .text_size(px(13.))
                .text_color(fg)
                .whitespace_nowrap()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .when_some(detail, |d, s| d.child(num(div()).font_family(crate::nova::hei()).text_color(tint(fg, 0.72)).child(s)));
            flow = flow.child(rise(step, kk, f.travel(8.)));
            if i + 1 < count {
                flow = flow.child(div().opacity(kk).child(glyph(Glyph::Arrow, 14., k.faint)));
            }
        }
        card(k)
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(heading(k, crate::l(locale, "实时信号路径", "Live Signal Path"), None))
                    .child(chip(k, facts.mode_text, Some(if m.dsp_live() { k.green } else { k.faint }))),
            )
            .child(flow)
    }

    /// The whole workbench in the default preset's look.
    pub(super) fn nova_render(&self, pal: WorkspacePalette, locale: crate::UiLocale, window: &mut Window, cx: &mut App) -> AnyElement {
        let model = &self.model;
        let (index, page) = page_of(model.active_tab);
        let dark = pal.is_dark;
        let tier = crate::control_clock::policy(window, cx);
        let f = frame(&self.id, index, field(page, dark), tier, window, cx);
        let wallpaper = crate::ActiveThemeState::nova_wallpaper(window, cx).is_some();
        let mut k = kit(&pal, page);
        if wallpaper {
            // The page paper is transparent here. Give readings their own contrast.
            k.card = Hsla { a: 0.88, ..pal.card_bg };
        }
        let compact = window.viewport_size().width.as_f32() < 1000.;
        let facts = self.nova_facts(locale);

        // The overview's spectrum feeds both the hero's drawing and the spectrum card.
        let spectrum = (model.active_tab == AudioWorkspaceTab::Overview).then(|| {
            let state = window.use_keyed_state(format!("{}-overview-spectrum", self.id), cx, |_, _| eq_spectrum::Spectrum::default());
            eq_spectrum::frame(&state, &format!("{}-overview", self.id), model, model.overview.fft_enabled, window, cx)
        });
        let live = motif::Live::gather(model, spectrum.as_ref());

        let bar = self.nova_bar(&f, &k, locale, window, cx)
            .when(wallpaper, |bar| bar.bg(k.card).rounded(crate::nova::rad(24.)).p(px(4.)));
        let hero = self.nova_hero(&f, page, dark, compact, locale, &facts, live, window, cx);
        let open_sig = model.open_dropdown.as_deref() == Some("signal-path");
        let sig_frame = reveal(format!("{}-nova-sig", self.id), open_sig, &f, window, cx);
        let notice = matches!(model.active_tab, AudioWorkspaceTab::Equalizer | AudioWorkspaceTab::DspRack | AudioWorkspaceTab::Output);

        let body: AnyElement = match model.active_tab {
            AudioWorkspaceTab::Overview => self.nova_overview(&f, &k, &pal, locale, spectrum.as_ref(), window, cx).into_any_element(),
            // The stock equalizer pads itself by 28px; nudge it by the look's margin so its edge
            // keeps lining up with the other tabs.
            AudioWorkspaceTab::Equalizer => div()
                .mx(px(crate::nova::margin(28.) - 28.))
                .child(self.render_equalizer_tab(window, cx, &pal))
                .into_any_element(),
            AudioWorkspaceTab::DspRack => self.nova_rack(&f, &k, &pal, locale, window, cx).into_any_element(),
            AudioWorkspaceTab::Output => self.nova_output(&f, &k, &pal, locale, window, cx).into_any_element(),
            AudioWorkspaceTab::Library => self.nova_library(&f, &k, &pal, locale, window, cx).into_any_element(),
        };

        let gutter = crate::nova::margin(28.);
        let column = div()
            .w_full()
            .max_w(px(crate::nova::column(1280.)))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(crate::nova::space(18.)))
            .pt(px(crate::nova::space(20.)))
            .pb(px(44.))
            .child(div().px(px(gutter)).child(bar))
            .child(div().px(px(gutter)).child(hero))
            .when(notice, |d| d.child(div().px(px(gutter)).child(rise(self.nova_notice(&k, locale), f.out(0.12, 0.7), f.travel(10.)))))
            .when(open_sig, |d| {
                d.child(div().px(px(gutter)).child(rise(self.nova_signal_path(&sig_frame, &k, locale, &facts), sig_frame.out(0., 0.6), sig_frame.travel(12.))))
            })
            .child(rise(body, f.out(0.14, 0.75), f.travel(24.)));
        settle(&f, window);

        // The theme's app surface may already be translucent, so the look's sheet scales its own
        // alpha once rather than through `paper`, which would square it.
        let paper = crate::nova::page_paper(pal.bg, window, cx);
        let mut root = div().id(self.id.clone()).size_full().overflow_y_scroll().bg(paper).font_family(crate::nova::hei()).child(column);
        use gpui::Refineable as _;
        root.style().refine(&self.style);
        root.into_any_element()
    }
}
