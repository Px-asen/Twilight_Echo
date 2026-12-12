//! The default preset's settings frame. Every section has a flat colour field of its own with a
//! drawing that says what the section is about, the rail's marker glides from one category to
//! the next, and a section settles in when it opens.
//!
//! Other presets, workshop themes, the embedded console and `TWILIGHT_GPUI_LEGACY_SETTINGS`
//! keep the original look.

use super::*;
use gpui::{AnyElement, Bounds, Hsla, MouseMoveEvent, PathBuilder, Rgba, canvas, point};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::time::Instant;
use twilight_theme::{BuiltInThemePresetId, ThemeSelection};

pub(super) const HEI: &str = "MiSans";
/// Rail rows and the gap between them.
pub(super) const ROW: f32 = 40.;
pub(super) const ROW_GAP: f32 = 4.;
const HOVER_SECS: f32 = 0.24;

/// Whether the settings page wears the default preset's look.
pub(super) fn on(embedded: bool, cx: &App) -> bool {
    if embedded || std::env::var_os("TWILIGHT_GPUI_LEGACY_SETTINGS").is_some() || crate::classic_frontend(cx) {
        return false;
    }
    crate::ActiveThemeState::try_global(cx).is_some_and(|t| {
        t.workshop_runtime.is_none()
            && matches!(t.selection, ThemeSelection::Builtin { id: BuiltInThemePresetId::TwilightEchoDefault })
    })
}

/// A fixed point in time for deterministic captures.
fn visual_frame() -> Option<f32> {
    std::env::var_os("TWILIGHT_GPUI_PROFILE")
        .is_some()
        .then(|| std::env::var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS").ok())
        .flatten()
        .and_then(|v| v.trim().parse().ok())
}

// ---------------------------------------------------------------------------------------------
// Colour
// ---------------------------------------------------------------------------------------------

pub(super) fn hex(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

pub(super) fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    let t = t.clamp(0., 1.);
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }.into()
}

fn white() -> Hsla {
    hex(0xffffff)
}

/// The section's own colour: deep enough for white type, distinct from its neighbours.
pub(super) fn hue(key: SettingsSectionKey) -> Hsla {
    hex(match key {
        SettingsSectionKey::Overview => 0x262c5c,
        SettingsSectionKey::General => 0x2f5bcc,
        SettingsSectionKey::Appearance => 0xbd3278,
        SettingsSectionKey::Interface => 0x0b8172,
        SettingsSectionKey::Lyrics => 0x6941cf,
        SettingsSectionKey::Playback => 0xc22f2a,
        SettingsSectionKey::Library => 0x2c7a4c,
        SettingsSectionKey::Storage => 0x1b72a3,
        SettingsSectionKey::Connections => 0xcf5a2c,
        SettingsSectionKey::Hotkeys => 0xa2660f,
        SettingsSectionKey::System => 0x3a4659,
        SettingsSectionKey::Updates => 0x221d45,
    })
}

/// A pale counter-colour printed on the field.
pub(super) fn spark(key: SettingsSectionKey) -> Hsla {
    hex(match key {
        SettingsSectionKey::Overview => 0xffd27a,
        SettingsSectionKey::General => 0xffd5a6,
        SettingsSectionKey::Appearance => 0xffe17c,
        SettingsSectionKey::Interface => 0xffc4ab,
        SettingsSectionKey::Lyrics => 0xffd0ef,
        SettingsSectionKey::Playback => 0xcdd0ff,
        SettingsSectionKey::Library => 0xf3e4a6,
        SettingsSectionKey::Storage => 0xb6f0de,
        SettingsSectionKey::Connections => 0xd2e4ff,
        SettingsSectionKey::Hotkeys => 0xfff0c6,
        SettingsSectionKey::System => 0xaaf0d2,
        SettingsSectionKey::Updates => 0xf7d68e,
    })
}

/// The field behind the hero; a little deeper at night so it does not glow.
pub(super) fn field(key: SettingsSectionKey, dark: bool) -> Hsla {
    let h = hue(key);
    if dark { mix(h, hex(0x0b0b0f), 0.26) } else { h }
}

/// The section colour as it reads on the page itself (icons and the rail's dot).
pub(super) fn ink_of(key: SettingsSectionKey, dark: bool) -> Hsla {
    let h = hue(key);
    match (key, dark) {
        (SettingsSectionKey::Overview | SettingsSectionKey::Updates, true) => mix(h, white(), 0.62),
        (_, true) => mix(h, white(), 0.32),
        (SettingsSectionKey::Updates, false) => mix(h, white(), 0.12),
        _ => h,
    }
}

pub(super) fn group_word(group: SettingsSectionGroup, locale: UiLocale) -> &'static str {
    match group {
        SettingsSectionGroup::Start => l(locale, "常规", "General"),
        SettingsSectionGroup::Interface => l(locale, "界面", "Interface"),
        SettingsSectionGroup::Sound => l(locale, "声音", "Sound"),
        SettingsSectionGroup::Library => l(locale, "音乐库", "Library"),
        SettingsSectionGroup::Connect => l(locale, "连接", "Connections"),
        SettingsSectionGroup::System => l(locale, "系统", "System"),
    }
}

// ---------------------------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------------------------

pub(super) fn expo(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t >= 1. { 1. } else { 1. - 2f32.powf(-10. * t) }
}
pub(super) fn cubic_io(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 { 4. * t * t * t } else { 1. - (-2. * t + 2.).powi(3) / 2. }
}
/// Ease-out with a small overshoot, for marks that pop into place.
pub(super) fn back(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let (c1, c3) = (1.70158, 2.70158);
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}

/// One render's motion: when the open section changed, and whether anything still moves.
#[derive(Clone)]
pub(super) struct Frame {
    /// Anything animates at all.
    pub motion: bool,
    /// Reduced motion: fades stay, travel goes.
    pub soft: bool,
    /// Seconds since the open section last changed.
    pub since: f32,
    /// The field colour the hero is fading from.
    pub from_field: Hsla,
    pub want: Rc<Cell<bool>>,
}

impl Frame {
    pub fn lin(&self, delay: f32, dur: f32) -> f32 {
        if !self.motion {
            return 1.;
        }
        let x = ((self.since - delay) / dur).clamp(0., 1.);
        if x < 1. {
            self.want.set(true);
        }
        x
    }
    pub fn out(&self, delay: f32, dur: f32) -> f32 {
        expo(self.lin(delay, dur))
    }
    /// Distance for an entrance lift; none under reduced motion.
    pub fn travel(&self, d: f32) -> f32 {
        if self.soft { 0. } else { d }
    }
    /// Seconds for drawings, which hold still under reduced motion.
    pub fn draw_t(&self, span: f32) -> f32 {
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
    to: SettingsSectionKey,
    at: Instant,
    from_field: Hsla,
    shown: Hsla,
}

pub(super) fn frame(active: SettingsSectionKey, tier: u32, dark: bool, w: &mut Window, cx: &mut App) -> Frame {
    let target = field(active, dark);
    let state = w.use_keyed_state("settings-echo-switch", cx, |_, _| Switch {
        to: active,
        at: Instant::now(),
        // The first open grows out of the page itself.
        from_field: target,
        shown: target,
    });
    let (since, from_field) = state.update(cx, |s, _| {
        if s.to != active {
            s.to = active;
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
pub(super) fn settle(f: &Frame, w: &mut Window) {
    if f.want.get() {
        w.request_animation_frame();
    }
}

pub(super) struct Glide {
    from: f32,
    to: f32,
    at: Instant,
}

/// A value easing towards `target` over `dur` seconds whenever the target changes.
pub(super) fn glide(key: impl Into<ElementId>, target: f32, dur: f32, f: &Frame, w: &mut Window, cx: &mut App) -> f32 {
    let state = w.use_keyed_state(key, cx, |_, _| Glide { from: target, to: target, at: Instant::now() });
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

pub(super) struct Hover {
    over: bool,
    from: f32,
    to: f32,
    at: Instant,
}

/// A pointer hover that eases in and out.
pub(super) fn hover(key: impl Into<ElementId>, f: &Frame, w: &mut Window, cx: &mut App) -> (gpui::Entity<Hover>, f32) {
    let state = w.use_keyed_state(key, cx, |_, _| Hover { over: false, from: 0., to: 0., at: Instant::now() });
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

pub(super) fn track_hover(state: &gpui::Entity<Hover>) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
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
pub(super) fn rise(el: impl IntoElement, k: f32, dist: f32) -> gpui::Div {
    let d = div().relative().child(el);
    if k >= 1. { d } else { d.top(px(dist * (1. - k))).opacity(k) }
}

// ---------------------------------------------------------------------------------------------
// Flat geometry
// ---------------------------------------------------------------------------------------------

type P = (f32, f32);

fn circle(c: P, r: f32) -> Vec<P> {
    let n = ((r * 1.4) as usize).clamp(20, 120);
    (0..n).map(|i| {
        let a = i as f32 / n as f32 * TAU;
        (c.0 + r * a.cos(), c.1 + r * a.sin())
    }).collect()
}

fn arc(c: P, r: f32, a0: f32, a1: f32) -> Vec<P> {
    let n = (((a1 - a0).abs() / TAU) * 140.).ceil().max(2.) as usize;
    (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        (c.0 + r * a.cos(), c.1 + r * a.sin())
    }).collect()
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

fn fill(w: &mut Window, polys: &[Vec<P>], color: Hsla) {
    if color.a <= 0.003 {
        return;
    }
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

fn disc(w: &mut Window, c: P, r: f32, color: Hsla) {
    if r > 0.1 {
        fill(w, &[circle(c, r)], color);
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
        fill(w, &[rrect(x, y - thick / 2., len, thick, thick / 2.)], color);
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
    fill(w, &[pts], color);
}

/// Seconds-based entrance inside a drawing: 0 before `delay`, eased to 1 over `dur`.
fn k(t: f32, delay: f32, dur: f32) -> f32 {
    expo((t - delay) / dur)
}
fn kb(t: f32, delay: f32, dur: f32) -> f32 {
    back((t - delay) / dur)
}

fn tint(c: Hsla, a: f32) -> Hsla {
    c.opacity(c.a * a)
}

// ---------------------------------------------------------------------------------------------
// The section drawings
// ---------------------------------------------------------------------------------------------

/// How long a section's drawing takes to settle.
const DRAW_SECS: f32 = 1.9;

#[derive(Clone, Copy)]
struct Ink {
    field: Hsla,
    spark: Hsla,
    tint: Hsla,
}

/// Paints `key`'s drawing in `b`, `t` seconds into its entrance, leaning towards the pointer.
fn paint_motif(w: &mut Window, b: Bounds<Pixels>, key: SettingsSectionKey, ink: Ink, t: f32, tilt: P) {
    let (bx, by) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
    if bw < 40. || bh < 40. {
        return;
    }
    let s = bh.min(bw * 0.9);
    let c = (bx + bw * 0.5 + tilt.0 * 8., by + bh * 0.5 + tilt.1 * 6.);
    let wh = white();
    match key {
        SettingsSectionKey::Overview => {
            // Every other section as a star on two orbits around the hub.
            let others: Vec<_> = ALL_SETTINGS_SECTIONS.iter().filter(|s| s.key != SettingsSectionKey::Overview).collect();
            let r = [s * 0.27, s * 0.42];
            for (i, rr) in r.iter().enumerate() {
                let kk = k(t, 0.05 + i as f32 * 0.1, 0.9);
                let a0 = -PI / 2.;
                line(w, &arc(c, *rr, a0, a0 + TAU * kk), kk >= 1., 1.2, tint(wh, 0.16));
            }
            let turn = tilt.0 * 0.12 + (1. - k(t, 0., 1.4)) * 0.9;
            for (i, sec) in others.iter().enumerate() {
                let orbit = r[i % 2];
                let a = -PI / 2. + i as f32 / others.len() as f32 * TAU + turn + if i % 2 == 0 { 0. } else { 0.2 };
                let kk = k(t, 0.15 + i as f32 * 0.045, 0.8);
                let p = (c.0 + orbit * kk * a.cos(), c.1 + orbit * kk * a.sin());
                let size = if i % 3 == 0 { s * 0.045 } else { s * 0.032 };
                disc(w, p, size * kb(t, 0.15 + i as f32 * 0.045, 0.6), spark(sec.key));
            }
            let hub = kb(t, 0., 0.6);
            ring(w, c, s * 0.13 * hub, 1.6, tint(wh, 0.3));
            disc(w, c, s * 0.075 * hub, wh);
            disc(w, c, s * 0.026 * hub, ink.field);
        }
        SettingsSectionKey::General => {
            // Three sliders settling at their values, and a switch turning on.
            let half = (s * 0.62).min(bw * 0.4);
            let knobs = [0.3, 0.76, 0.52];
            for (i, v) in knobs.iter().enumerate() {
                let y = c.1 + (i as f32 - 1.) * s * 0.22;
                let x0 = c.0 - half;
                let len = half * 2.;
                let kk = k(t, 0.1 + i as f32 * 0.09, 1.);
                let pos = v * kk + tilt.0 * 0.03 * (i as f32 - 1.);
                bar(w, x0, y, len, s * 0.028, tint(wh, 0.16));
                bar(w, x0, y, len * pos, s * 0.028, if i == 1 { ink.spark } else { tint(wh, 0.62) });
                let kc = (x0 + len * pos, y);
                let pop = kb(t, 0.05 + i as f32 * 0.09, 0.5);
                disc(w, kc, s * 0.06 * pop, wh);
                disc(w, kc, s * 0.02 * pop, ink.field);
            }
        }
        SettingsSectionKey::Appearance => {
            // Three colours drifting apart, mixing where they overlap.
            let kk = k(t, 0.08, 1.2);
            let d = s * 0.15 * kk;
            let r = s * 0.24 * (0.7 + 0.3 * kb(t, 0., 0.8));
            let cols = [tint(ink.spark, 0.9), tint(wh, 0.42), tint(ink.tint, 0.75)];
            for (i, col) in cols.iter().enumerate() {
                let a = -PI / 2. + i as f32 * TAU / 3. + tilt.0 * 0.25;
                disc(w, (c.0 + d * a.cos(), c.1 + d * a.sin()), r, *col);
            }
            let ko = k(t, 0.3, 1.2);
            let a0 = PI * 0.62;
            line(w, &arc(c, s * 0.44, a0, a0 + TAU * 0.76 * ko), false, 1.4, tint(wh, 0.22));
            for i in 0..5 {
                let a = a0 - 0.18 - i as f32 * 0.17;
                let p = (c.0 + s * 0.44 * a.cos(), c.1 + s * 0.44 * a.sin());
                disc(w, p, s * 0.018 * kb(t, 0.5 + i as f32 * 0.06, 0.5), mix(ink.spark, wh, i as f32 / 5.));
            }
        }
        SettingsSectionKey::Interface => {
            // A player bar and a mini player floating above it.
            let bwid = (s * 1.45).min(bw - 24.);
            let bht = s * 0.3;
            let x = c.0 - bwid / 2.;
            let y = c.1 - bht / 2. + s * 0.1;
            let kin = k(t, 0., 0.9);
            let y = y + (1. - kin) * 14.;
            fill(w, &[rrect(x, y, bwid, bht, bht / 2.)], tint(wh, 0.14 * kin));
            let pad = bht * 0.18;
            let cover = bht - pad * 2.;
            fill(w, &[rrect(x + pad + 4., y + pad, cover, cover, cover * 0.28)], tint(ink.spark, kin));
            let tx = x + pad * 2. + cover + 8.;
            bar(w, tx, y + bht * 0.38, s * 0.34 * k(t, 0.2, 0.8), s * 0.03, tint(wh, 0.86));
            bar(w, tx, y + bht * 0.62, s * 0.2 * k(t, 0.28, 0.8), s * 0.026, tint(wh, 0.42));
            let pc = (x + bwid - bht / 2. - 2., y + bht / 2.);
            disc(w, pc, bht * 0.3 * kb(t, 0.3, 0.6), wh);
            let tr = bht * 0.11;
            fill(w, &[vec![(pc.0 - tr * 0.7, pc.1 - tr), (pc.0 - tr * 0.7, pc.1 + tr), (pc.0 + tr, pc.1)]], tint(ink.field, kin));
            let px0 = tx;
            let plen = pc.0 - bht * 0.5 - px0;
            let prog = 0.64 * k(t, 0.35, 1.3);
            bar(w, px0, y + bht * 0.84, plen, 3., tint(wh, 0.2 * kin));
            bar(w, px0, y + bht * 0.84, plen * prog, 3., tint(ink.spark, kin));
            // The mini player.
            let km = k(t, 0.45, 0.9);
            let mw = s * 0.62;
            let mh = s * 0.15;
            let mx = c.0 + bwid * 0.5 - mw - s * 0.06 + tilt.0 * 6.;
            let my = y - mh - s * 0.12 - (1. - km) * 18. + tilt.1 * 4.;
            fill(w, &[rrect(mx, my, mw, mh, mh / 2.)], tint(wh, 0.92 * km));
            disc(w, (mx + mh / 2., my + mh / 2.), mh * 0.3, tint(ink.field, km));
            for i in 0..3 {
                let hgt = mh * [0.34, 0.56, 0.42][i];
                fill(w, &[rrect(mx + mh + 6. + i as f32 * mh * 0.3, my + mh / 2. - hgt / 2., 3.5, hgt, 1.75)], tint(ink.field, 0.7 * km));
            }
            bar(w, mx + mh + mh * 1.1, my + mh / 2., mw - mh * 2.4, 3., tint(ink.field, 0.22 * km));
        }
        SettingsSectionKey::Lyrics => {
            // Lines of a song scrolling up, the current one being sung.
            let lens = [0.58, 0.86, 1.04, 0.66, 0.9, 0.5];
            let gap = s * 0.135;
            let x0 = c.0 - s * 0.62;
            let scroll = (1. - k(t, 0., 1.2)) * gap * 1.4;
            for (i, len) in lens.iter().enumerate() {
                let y = c.1 + (i as f32 - 2.) * gap + scroll;
                if y < by + 10. || y > by + bh - 10. {
                    continue;
                }
                let ki = k(t, 0.06 * i as f32, 0.8);
                let full = s * len * ki;
                if i == 2 {
                    let thick = s * 0.062;
                    bar(w, x0, y, full, thick, tint(wh, 0.3));
                    let sung = 0.12 + 0.6 * k(t, 0.35, 1.5);
                    bar(w, x0, y, full * sung, thick, wh);
                    disc(w, (x0 + full * sung, y), thick * 0.62 * ki, ink.spark);
                } else {
                    let far = (i as f32 - 2.).abs();
                    bar(w, x0 + tilt.0 * 3. * far, y, full, s * 0.036, tint(wh, 0.34 - far * 0.07));
                }
            }
        }
        SettingsSectionKey::Playback => {
            // A waveform, the played part lit, with the playhead resting on it.
            let n = 34;
            let span = (s * 1.5).min(bw - 30.);
            let step = span / n as f32;
            let x0 = c.0 - span / 2.;
            let played = 0.44;
            for i in 0..n {
                let u = i as f32 / (n - 1) as f32;
                let env = (0.35 + 0.65 * (u * PI).sin()) * (0.55 + 0.45 * ((i as f32 * 1.7).sin() * 0.5 + (i as f32 * 0.63).cos() * 0.5).abs());
                let grow = kb(t, 0.04 + (u - 0.5).abs() * 0.5, 0.7);
                let hgt = (s * 0.7 * env * grow).max(4.);
                let x = x0 + i as f32 * step;
                let col = if u <= played { ink.spark } else { tint(wh, 0.3) };
                fill(w, &[rrect(x, c.1 - hgt / 2. + tilt.1 * 3. * (u - 0.5), step * 0.56, hgt, step * 0.28)], col);
            }
            let kp = k(t, 0.5, 0.7);
            let hx = x0 + span * played + step * 0.28;
            line(w, &[(hx, c.1 - s * 0.42 * kp), (hx, c.1 + s * 0.42 * kp)], false, 1.6, tint(wh, 0.85));
            disc(w, (hx, c.1 - s * 0.42 * kp), 5. * kp, wh);
        }
        SettingsSectionKey::Library => {
            // Records sliding out of their sleeve.
            // The record furthest out lies on top, so every label shows.
            let r = s * 0.29;
            let side = r * 2.1;
            let sleeve = (c.0 - s * 0.52 + tilt.0 * 4., c.1);
            let targets = [s * 0.3, s * 0.62, s * 0.94];
            let labels = [ink.spark, wh, ink.tint];
            for (i, dx) in targets.iter().enumerate() {
                let kk = k(t, 0.12 + (2 - i) as f32 * 0.12, 1.1);
                let p = (sleeve.0 + dx * kk, c.1 + tilt.1 * 3.);
                disc(w, p, r, mix(ink.field, hex(0x000000), 0.38));
                for g in 0..4 {
                    ring(w, p, r * (0.88 - g as f32 * 0.12), 1., tint(wh, 0.09));
                }
                disc(w, p, r * 0.32, labels[i]);
                disc(w, p, r * 0.05, mix(ink.field, hex(0x000000), 0.38));
            }
            fill(w, &[rrect(sleeve.0 - side / 2., sleeve.1 - side / 2., side, side, s * 0.05)], ink.tint);
            ring(w, (sleeve.0, sleeve.1), side * 0.3, 2., tint(ink.field, 0.3));
            disc(w, (sleeve.0, sleeve.1), side * 0.1, tint(ink.spark, 0.95));
        }
        SettingsSectionKey::Storage => {
            // Drops falling into a tray, beside cache shelves filling up.
            let ax = c.0 - s * 0.36;
            for i in 0..4 {
                let kd = k(t, 0.08 + i as f32 * 0.1, 0.7);
                let y = c.1 - s * 0.36 + i as f32 * s * 0.12 - (1. - kd) * s * 0.3;
                disc(w, (ax, y), s * (0.016 + i as f32 * 0.006), tint(wh, (0.35 + i as f32 * 0.18) * kd));
            }
            let kc = k(t, 0.45, 0.7);
            let cy = c.1 + s * 0.1 - (1. - kc) * 10.;
            let cw = s * 0.12;
            line(w, &[(ax - cw, cy - cw * 0.6), (ax, cy + cw * 0.4), (ax + cw, cy - cw * 0.6)], false, 5., tint(ink.spark, kc));
            let tw = s * 0.26;
            let ty = c.1 + s * 0.3;
            line(w, &[(ax - tw, ty - s * 0.1), (ax - tw, ty), (ax + tw, ty), (ax + tw, ty - s * 0.1)], false, 4., tint(wh, 0.9 * k(t, 0.2, 0.6)));
            let lx = c.0 + s * 0.1;
            let lw = (s * 0.62).min(bx + bw - lx - 24.);
            for (i, v) in [0.82, 0.48, 0.3].iter().enumerate() {
                let y = c.1 - s * 0.2 + i as f32 * s * 0.2 + tilt.1 * 2.;
                let kf = k(t, 0.3 + i as f32 * 0.12, 1.2);
                fill(w, &[rrect(lx, y - s * 0.06, lw, s * 0.12, s * 0.06)], tint(wh, 0.13));
                fill(w, &[rrect(lx, y - s * 0.06, (lw * v * kf).max(s * 0.12), s * 0.12, s * 0.06)], if i == 0 { ink.spark } else { tint(wh, 0.55) });
            }
        }
        SettingsSectionKey::Connections => {
            // A hub reaching out to its devices.
            let n = 6;
            for i in 0..n {
                let a = -PI / 2. + 0.45 + i as f32 * TAU / n as f32 + tilt.0 * 0.08;
                let rr = s * if i % 2 == 0 { 0.44 } else { 0.34 };
                let end = (c.0 + rr * 1.35 * a.cos(), c.1 + rr * a.sin());
                let bend = (c.0 + rr * 0.6 * (a + 0.5).cos(), c.1 + rr * 0.6 * (a + 0.5).sin());
                let kl = k(t, 0.1 + i as f32 * 0.07, 0.9);
                let m = 24;
                let pts: Vec<P> = (0..=((m as f32 * kl) as usize).max(1))
                    .map(|j| {
                        let u = j as f32 / m as f32;
                        let q = |a: f32, b: f32, cc: f32| (1. - u) * (1. - u) * a + 2. * (1. - u) * u * b + u * u * cc;
                        (q(c.0, bend.0, end.0), q(c.1, bend.1, end.1))
                    })
                    .collect();
                line(w, &pts, false, 1.6, tint(wh, 0.34));
                let pop = kb(t, 0.45 + i as f32 * 0.07, 0.5);
                let col = match i % 3 {
                    0 => ink.spark,
                    1 => tint(wh, 0.85),
                    _ => ink.tint,
                };
                disc(w, end, s * if i % 2 == 0 { 0.05 } else { 0.036 } * pop, col);
            }
            let hub = kb(t, 0., 0.6);
            ring(w, c, s * 0.15 * hub, 1.6, tint(wh, 0.28));
            disc(w, c, s * 0.085 * hub, wh);
            disc(w, c, s * 0.03 * hub, ink.field);
        }
        SettingsSectionKey::Hotkeys => {
            // Keycaps, three of them pressed together.
            let key = s * 0.19;
            let gap = s * 0.05;
            let rows: [&[f32]; 3] = [&[1., 1., 1., 1., 1.], &[1., 1., 1., 1., 1.], &[1., 2.6, 1.]];
            let lit = [(0usize, 1usize), (1, 3), (2, 1)];
            let total = 5. * key + 4. * gap;
            for (r, cols) in rows.iter().enumerate() {
                let width: f32 = cols.iter().map(|u| u * key).sum::<f32>() + gap * (cols.len() - 1) as f32;
                let mut x = c.0 - total / 2. + (total - width) / 2. + if r == 1 { key * 0.3 } else { 0. } - key * 0.15;
                let y = c.1 - (key * 1.5 + gap) + r as f32 * (key + gap);
                for (ci, u) in cols.iter().enumerate() {
                    let wdt = u * key;
                    let delay = 0.04 * (r + ci) as f32;
                    let pop = kb(t, delay, 0.55);
                    let on = lit.iter().position(|&(lr, lc)| lr == r && lc == ci);
                    let press = on.map(|o| k(t, 0.7 + o as f32 * 0.16, 0.35)).unwrap_or(0.);
                    let (kx, ky) = (x + wdt / 2., y + key / 2.);
                    let (ww, hh) = (wdt * pop, key * pop);
                    let dip = press * key * 0.06;
                    fill(w, &[rrect(kx - ww / 2., ky - hh / 2. + key * 0.07, ww, hh, key * 0.22)], tint(hex(0x000000), 0.18 * pop));
                    let top = match on {
                        Some(0) => mix(tint(wh, 0.14), ink.spark, press),
                        Some(_) => mix(tint(wh, 0.14), tint(wh, 0.92), press),
                        None => tint(wh, 0.14),
                    };
                    fill(w, &[rrect(kx - ww / 2., ky - hh / 2. + dip, ww, hh, key * 0.22)], top);
                    if on.is_some() {
                        disc(w, (kx, ky + dip), key * 0.08 * press, tint(ink.field, 0.8));
                    }
                    x += wdt + gap;
                }
            }
        }
        SettingsSectionKey::System => {
            // A maintenance dial: ticks sweeping round, a healthy arc and a tick.
            let n = 60;
            let sweep = k(t, 0., 1.2);
            let turn = tilt.0 * 0.1;
            for i in 0..n {
                let u = i as f32 / n as f32;
                if u > sweep {
                    break;
                }
                let a = -PI / 2. + u * TAU + turn;
                let long = i % 5 == 0;
                let (r0, r1) = (s * 0.44, s * if long { 0.37 } else { 0.4 });
                line(w, &[(c.0 + r0 * a.cos(), c.1 + r0 * a.sin()), (c.0 + r1 * a.cos(), c.1 + r1 * a.sin())], false, if long { 2. } else { 1.2 }, tint(wh, if long { 0.5 } else { 0.26 }));
            }
            ring(w, c, s * 0.28, 7., tint(wh, 0.12));
            let ka = k(t, 0.2, 1.4);
            line(w, &arc(c, s * 0.28, -PI / 2., -PI / 2. + TAU * 0.82 * ka), false, 7., ink.spark);
            let pop = kb(t, 0.35, 0.6);
            disc(w, c, s * 0.16 * pop, wh);
            let kt = k(t, 0.7, 0.5);
            let m = s * 0.07;
            let tick = [(c.0 - m, c.1), (c.0 - m * 0.25, c.1 + m * 0.75), (c.0 + m * 1.1, c.1 - m * 0.7)];
            let upto = (kt * 2.).min(2.);
            let mut pts = vec![tick[0]];
            if upto > 0. {
                let a = upto.min(1.);
                pts.push((tick[0].0 + (tick[1].0 - tick[0].0) * a, tick[0].1 + (tick[1].1 - tick[0].1) * a));
            }
            if upto > 1. {
                let a = upto - 1.;
                pts.push((tick[1].0 + (tick[2].0 - tick[1].0) * a, tick[1].1 + (tick[2].1 - tick[1].1) * a));
            }
            line(w, &pts, false, 4.5, ink.field);
        }
        SettingsSectionKey::Updates => {
            // Twilight: a crescent rising among stars, its echo rippling outwards.
            let mc = (c.0 + s * 0.06, c.1 + (1. - k(t, 0., 1.2)) * s * 0.22);
            for i in 0..4 {
                let kr = k(t, 0.2 + i as f32 * 0.12, 1.2);
                let rr = s * (0.27 + i as f32 * 0.1) * (0.75 + 0.25 * kr);
                ring(w, mc, rr, 1.4, tint(wh, (0.2 - i as f32 * 0.04) * kr));
            }
            let mr = s * 0.2;
            disc(w, mc, mr, ink.spark);
            disc(w, (mc.0 + mr * 0.48 + tilt.0 * 2., mc.1 - mr * 0.36), mr * 0.88, ink.field);
            let stars = [(-0.62, -0.32, 6.5), (-0.42, 0.3, 4.), (0.52, -0.38, 5.), (0.6, 0.26, 7.), (-0.15, -0.46, 3.5), (0.28, 0.44, 3.5), (-0.7, 0.06, 3.)];
            for (i, (dx, dy, r)) in stars.iter().enumerate() {
                let tw = kb(t, 0.45 + i as f32 * 0.08, 0.5);
                star(w, (c.0 + dx * s + tilt.0 * 5. * (i % 3) as f32, c.1 + dy * s + tilt.1 * 4.), r * tw, tint(wh, 0.9));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The hero
// ---------------------------------------------------------------------------------------------

impl SettingsPageView {
    /// Short facts the hero can state about its section.
    fn echo_facts(&self, locale: UiLocale) -> Vec<String> {
        let m = &self.model;
        use super::overview as o;
        let mut out = match m.active_section {
            SettingsSectionKey::Overview => vec![o::overview_theme_summary_for(m, locale), o::overview_device_summary_for(m, locale)],
            SettingsSectionKey::Appearance => vec![o::overview_theme_summary_for(m, locale)],
            SettingsSectionKey::Playback => vec![o::overview_device_summary_for(m, locale), o::overview_audio_meta_for(m, locale)],
            SettingsSectionKey::Library => vec![o::overview_library_summary_for(m, locale)],
            SettingsSectionKey::Storage => vec![o::overview_storage_meta_for(m, locale)],
            SettingsSectionKey::Updates => vec![o::overview_version_title(m)],
            _ => Vec::new(),
        };
        out.retain(|s| !s.trim().is_empty());
        out
    }

    /// The colour field heading the open section: kicker, title, description, a few facts and
    /// the section's drawing, all settling in when the section opens.
    pub(super) fn echo_hero(&self, f: &Frame, dark: bool, compact: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let m = &self.model;
        let key = m.active_section;
        let info = key.info();
        let target = field(key, dark);
        let bg = mix(f.from_field, target, cubic_io(f.lin(0., 0.55)));
        let ink = Ink { field: bg, spark: spark(key), tint: mix(hue(key), white(), 0.45) };
        let height = if compact { 196. } else { 232. };
        let t = f.draw_t(DRAW_SECS);

        // The drawing leans towards the pointer while it is over the hero.
        let tilt_state = window.use_keyed_state("settings-echo-tilt", cx, |_, _| Tilt { x: 0., y: 0., tx: 0., ty: 0., last: Instant::now() });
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
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(wh.opacity(0.92)).child(l(locale, "设置", "Settings")))
            .child(div().child("·"))
            .child(div().child(group_word(info.group, locale)));
        let title = div()
            .text_size(px(if compact { 34. } else { 42. }))
            .line_height(px(if compact { 42. } else { 52. }))
            .font_weight(FontWeight::BOLD)
            .text_color(wh)
            .whitespace_nowrap()
            .child(info.localized_label(locale))
            .css_scope("h1", &["settings-page-title"]);
        let description = div()
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(wh.opacity(0.8))
            .child(info.localized_description(locale))
            .css_scope("p", &["settings-page-description"])
            .observe_bounds(|b, _, c| crate::audit::record("settings-page-description".into(), vec![b], c));
        let mut facts = div().flex().flex_wrap().gap(px(8.));
        for (i, fact) in self.echo_facts(locale).into_iter().enumerate() {
            let kf = f.out(0.26 + i as f32 * 0.06, 0.7);
            facts = facts.child(rise(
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
                    .child(div().min_w_0().truncate().child(fact)),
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
            .max_w(gpui::relative(if compact { 0.86 } else { 0.58 }))
            .child(rise(kicker, f.out(0.04, 0.7), travel))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(rise(title, f.out(0.1, 0.8), travel * 1.2))
                    .child(rise(description, f.out(0.17, 0.8), travel))
                    .child(div().mt(px(8.)).child(facts)),
            );
        let motif = canvas(
            move |b, _, cx| {
                seen.set(Some(b));
                crate::audit::record("settings-echo-hero".into(), vec![b], cx);
            },
            move |b, _, w, _| {
                let bx = b.origin.x.as_f32();
                let bw = b.size.width.as_f32();
                // The drawing owns the right side; on narrow heroes it shrinks to a corner.
                let left = if compact { bw * 0.58 } else { bw * 0.5 };
                let area = Bounds::new(
                    point(px(bx + left), b.origin.y + px(14.)),
                    gpui::size(px(bw - left - 30.), b.size.height - px(28.)),
                );
                paint_motif(w, area, key, ink, t, tilt);
            },
        )
        .absolute()
        .inset_0();
        div()
            .id("settings-echo-hero")
            .relative()
            .w_full()
            .h(px(height))
            .rounded(px(if compact { 26. } else { 32. }))
            .overflow_hidden()
            .bg(bg)
            .font_family(HEI)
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
            .child(motif)
            .child(words)
            .into_any_element()
    }
}

// ---------------------------------------------------------------------------------------------
// The rail
// ---------------------------------------------------------------------------------------------

impl SettingsPageView {
    /// The category rail: round rows with a coloured disc per section, and a white plate that
    /// glides to the open one, lighting each disc it passes on the way.
    ///
    /// The plate is the strip's first child, so the rows are children `1..=12`.
    pub(super) fn echo_strip(
        &self,
        f: &Frame,
        pal: &WorkspacePalette,
        max_h: f32,
        scroll: &gpui::Entity<SettingsScrollState>,
        focus: &gpui::Entity<Vec<gpui::FocusHandle>>,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Stateful<gpui::Div> {
        let locale = ActiveLocaleState::current(cx);
        let dark = pal.is_dark;
        let (ink, muted) = (pal.fg, pal.fg_muted);
        let pitch = ROW + ROW_GAP;
        let len = ALL_SETTINGS_SECTIONS.len();
        let active_index = ALL_SETTINGS_SECTIONS.iter().position(|s| s.key == self.model.active_section).unwrap_or(0);
        let y = glide("settings-echo-rail", active_index as f32 * pitch, 0.5, f, window, cx);
        let at = (y / pitch).clamp(0., (len - 1) as f32);
        let lo = (at.floor() as usize).min(len - 1);
        let hi = (lo + 1).min(len - 1);
        let dot = mix(ink_of(ALL_SETTINGS_SECTIONS[lo].key, dark), ink_of(ALL_SETTINGS_SECTIONS[hi].key, dark), at - lo as f32);
        let plate = if dark { white().opacity(0.075) } else { white() };
        let lift = if dark {
            Vec::new()
        } else {
            vec![gpui::BoxShadow {
                color: hex(0x1a1f3d).opacity(0.07),
                offset: point(px(0.), px(6.)),
                blur_radius: px(18.),
                spread_radius: px(-4.),
                inset: false,
            }]
        };
        let mut strip = div()
            .id("settings-category-strip")
            .track_scroll(&scroll.read(cx).category_handle)
            .relative()
            .max_h(px(max_h))
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(ROW_GAP))
            .font_family(HEI)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(y))
                    .h(px(ROW))
                    .rounded_full()
                    .bg(plate)
                    .shadow(lift)
                    .child(div().absolute().right(px(16.)).top(px(ROW / 2. - 3.)).size(px(6.)).rounded_full().bg(dot)),
            );
        for (index, sec) in ALL_SETTINGS_SECTIONS.iter().enumerate() {
            let active = index == active_index;
            let key = sec.key;
            // How much of the plate covers this row right now.
            let lit = cubic_io((1. - (at - index as f32).abs()).clamp(0., 1.));
            let (hs, hv) = hover(SharedString::from(format!("settings-echo-nav-{}", sec.id_str)), f, window, cx);
            let tone = ink_of(key, dark);
            let deep = if dark { mix(hue(key), white(), 0.16) } else { hue(key) };
            let disc_bg = mix(tone.opacity(if dark { 0.15 } else { 0.1 } + 0.08 * hv), deep, lit);
            let icon = mix(tone, white(), lit);
            let label = mix(muted, ink, hv.max(lit));
            let audit_id = format!("settings-nav-{}", sec.id_str);
            let on_sel = self.actions.on_select_section.clone();
            let keyboard = on_sel.clone();
            let handles = focus.clone();
            let handle = focus.read(cx)[index].clone().tab_stop(active);
            strip = strip.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| crate::audit::record(audit_id.clone(), bounds, cx))
                    .id(ElementId::Name(SharedString::from(format!("{}-nav-{}", self.id, sec.id_str))))
                    .w_full()
                    .h(px(ROW))
                    .flex_shrink_0()
                    .track_focus(&handle)
                    .tab_stop(active)
                    .role(gpui::Role::Button)
                    .aria_label(sec.localized_label(locale))
                    .focus_visible(move |style| style.border_2().border_color(tone))
                    .on_key_down(move |event, w, cx| {
                        let next = match event.keystroke.key.as_str() {
                            "home" => 0,
                            "end" => len - 1,
                            "down" | "right" => (index + 1) % len,
                            "up" | "left" => (index + len - 1) % len,
                            "enter" | "space" => index,
                            _ => return,
                        };
                        let target = handles.read(cx)[next].clone();
                        w.focus(&target, cx);
                        if let Some(cb) = &keyboard {
                            cb(ALL_SETTINGS_SECTIONS[next].key, None, w, cx);
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_hover(track_hover(&hs))
                    .relative()
                    .bg(ink.opacity(if dark { 0.05 } else { 0.035 } * hv * (1. - lit)))
                    .pl(px(6.))
                    .pr(px(30.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(key, None, w, a);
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
                            .child(settings_section_icon(key, px(13.), icon)),
                    )
                    .child(
                        div()
                            .relative()
                            .left(px(2.5 * hv))
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                            .text_color(label)
                            .child(sec.localized_label(locale)),
                    ),
            );
        }
        strip
    }
}
