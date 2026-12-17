//! The zones page in Nova print. Every zone is a room: a card inked from its own cover, whose
//! artwork sends rings of printed dots outward while it plays. Rooms that are silent stay flat
//! paper; the selected room opens below as a full-width detail, and the ways out of this
//! computer (output bridges, phone remotes and casting) close the page.
use super::*;
use crate::control_transition::animation_enabled;
use crate::echo::{
    Beat, Mo, Pts, arc_pts, back, circle_pts, clear_of_corners, cubic_io, dot, expo, fill_polys, glide, glyph, hex,
    hover, mix, stroke_line, track_hover,
};
use crate::hifi_nova::kit::{
    Act, Pal, Pill, badge, bang, caution, drive, figure, hei, hollow, mark, note, on_color, pill, posed, press, ring,
    rise, run, signature, slider, speaker, stagger, switch_row, tick_mark,
};
use gpui::{BoxShadow, Canvas, Div};
use std::{
    cell::{Cell, RefCell},
    f32::consts::{PI, TAU},
    rc::Rc,
    time::Instant,
};

#[path = "zones_nova_detail.rs"]
mod detail;
#[path = "zones_nova_links.rs"]
mod links;

// ---------------------------------------------------------------------------------------------
// Context
// ---------------------------------------------------------------------------------------------

/// What every block of the page reads: the model, the bus, the page inks and the clock.
struct Nz<'a> {
    m: &'a ZonesPageModel,
    a: &'a ZonesActions,
    locale: UiLocale,
    p: Pal,
    mo: Mo,
    /// Content width inside the page gutters.
    cw: f32,
}

impl Nz<'_> {
    fn t(&self, zh: &'static str, en: &'static str) -> &'static str {
        l(self.locale, zh, en)
    }
    fn en(&self) -> bool {
        self.locale.is_en()
    }
    /// An expo ease over a local clock in seconds, asking for frames while it runs.
    fn ease(&self, t: f32, dur: f32) -> f32 {
        if !self.mo.on {
            return 1.;
        }
        let x = (t / dur).clamp(0., 1.);
        if x < 1. {
            self.mo.want.set(true);
        }
        expo(x)
    }
    fn act(&self, a: ZonesAction) -> Act {
        let bus = self.a.clone();
        Rc::new(move |_, _| bus.emit(&a))
    }
}

// ---------------------------------------------------------------------------------------------
// Inks
// ---------------------------------------------------------------------------------------------

fn danger(p: &Pal) -> Hsla {
    hex(if p.dark { 0xff8f7e } else { 0xc4412f })
}

fn info(p: &Pal) -> Hsla {
    hex(if p.dark { 0x82b4ff } else { 0x2f6fdb })
}

fn tone_of(t: ZoneSignalToneKind, p: &Pal) -> Hsla {
    match t {
        ZoneSignalToneKind::Exact => p.good,
        ZoneSignalToneKind::Adapted => info(p),
        ZoneSignalToneKind::Enhanced => p.warn,
        ZoneSignalToneKind::Fault => danger(p),
        ZoneSignalToneKind::Idle => p.mute,
    }
}

/// The inks of a lit room: its cover's deep field with the light ink printed on top.
fn lit(r: &Pal) -> Pal {
    let (page, ink) = (r.hero, r.hero_ink);
    Pal {
        dark: true,
        page,
        ink,
        mute: mix(ink, page, 0.36),
        soft: mix(ink, page, 0.18),
        hair: ink.opacity(0.14),
        field: mix(page, ink, 0.09),
        lift: mix(page, ink, 0.14),
        accent: r.glow,
        on: on_color(r.glow),
        wash: r.glow.opacity(0.18),
        paper: mix(page, r.glow, 0.1),
        solid: mix(page, r.glow, 0.2),
        hero: r.hero,
        hero_ink: r.hero_ink,
        glow: r.glow,
        good: hex(0x62d3a2),
        warn: hex(0xf1b55f),
    }
}

/// Two palettes printed over each other, so a room re-inks smoothly when music arrives.
fn blend(a: &Pal, b: &Pal, k: f32) -> Pal {
    if k <= 0.001 {
        return *a;
    }
    if k >= 0.999 {
        return *b;
    }
    let m = |x: Hsla, y: Hsla| mix(x, y, k);
    Pal {
        dark: if k > 0.5 { b.dark } else { a.dark },
        page: m(a.page, b.page),
        ink: m(a.ink, b.ink),
        mute: m(a.mute, b.mute),
        soft: m(a.soft, b.soft),
        hair: m(a.hair, b.hair),
        field: m(a.field, b.field),
        lift: m(a.lift, b.lift),
        accent: m(a.accent, b.accent),
        on: m(a.on, b.on),
        wash: m(a.wash, b.wash),
        paper: m(a.paper, b.paper),
        solid: m(a.solid, b.solid),
        hero: m(a.hero, b.hero),
        hero_ink: m(a.hero_ink, b.hero_ink),
        glow: m(a.glow, b.glow),
        good: m(a.good, b.good),
        warn: m(a.warn, b.warn),
    }
}

fn cover_tone(url: Option<&str>, w: &mut Window, cx: &mut App) -> Option<u32> {
    url.filter(|s| !s.is_empty())
        .and_then(|s| twilight_ui::cover_sampling::cover_average_accent(s, w, cx))
}

fn lift_shadow(dark: bool, k: f32) -> Vec<BoxShadow> {
    if k <= 0.01 {
        return Vec::new();
    }
    vec![
        BoxShadow {
            color: gpui::black().opacity((if dark { 0.42 } else { 0.11 }) * k),
            offset: point(px(0.), px(20.)),
            blur_radius: px(46.),
            spread_radius: px(-6.),
            inset: false,
        },
        BoxShadow {
            color: gpui::black().opacity((if dark { 0.22 } else { 0.05 }) * k),
            offset: point(px(0.), px(2.)),
            blur_radius: px(6.),
            spread_radius: px(0.),
            inset: false,
        },
    ]
}

fn cover_shadow(k: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: gpui::black().opacity(0.3 * k.clamp(0., 1.)),
        offset: point(px(0.), px(14.)),
        blur_radius: px(30.),
        spread_radius: px(-4.),
        inset: false,
    }]
}

// ---------------------------------------------------------------------------------------------
// Small parts
// ---------------------------------------------------------------------------------------------

/// The first child of every pressable block: it spans the block, so the audit rect the kit
/// records from the children is the whole target.
fn fill() -> Div {
    div().absolute().inset_0()
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Solid,
    Soft,
    Ghost,
    Danger,
}

/// Leading marks for the page buttons. Each one acts out its verb on hover.
#[derive(Clone, Copy, PartialEq)]
enum Lead {
    Plus,
    Link,
    Unlink,
    Hand,
    Plug,
    Cross,
    Copy,
    Eye(bool),
}

fn lead_mark(kind: Lead, color: Hsla, hv: f32) -> AnyElement {
    let s = 14.;
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let c = s / 2.;
            let cross = |w: &mut Window, a: f32| {
                let r = s * 0.36;
                for q in [a, a + PI / 2.] {
                    let (dx, dy) = (r * q.cos(), r * q.sin());
                    stroke_line(w, o, &[(c - dx, c - dy), (c + dx, c + dy)], false, 2., color);
                }
            };
            match kind {
                Lead::Plus => cross(w, hv * PI / 2.),
                Lead::Cross => cross(w, PI / 4. + hv * PI / 2.),
                Lead::Link => {
                    let d = s * (0.19 - 0.06 * hv);
                    for sx in [-1., 1.] {
                        stroke_line(w, o, &circle_pts(c + sx * d, c, s * 0.25, 36), true, 1.7, color);
                    }
                }
                Lead::Unlink => {
                    let d = s * (0.17 + 0.07 * hv);
                    stroke_line(w, o, &arc_pts(c - d, c, s * 0.22, 0.7, TAU - 0.7), false, 1.7, color);
                    stroke_line(w, o, &arc_pts(c + d, c, s * 0.22, PI + 0.7, PI + TAU - 0.7), false, 1.7, color);
                }
                Lead::Hand => {
                    let m = 1.6 * hv;
                    let (x0, y0, x1, y1) = (s * 0.22 + m * 0.3, s * 0.78 - m * 0.3, s * 0.76 + m * 0.4, s * 0.24 - m * 0.4);
                    stroke_line(w, o, &[(x0, y0), (x1, y1)], false, 1.9, color);
                    stroke_line(w, o, &[(x1 - s * 0.38, y1), (x1, y1), (x1, y1 + s * 0.38)], false, 1.9, color);
                }
                Lead::Plug => {
                    let g = s * (0.15 - 0.11 * hv);
                    stroke_line(w, o, &[(s * 0.04, c), (c - g, c)], false, 1.8, color);
                    stroke_line(w, o, &[(c + g, c), (s * 0.96, c)], false, 1.8, color);
                    dot(w, o, (c - g - s * 0.06, c), s * 0.15, color);
                    dot(w, o, (c + g + s * 0.06, c), s * 0.15, color);
                }
                Lead::Copy => {
                    let d = 1.4 * hv;
                    let back_sheet = [(s * 0.34, s * 0.12), (s * 0.88, s * 0.12), (s * 0.88, s * 0.66), (s * 0.34, s * 0.66)];
                    let front = [
                        (s * 0.12 - d, s * 0.34 + d),
                        (s * 0.66 - d, s * 0.34 + d),
                        (s * 0.66 - d, s * 0.88 + d),
                        (s * 0.12 - d, s * 0.88 + d),
                    ];
                    stroke_line(w, o, &back_sheet, true, 1.6, color.opacity(0.6));
                    stroke_line(w, o, &front, true, 1.7, color);
                }
                Lead::Eye(open) => {
                    let lid = if open { 0.34 } else { 0.06 + 0.2 * hv };
                    let upper: Pts = (0..=24)
                        .map(|i| {
                            let t = i as f32 / 24.;
                            (s * (0.06 + 0.88 * t), c - s * lid * (t * PI).sin())
                        })
                        .collect();
                    let lower: Pts = upper.iter().rev().map(|(x, y)| (*x, 2. * c - y)).collect();
                    let mut shape = upper.clone();
                    shape.extend(lower);
                    stroke_line(w, o, &shape, true, 1.6, color);
                    if open {
                        dot(w, o, (c, c), s * 0.15, color);
                    } else {
                        stroke_line(w, o, &[(s * 0.12, s * 0.88), (s * 0.88, s * 0.12)], false, 1.6, color);
                    }
                }
            }
        },
    )
    .w(px(s))
    .h(px(s))
    .flex_shrink_0()
    .into_any_element()
}

/// A 40px page button. Its fill deepens on hover and its mark acts out the verb.
#[allow(clippy::too_many_arguments)]
fn button(
    p: &Pal,
    mo: &Mo,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    tone: Tone,
    lead: Option<Lead>,
    enabled: bool,
    act: Act,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: SharedString = id.into();
    let label: SharedString = label.into();
    let (over, hv) = hover(format!("{id}-zn-hover"), mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let (bg, fg) = match tone {
        Tone::Solid => (mix(p.accent, p.ink, 0.12 * hv), p.on),
        Tone::Soft => (mix(p.wash, p.accent, hv), mix(p.accent, p.on, hv)),
        Tone::Ghost => (mix(p.field, p.hover_field(), hv), p.ink),
        Tone::Danger => {
            let d = danger(p);
            (mix(d.opacity(if p.dark { 0.16 } else { 0.1 }), d, hv), mix(d, on_color(d), hv))
        }
    };
    let accent = p.accent;
    let body = div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(40.))
        .pl(px(if lead.is_some() { 15. } else { 18. }))
        .pr(px(18.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .child(fill())
        .when_some(lead, |d, k| d.child(lead_mark(k, fg, hv)))
        .child(hei(13.5, FontWeight::BOLD).whitespace_nowrap().child(label.clone()));
    let el = press(id, label, enabled, body, act)
        .flex_shrink_0()
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over))
        .when(!enabled, |d| d.opacity(0.4));
    posed(el, 1. + 0.03 * hv, 0., 0.)
}

/// A status word with a disc that sends out a ping while the room is live.
fn chip(text: impl Into<SharedString>, tone: Hsla, live: f32, phase: f32, p: &Pal) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .h(px(26.))
        .pl(px(9.))
        .pr(px(11.))
        .rounded_full()
        .flex_shrink_0()
        .bg(tone.opacity(if p.dark { 0.17 } else { 0.12 }))
        .text_color(tone)
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                    if live > 0.01 {
                        let f = (phase * 1.4).rem_euclid(1.);
                        dot(w, o, (6., 6.), 3. + 5. * f, tone.opacity(0.42 * (1. - f) * live));
                    }
                    dot(w, o, (6., 6.), 3., tone);
                },
            )
            .w(px(12.))
            .h(px(12.))
            .flex_shrink_0(),
        )
        .child(hei(12., FontWeight::SEMIBOLD).whitespace_nowrap().child(text.into()))
}

/// Rings of printed dots that leave the cover and fade as they spread. Each ring keeps its own
/// dots from birth, so they drift apart as it grows instead of popping in and out.
fn ripple(color: Hsla, phase: f32, inner: f32, radius: f32, gap: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let (cx0, cy0) = (bw / 2., bh / 2.);
            let reach = (cx0 * cx0 + cy0 * cy0).sqrt();
            if reach <= inner {
                return;
            }
            let frac = phase.rem_euclid(1.);
            let born = phase.floor() as i64;
            let count = ((reach - inner) / gap).ceil() as i64 + 1;
            for k in 0..count {
                let age = frac + k as f32;
                let r = inner + age * gap;
                if r > reach + 3. {
                    break;
                }
                let u = ((r - inner) / (reach - inner)).clamp(0., 1.);
                let alpha = (1. - u).powf(1.4) * age.min(1.);
                if alpha < 0.02 {
                    continue;
                }
                let size = (2.1 - 1.2 * u).max(0.6);
                let spin = ((born - k) as f32 * 2.399_963).rem_euclid(TAU);
                let n = 52usize;
                let mut polys: Vec<Pts> = Vec::with_capacity(n);
                for j in 0..n {
                    let a = spin + j as f32 / n as f32 * TAU;
                    let (x, y) = (cx0 + r * a.cos(), cy0 + r * a.sin());
                    if x < -size || y < -size || x > bw + size || y > bh + size {
                        continue;
                    }
                    if !clear_of_corners(x, y, size, bw, bh, radius) {
                        continue;
                    }
                    polys.push(circle_pts(x, y, size, 8));
                }
                fill_polys(w, o, &polys, color.opacity(alpha));
            }
        },
    )
}

enum Key {
    Prev,
    Next,
    Play(f32),
}

fn skip_mark(color: Hsla, side: f32, forward: bool, hv: f32) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side;
            let f = |x: f32| if forward { x } else { s - x };
            let n = 1.4 * hv;
            fill_polys(
                w,
                o,
                &[vec![(f(s * 0.16 + n), s * 0.2), (f(s * 0.68 + n), s * 0.5), (f(s * 0.16 + n), s * 0.8)]],
                color,
            );
            let (x0, x1) = (f(s * 0.72), f(s * 0.86));
            let (l0, r0) = (x0.min(x1), x0.max(x1));
            fill_polys(w, o, &[vec![(l0, s * 0.2), (r0, s * 0.2), (r0, s * 0.8), (l0, s * 0.8)]], color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
    .into_any_element()
}

/// Play folds into pause: the triangle splits into two quads that square up into bars.
fn play_morph(color: Hsla, side: f32, k: f32) -> AnyElement {
    const PLAY: [[(f32, f32); 4]; 2] = [
        [(0.36, 0.22), (0.58, 0.36), (0.58, 0.64), (0.36, 0.78)],
        [(0.58, 0.36), (0.80, 0.5), (0.80, 0.5), (0.58, 0.64)],
    ];
    const PAUSE: [[(f32, f32); 4]; 2] = [
        [(0.31, 0.24), (0.45, 0.24), (0.45, 0.76), (0.31, 0.76)],
        [(0.55, 0.24), (0.69, 0.24), (0.69, 0.76), (0.55, 0.76)],
    ];
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let t = cubic_io(k);
            let polys: Vec<Pts> = (0..2)
                .map(|q| {
                    (0..4)
                        .map(|v| {
                            let (a, z) = (PLAY[q][v], PAUSE[q][v]);
                            ((a.0 + (z.0 - a.0) * t) * side, (a.1 + (z.1 - a.1) * t) * side)
                        })
                        .collect()
                })
                .collect();
            fill_polys(w, o, &polys, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn deck_button(
    p: &Pal,
    mo: &Mo,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    key: Key,
    enabled: bool,
    act: Act,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: SharedString = id.into();
    let (over, hv) = hover(format!("{id}-zn-hover"), mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let main = matches!(key, Key::Play(_));
    let side = if main { 54. } else { 40. };
    let (bg, fg) = if main {
        (mix(p.accent, p.ink, 0.1 * hv), p.on)
    } else {
        (p.ink.opacity(0.05 + 0.07 * hv), p.ink)
    };
    let mark_el = match key {
        Key::Play(k) => play_morph(fg, 24., k),
        Key::Prev => skip_mark(fg, 15., false, hv),
        Key::Next => skip_mark(fg, 15., true, hv),
    };
    let accent = p.accent;
    let el = press(
        id,
        label,
        enabled,
        div()
            .relative()
            .size(px(side))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(bg)
            .child(fill())
            .child(mark_el),
        act,
    )
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over))
    .when(!enabled, |d| d.opacity(0.36));
    posed(el, 1. + if main { 0.06 } else { 0.08 } * hv, 0., 0.)
}

/// A seek position that keeps running between model updates while the room plays.
fn live_position(key: String, raw: f64, dur: f64, playing: bool, w: &mut Window, cx: &mut App) -> f64 {
    let st = w.use_keyed_state(key, cx, |_, _| (raw, Instant::now(), playing));
    st.update(cx, |s, _| {
        if (s.0 - raw).abs() > 1e-6 || s.2 != playing {
            *s = (raw, Instant::now(), playing);
        }
        if playing {
            let v = raw + s.1.elapsed().as_secs_f64().min(6.);
            if dur > 0. { v.min(dur) } else { v }
        } else {
            raw
        }
    })
}

/// A drag in flight and a released value held until the model catches up.
#[derive(Default)]
struct Scrub {
    draft: Option<f64>,
    hold: Option<(f64, Instant)>,
}

type ScrubCell = Rc<RefCell<Scrub>>;

fn scrub(key: String, w: &mut Window, cx: &mut App) -> ScrubCell {
    w.use_keyed_state(key, cx, |_, _| Rc::new(RefCell::new(Scrub::default())))
        .read(cx)
        .clone()
}

fn scrubbed(s: &ScrubCell, model: f64, near: f64) -> f64 {
    let mut s = s.borrow_mut();
    if let Some(d) = s.draft {
        return d;
    }
    if let Some((v, at)) = s.hold {
        if at.elapsed().as_secs_f32() < 1.6 && (model - v).abs() > near {
            return v;
        }
        s.hold = None;
    }
    model
}

fn scrub_change(s: &ScrubCell, v: f64, committed: bool) {
    let mut s = s.borrow_mut();
    if committed {
        s.draft = None;
        s.hold = Some((v, Instant::now()));
    } else {
        s.draft = Some(v);
    }
}

/// A reveal that starts the first time its block scrolls into view.
struct Seen {
    span: Rc<Cell<Option<(f32, f32)>>>,
    at: Option<Instant>,
}

fn seen(key: &'static str, mo: &Mo, w: &mut Window, cx: &mut App) -> (Option<f32>, AnyElement) {
    let state = w.use_keyed_state(key, cx, |_, _| Seen { span: Rc::new(Cell::new(None)), at: None });
    let (span, at) = {
        let s = state.read(cx);
        (s.span.clone(), s.at)
    };
    let t = match at {
        Some(at) => Some(at.elapsed().as_secs_f32()),
        None => match span.get() {
            Some((top, bottom)) if top < mo.vh - 110. && bottom > 0. => {
                state.update(cx, |s, _| s.at = Some(Instant::now()));
                mo.want.set(true);
                Some(0.)
            }
            Some(_) => None,
            None => {
                if mo.on {
                    mo.want.set(true);
                }
                None
            }
        },
    };
    let wake = mo.on && t.is_none();
    let vh = mo.vh;
    let probe = canvas(
        move |b, w, _| {
            let (top, bottom) = (b.origin.y.as_f32(), (b.origin.y + b.size.height).as_f32());
            span.set(Some((top, bottom)));
            if wake && top < vh - 110. && bottom > 0. {
                w.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element();
    (t, probe)
}

/// A section heading in the home print: a key mark that pops, a title and a quiet aside.
fn heading(p: &Pal, kind: usize, title: &str, aside: Option<String>, beat: &Beat, actions: Vec<AnyElement>) -> AnyElement {
    let left = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_w_0()
        .child(posed(glyph(kind, p.accent, 14.), back(beat.lin(0., 0.7)).max(0.01), 0., 0.))
        .child(
            hei(twilight_ui::nova::title(22.), FontWeight::BOLD)
                .line_height(px(twilight_ui::nova::text(twilight_ui::nova::title(30.))))
                .text_color(p.ink)
                .whitespace_nowrap()
                .child(title.to_owned()),
        )
        .when_some(aside, |d, a| {
            d.child(
                hei(13., FontWeight::MEDIUM)
                    .line_height(px(18.))
                    .mt(px(4.))
                    .text_color(p.mute)
                    .truncate()
                    .min_w_0()
                    .child(a),
            )
        });
    let k = beat.out(0., 0.9);
    div()
        .flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(14.))
        .w_full()
        .child(rise(left, k, 14.))
        .when(!actions.is_empty(), |d| {
            d.child(rise(
                div().flex().items_center().flex_wrap().gap(px(10.)).children(actions),
                beat.out(0.12, 0.9),
                14.,
            ))
        })
        .into_any_element()
}

/// A flat raised sheet for one part of the detail.
fn panel(p: &Pal) -> Div {
    div()
        .relative()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(20.))
        .p(px(24.))
        .rounded(twilight_ui::nova::rad(28.))
        .bg(p.lift)
}

/// A panel's head: a small key mark, a title, a one-line purpose and an optional state at its end.
fn panel_head(p: &Pal, kind: usize, title: &str, sub: impl Into<SharedString>, right: Option<AnyElement>) -> Div {
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(14.))
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(mark(kind, p.accent, 10.))
                        .child(hei(17., FontWeight::BOLD).text_color(p.ink).whitespace_nowrap().child(title.to_owned())),
                )
                .child(hei(12.5, FontWeight::NORMAL).text_color(p.mute).child(sub.into())),
        )
        .when_some(right, |d, r| d.child(div().flex_shrink_0().child(r)))
}

// ---------------------------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------------------------

pub(super) fn page(view: ZonesPageView, w: &mut Window, cx: &mut App) -> AnyElement {
    let m = &view.model;
    let viewport = w.viewport_size().width.as_f32();
    let observed = w.use_keyed_state("zones-page-width", cx, |_, _| viewport);
    let inset = twilight_ui::nova::margin((viewport * 0.034).clamp(22., 48.));
    let available = (*observed.read(cx) - inset * 2.).min(twilight_ui::nova::column(1320.)).max(200.);
    // The look's cover scale widens each room, so the same width holds fewer of them.
    let tile = twilight_ui::nova::tile;
    let columns = if available >= tile(1140.) {
        4.
    } else if available >= tile(820.) {
        3.
    } else if available >= tile(560.) {
        2.
    } else {
        1.
    };
    let slot = (available - 18. * (columns - 1.)) / columns;
    let locale = ActiveLocaleState::current(cx);
    let mo = Mo::entrance("zones-nova-motion", animation_enabled(w, cx), w, cx);
    let beat = mo.beat(Some(mo.enter));

    let selected_group = m
        .selected_group_id
        .as_deref()
        .and_then(|gid| m.sync_groups.iter().find(|g| g.id == gid));
    let selected_zone = if selected_group.is_some() {
        None
    } else {
        m.selected_zone_id
            .as_deref()
            .and_then(|sid| m.zones.iter().find(|z| z.id == sid))
            .or_else(|| m.zones.first())
    };
    let tone_url = selected_group
        .and_then(|g| g.cover_url.clone())
        .or_else(|| selected_zone.and_then(|z| z.cover_url.clone()));
    let tone = cover_tone(tone_url.as_deref(), w, cx);
    let p = Pal::keyed("zones-nova-shade", tone, &mo, w, cx);
    let nz = Nz { m, a: &view.actions, locale, p, mo: mo.clone(), cw: available };

    let ungrouped = m.zones.iter().filter(|z| z.group_id.is_none()).count();
    let remaining = ZONE_MAX_LIMIT.saturating_sub(m.zones.len());

    let header = header(&nz, &beat, ungrouped, remaining, w, cx);

    // The wall of rooms.
    let stage_h = ((slot - 36.) * 0.64).min(tile(236.)).max(150.);
    let mut wall = div().flex().flex_wrap().items_stretch().gap(px(18.)).w_full();
    let mut order = 0;
    for (i, z) in m.zones.iter().enumerate().filter(|(_, z)| z.group_id.is_none()) {
        let is_sel = selected_zone.is_some_and(|s| s.id == z.id);
        wall = wall.child(room(&nz, i, order, z, is_sel, slot, stage_h, &beat, w, cx));
        order += 1;
    }
    if remaining > 0 {
        wall = wall.child(add_room(&nz, slot, remaining, order, &beat, w, cx));
        order += 1;
    }
    for (gi, g) in m.sync_groups.iter().enumerate() {
        let n = g.members.len() as f32;
        let width = (slot * n + 18. * (n - 1.).max(0.)).min(available);
        let is_sel = selected_group.is_some_and(|s| s.id == g.id);
        wall = wall.child(group_room(&nz, gi, order, g, is_sel, width, &beat, w, cx));
        order += 1;
    }

    // The selected room opens below the wall; its entrance replays when the choice changes.
    let focus_key = selected_group
        .map(|g| format!("g:{}", g.id))
        .or_else(|| selected_zone.map(|z| format!("z:{}", z.id)))
        .unwrap_or_default();
    let since_pick = run("zones-nova-focus", signature(&focus_key), w, cx);
    let (seen_t, detail_probe) = seen("zones-nova-seen-detail", &mo, w, cx);
    let detail_beat = mo.beat(seen_t.map(|t| t.min(since_pick)));
    let detail_el = if let Some(g) = selected_group {
        Some(detail::group(&nz, g, &detail_beat, w, cx))
    } else {
        selected_zone.map(|z| detail::zone(&nz, z, &detail_beat, w, cx))
    };

    let (links_t, links_probe) = seen("zones-nova-seen-links", &mo, w, cx);
    let links_el = links::section(&nz, &mo.beat(links_t), w, cx);

    let scroll = w
        .use_keyed_state("zones-page-scroll-handle", cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();
    let space = twilight_ui::nova::space;
    let column = div()
        .w_full()
        .max_w(px(twilight_ui::nova::column(1320.)))
        .mx_auto()
        .flex()
        .flex_col()
        .child(header)
        .when_some(m.error.clone(), |d, e| d.child(div().mt(px(space(22.))).child(caution(e, &p))))
        .when_some(m.notice.clone(), |d, n| {
            d.child(
                div()
                    .mt(px(space(14.)))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(11.))
                    .rounded(twilight_ui::nova::rad(18.))
                    .bg(p.wash)
                    .child(glyph(0, p.accent, 8.))
                    .child(note(n, p.ink).flex_1().min_w_0()),
            )
        })
        .child(div().mt(px(space(28.))).child(wall))
        .when_some(detail_el, |d, e| {
            d.child(div().relative().mt(px(space(68.))).child(detail_probe).child(e))
        })
        .child(div().relative().mt(px(space(84.))).child(links_probe).child(links_el));

    let el = div()
        .relative()
        .size_full()
        .on_children_prepainted(move |bounds, w, cx| {
            if let Some(b) = bounds.first() {
                let width = b.size.width.as_f32();
                if (*observed.read(cx) - width).abs() > 0.5 {
                    observed.update(cx, |v, _| *v = width);
                    w.refresh();
                }
            }
        })
        .child(
            div()
                .id("zones-page-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .px(px(inset))
                .pt(px(view.caption_padding))
                .pb(px(132.))
                .child(column),
        )
        .child(
            div()
                .absolute()
                .top(px(8.))
                .bottom(px(8.))
                .right(px(2.))
                .child(OverlayScrollbar::from_scroll_handle("zones-page-scroll-bar", &scroll).near(true)),
        )
        .into_any_element();
    mo.schedule(w);
    el
}

fn header(nz: &Nz, beat: &Beat, ungrouped: usize, remaining: usize, w: &mut Window, cx: &mut App) -> AnyElement {
    let (m, p) = (nz.m, &nz.p);
    let playing = m.zones.iter().filter(|z| z.playing).count() + m.sync_groups.iter().filter(|g| g.playing).count();
    let mut parts = vec![if nz.en() {
        format!("{} zones", m.zones.len())
    } else {
        format!("{} 个声区", m.zones.len())
    }];
    parts.push(if playing > 0 {
        if nz.en() { format!("{playing} playing") } else { format!("{playing} 处在播") }
    } else {
        nz.t("暂无在播", "Nothing playing").to_owned()
    });
    if !m.sync_groups.is_empty() {
        parts.push(if nz.en() {
            format!("{} sync groups", m.sync_groups.len())
        } else {
            format!("{} 个同步组", m.sync_groups.len())
        });
    }
    let title = div()
        .flex()
        .items_end()
        .flex_wrap()
        .gap_x(px(16.))
        .child(hei(twilight_ui::nova::title(30.), FontWeight::BOLD).line_height(px(twilight_ui::nova::text(twilight_ui::nova::title(40.)))).text_color(p.ink).child(nz.t("声区", "Zones")))
        .child(
            hei(14., FontWeight::MEDIUM)
                .line_height(px(20.))
                .mb(px(6.))
                .text_color(p.mute)
                .child(parts.join(" · ")),
        );
    let compose = button(
        p,
        &nz.mo,
        "zone-compose",
        nz.t("建立同步组", "Create Sync Group"),
        Tone::Ghost,
        Some(Lead::Link),
        m.ready && ungrouped >= 2,
        nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::ComposeGroup)),
        w,
        cx,
    );
    let create = button(
        p,
        &nz.mo,
        "zone-create-white",
        nz.t("新建声区", "New Zone"),
        Tone::Solid,
        Some(Lead::Plus),
        remaining > 0,
        nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::Create)),
        w,
        cx,
    );
    div()
        .flex()
        .items_end()
        .justify_between()
        .flex_wrap()
        .gap(px(16.))
        .w_full()
        .child(rise(title, beat.out(0.05, 0.9), 14.))
        .child(rise(
            div().flex().items_center().gap(px(10.)).child(compose).child(create),
            beat.out(0.16, 0.9),
            14.,
        ))
        .into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Rooms
// ---------------------------------------------------------------------------------------------

/// The rim the selected room wears: a ring that closes in from a little way off the card.
fn selection_rim(k: f32, color: Hsla, radius: f32) -> Option<Div> {
    (k > 0.01).then(|| {
        let off = 3. + 4. * k;
        div()
            .absolute()
            .top(px(-off))
            .left(px(-off))
            .right(px(-off))
            .bottom(px(-off))
            .rounded(px(radius + off))
            .border(px(2.5))
            .border_color(color.opacity(k))
    })
}

#[allow(clippy::too_many_arguments)]
fn room(
    nz: &Nz,
    i: usize,
    order: usize,
    z: &ZoneDeviceCard,
    selected: bool,
    slot: f32,
    stage_h: f32,
    beat: &Beat,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let base = nz.p;
    let mo = &nz.mo;
    let id = z.id.clone();
    let offline = z.id != "local" && !z.connected;
    let empty = z.track_title.is_none();
    let playable = !empty && (z.id == "local" || z.connected);
    let lit_on = !empty && !offline;
    let shade = Pal::keyed(format!("zr-shade-{id}"), cover_tone(z.cover_url.as_deref(), w, cx), mo, w, cx);
    let k = glide(format!("zr-lit-{id}"), if lit_on { 1. } else { 0. }, 0.9, mo, w, cx);
    let rp = blend(&Pal { page: base.lift, ..base }, &lit(&shade), k);
    let amp = glide(format!("zr-amp-{id}"), if z.playing && lit_on { 1. } else { 0. }, 0.9, mo, w, cx);
    let phase = drive(format!("zr-phase-{id}"), 0.55 * amp, mo, w, cx);
    let sel = glide(format!("zr-sel-{id}"), if selected { 1. } else { 0. }, 0.42, mo, w, cx);
    let (over, hv) = hover(format!("zr-hover-{id}"), mo, w, cx);
    let enter = stagger(beat, order);

    let (status, tone, live) = if z.transport_error.is_some() {
        (nz.t("需要处理", "Action Needed"), danger(&rp), 0.)
    } else if offline && z.peer_name.is_some() {
        (nz.t("输出桥离线", "Bridge Offline"), rp.warn, 0.)
    } else if offline {
        (nz.t("待配对", "Unpaired"), rp.mute, 0.)
    } else if empty {
        (nz.t("队列为空", "Queue Empty"), rp.mute, 0.)
    } else if z.playing {
        (nz.t("播放中", "Playing"), rp.accent, amp)
    } else {
        (nz.t("已暂停", "Paused"), rp.mute, 0.)
    };
    let kind_line = z
        .peer_name
        .clone()
        .map(|peer| format!("{} · {peer}", nz.t("输出桥", "Bridge")))
        .unwrap_or_else(|| z.kind.label_for(nz.locale).into());
    let head = div()
        .flex()
        .items_start()
        .gap(px(10.))
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(hei(17., FontWeight::BOLD).text_color(rp.ink).truncate().child(z.name.clone()))
                .child(hei(12., FontWeight::MEDIUM).text_color(rp.mute).truncate().child(kind_line)),
        )
        .child(chip(status, tone, live, phase, &rp));

    // Stage: the cover and its rings, or what the room still needs.
    let cs = (stage_h * 0.62).min((slot - 36.) * 0.5).max(64.);
    let mut stage = div()
        .relative()
        .w_full()
        .h(px(stage_h))
        .flex_shrink_0()
        .rounded(twilight_ui::nova::rad(22.))
        .overflow_hidden()
        .bg(rp.field);
    if offline {
        let title = z
            .peer_name
            .as_ref()
            .map(|peer| if nz.en() { format!("\"{peer}\" is not responding") } else { format!("「{peer}」没有响应") })
            .unwrap_or_else(|| nz.t("还没有声音出口", "No audio output yet").into());
        let sub = if z.peer_name.is_some() {
            nz.t("不会改用本机输出", "Will not fall back to local speakers")
        } else {
            nz.t("连接另一台电脑的输出桥后即可播放", "Connect an output bridge on another PC to play")
        };
        let label = if z.peer_name.is_some() { nz.t("重新连接", "Reconnect") } else { nz.t("连接输出桥", "Connect Bridge") };
        let act = nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::Connect(id.clone())));
        stage = stage
            .child(ripple(rp.mute.opacity(0.3), 0.45, 40., 22., 15.).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .px(px(18.))
                    .child(bang(rp.warn, rp.page, 30., enter))
                    .child(div().mt(px(4.)).child(hei(14., FontWeight::SEMIBOLD).text_center().text_color(rp.ink).child(title)))
                    .child(hei(12., FontWeight::NORMAL).text_center().text_color(rp.mute).child(sub))
                    .child(div().mt(px(8.)).child(pill(
                        format!("zone-card-connect-{i}"),
                        label,
                        Pill::Soft,
                        true,
                        act,
                        &rp,
                        mo,
                        w,
                        cx,
                    ))),
            );
    } else if empty {
        let spin = drive(format!("zr-idle-{id}"), 1.4 * hv, mo, w, cx);
        let pick = zone_pick_request(w, cx);
        let (bus, zid) = (nz.a.clone(), id.clone());
        let act: Act = Rc::new(move |w: &mut Window, _: &mut App| {
            *pick.borrow_mut() = Some(zid.clone());
            bus.emit(&ZonesAction::SelectZone(zid.clone()));
            bus.emit(&ZonesAction::OpenQueueLoader(zid.clone()));
            w.refresh();
        });
        let ink = mix(rp.mute, rp.accent, hv);
        stage = stage
            .child(ripple(rp.mute.opacity(0.22), 0.35, 46., 22., 15.).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(14.))
                    .child(
                        div()
                            .relative()
                            .size(px(60.))
                            .rounded_full()
                            .bg(rp.field)
                            .child(hollow(ink, 60., spin, 1.6))
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(mark(4, ink, 17.)),
                            ),
                    )
                    .child(pill(
                        format!("zone-card-music-{i}"),
                        nz.t("选择音乐", "Choose Music"),
                        Pill::Soft,
                        true,
                        act,
                        &rp,
                        mo,
                        w,
                        cx,
                    )),
            );
    } else {
        let breathe = 1. + 0.02 * amp * (0.5 - 0.5 * (phase * TAU).cos());
        let cover = div()
            .size(px(cs))
            .rounded(twilight_ui::nova::rad(18.))
            .shadow(cover_shadow(0.55 + 0.45 * k))
            .child(CoverImg::new(z.cover_url.clone(), px(cs), px(18.)).fallback_slot(ThemeIconSlot::PlaybackQueue));
        stage = stage
            .child(ripple(rp.accent.opacity((0.3 + 0.34 * amp) * k), phase, cs * 0.5 + 12., 22., 15.).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(k.max(0.05))
                    .child(posed(cover, breathe + 0.03 * hv, 0., 0.)),
            );
    }

    // Track and transport.
    let title = z.track_title.clone().unwrap_or_else(|| nz.t("尚未载入音乐", "No music loaded").into());
    let artist = z.track_artist.clone().unwrap_or_else(|| {
        if z.kind == ZoneKind::Local {
            z.name.clone()
        } else {
            nz.t("此声区有自己的队列，与其他声区互不影响", "This zone has its own independent queue").into()
        }
    });
    let info = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .child(hei(17., FontWeight::BOLD).text_color(rp.ink).truncate().child(title))
        .child(hei(12.5, FontWeight::MEDIUM).text_color(rp.mute).truncate().child(artist))
        .when_some(z.transport_error.clone(), |d, e| {
            d.child(hei(12., FontWeight::MEDIUM).mt(px(4.)).text_color(danger(&rp)).child(e))
        });

    let (raw, dur) = z.transport_clock.unwrap_or((0., 0.));
    let pos = live_position(format!("zr-clock-{id}"), raw, dur, z.playing, w, cx);
    let sc = scrub(format!("zr-scrub-{id}"), w, cx);
    let shown = scrubbed(&sc, pos, 1.5);
    let seek = {
        let (sc, bus, zid) = (sc.clone(), nz.a.clone(), id.clone());
        slider(
            format!("zr-seek-{id}"),
            format!("zone-seek-{i}"),
            shown,
            (0., dur.max(1.), 0.1),
            0.,
            !playable || dur <= 0.,
            &rp,
            mo,
            w,
            cx,
            move |v, committed, w, _| {
                scrub_change(&sc, v, committed);
                if committed {
                    bus.emit(&ZonesAction::SeekZone { zone_id: zid.clone(), position: v });
                }
                w.refresh();
            },
        )
    };
    let times = div()
        .flex()
        .justify_between()
        .text_color(rp.mute)
        .child(figure(11.5, FontWeight::MEDIUM).child(if shown > 0. { format_duration_mmss(shown) } else { "0:00".into() }))
        .child(figure(11.5, FontWeight::MEDIUM).child(if dur > 0. { format_duration_mmss(dur) } else { "--:--".into() }));

    let pp_k = glide(format!("zr-pp-{id}"), if z.playing { 1. } else { 0. }, 0.32, mo, w, cx);
    let transport = div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(14.))
        .child(deck_button(
            &rp,
            mo,
            format!("zone-prev-{i}"),
            nz.t("上一首", "Previous"),
            Key::Prev,
            playable,
            nz.act(ZonesAction::ZonePrevious(id.clone())),
            w,
            cx,
        ))
        .child(deck_button(
            &rp,
            mo,
            format!("zone-pp-{i}"),
            if z.playing { nz.t("暂停", "Pause") } else { nz.t("播放", "Play") },
            Key::Play(pp_k),
            playable,
            nz.act(ZonesAction::ToggleZonePlayPause(id.clone())),
            w,
            cx,
        ))
        .child(deck_button(
            &rp,
            mo,
            format!("zone-next-{i}"),
            nz.t("下一首", "Next"),
            Key::Next,
            playable,
            nz.act(ZonesAction::ZoneNext(id.clone())),
            w,
            cx,
        ));

    let vd = scrub(format!("zr-vold-{id}"), w, cx);
    let vol = scrubbed(&vd, (f64::from(z.volume) * 100.).round(), 0.5);
    let volume = {
        let (vd, bus, zid) = (vd.clone(), nz.a.clone(), id.clone());
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .w_full()
            .child(speaker(rp.mute, 18., if vol <= 0. { 0 } else if vol < 34. { 1 } else if vol < 67. { 2 } else { 3 }, amp))
            .child(div().flex_1().min_w_0().child(slider(
                format!("zr-vol-{id}"),
                format!("zone-vol-{i}"),
                vol,
                (0., 100., 1.),
                0.,
                false,
                &rp,
                mo,
                w,
                cx,
                move |v, committed, w, _| {
                    scrub_change(&vd, v, committed);
                    bus.emit(&ZonesAction::SetZoneVolume { zone_id: zid.clone(), volume: (v / 100.) as f32 });
                    w.refresh();
                },
            )))
            .child(figure(12.5, FontWeight::SEMIBOLD).w(px(28.)).text_right().text_color(rp.soft).child(format!("{}", vol as i64)))
    };

    let chain_line = if z.track_title.is_some() {
        nz.m.zone_details
            .get(&z.id)
            .and_then(|d| d.signal_path.as_ref())
            .and_then(|p| p.nodes.iter().find(|n| n.id == "source"))
            .map(|n| n.value.clone())
            .unwrap_or_else(|| "—".into())
    } else {
        "—".into()
    };
    let footer = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .pt(px(12.))
        .border_t_1()
        .border_color(rp.hair)
        .child(chain_mark(rp.mute, amp, phase))
        .child(hei(12., FontWeight::MEDIUM).text_color(rp.mute).truncate().min_w_0().child(chain_line));

    let accent = base.accent;
    let body = div()
        .relative()
        .w(px(slot))
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(18.))
        .rounded(twilight_ui::nova::rad(28.))
        .bg(rp.page)
        .shadow(lift_shadow(base.dark, hv.max(0.35 * k)))
        .child(fill())
        .children(selection_rim(sel, accent, 28.))
        .child(head)
        .child(stage)
        .child(info)
        .child(div().flex().flex_col().gap(px(4.)).child(seek).child(times))
        .child(transport)
        .child(volume)
        .child(div().flex_1())
        .child(footer);
    let el = press(format!("zone-card-{i}"), z.name.clone(), true, body, nz.act(ZonesAction::SelectZone(id.clone())))
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over));
    posed(rise(el, enter, 26.), 1. + 0.01 * hv, 0., -3. * hv)
}

/// Two links of a chain whose middle beads run while the signal flows.
fn chain_mark(color: Hsla, amp: f32, phase: f32) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            dot(w, o, (3., 7.), 2.6, color);
            dot(w, o, (19., 7.), 2.6, color);
            for n in 0..3 {
                let t = ((n as f32 + 1.) / 4. + phase * 0.8 * amp).rem_euclid(1.);
                let x = 3. + 16. * t;
                dot(w, o, (x, 7.), 1.1, color.opacity(0.45 + 0.4 * amp * (t * PI).sin()));
            }
        },
    )
    .w(px(22.))
    .h(px(14.))
    .flex_shrink_0()
    .into_any_element()
}

fn add_room(nz: &Nz, slot: f32, remaining: usize, order: usize, beat: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &nz.p;
    let mo = &nz.mo;
    let (over, hv) = hover("zr-add-hover", mo, w, cx);
    let ring_k = glide("zr-add-ring", hv, 0.5, mo, w, cx);
    let label = nz.t("新建声区", "New Zone");
    let ring_ink = mix(p.mute, p.accent, 0.5);
    let orb = div()
        .relative()
        .size(px(76.))
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                    for n in 0..2 {
                        let r = 30. + (8. + 8. * n as f32) * ring_k;
                        let a = (0.42 - 0.18 * n as f32) * ring_k;
                        stroke_line(w, o, &circle_pts(38., 38., r, 72), true, 1.2, ring_ink.opacity(a));
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .size(px(60.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(mix(p.wash, p.accent, hv))
                .child(posed(lead_mark(Lead::Plus, mix(p.accent, p.on, hv), hv), 1.5, 0., 0.)),
        );
    let body = div()
        .relative()
        .w(px(slot))
        .min_h(px(320.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(14.))
        .p(px(26.))
        .rounded(twilight_ui::nova::rad(28.))
        .bg(mix(p.field, p.hover_field(), 0.6 * hv))
        .border(px(1.5))
        .border_dashed()
        .border_color(mix(p.hair, p.accent.opacity(0.6), hv))
        .child(fill())
        .child(orb)
        .child(hei(16., FontWeight::BOLD).mt(px(4.)).text_color(p.ink).child(label))
        .child(hei(12.5, FontWeight::NORMAL).text_center().text_color(p.mute).child(if nz.en() {
            format!("{remaining} more available; each zone connects to an output bridge")
        } else {
            format!("还可新建 {remaining} 个，每个声区连接一个输出桥")
        }));
    let accent = p.accent;
    let el = press(
        "zone-add-dashed-card",
        label,
        true,
        body,
        nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::Create)),
    )
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over));
    rise(el, stagger(beat, order), 26.)
}

// ---------------------------------------------------------------------------------------------
// Sync group rooms
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn group_room(
    nz: &Nz,
    gi: usize,
    order: usize,
    g: &SyncGroupCard,
    selected: bool,
    width: f32,
    beat: &Beat,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let base = nz.p;
    let mo = &nz.mo;
    let gid = g.id.clone();
    let n = g.members.len().max(1);
    let playable = g.track_title.is_some() && g.members.iter().all(|m| m.connected && m.adaptive_supported);
    let lit_on = g.track_title.is_some();
    let shade = Pal::keyed(format!("zg-shade-{gid}"), cover_tone(g.cover_url.as_deref(), w, cx), mo, w, cx);
    let k = glide(format!("zg-lit-{gid}"), if lit_on { 1. } else { 0. }, 0.9, mo, w, cx);
    let rp = blend(&Pal { page: base.lift, ..base }, &lit(&shade), k);
    let amp = glide(format!("zg-amp-{gid}"), if g.playing && lit_on { 1. } else { 0. }, 0.9, mo, w, cx);
    let phase = drive(format!("zg-phase-{gid}"), 0.55 * amp, mo, w, cx);
    let sel = glide(format!("zg-sel-{gid}"), if selected { 1. } else { 0. }, 0.42, mo, w, cx);
    let (over, hv) = hover(format!("zg-hover-{gid}"), mo, w, cx);
    let enter = stagger(beat, order);
    let inspected = nz
        .m
        .group_details
        .get(&g.id)
        .and_then(|d| d.inspected_member_id.clone())
        .or_else(|| g.members.first().map(|m| m.zone_id.clone()));

    // Member windows: the same cover, rippling in step.
    let gap = 16.;
    let pane_h = ((width - 36. - gap * (n as f32 - 1.)) / n as f32 * 0.62).clamp(96., 200.);
    let mut panes = div().flex().w_full().gap(px(gap));
    for (index, member) in g.members.iter().enumerate() {
        let mid = member.zone_id.clone();
        let is_inspected = inspected.as_deref() == Some(mid.as_str());
        let (pover, phv) = hover(format!("zg-pane-{gid}-{mid}"), mo, w, cx);
        let ins = glide(format!("zg-ins-{gid}-{mid}"), if is_inspected { 1. } else { 0. }, 0.36, mo, w, cx);
        let cs = (pane_h * 0.6).max(48.);
        let mut pane = div()
            .relative()
            .w_full()
            .h(px(pane_h))
            .rounded(twilight_ui::nova::rad(20.))
            .overflow_hidden()
            .bg(rp.field)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(fill());
        if member.connected && g.track_title.is_some() {
            let breathe = 1. + 0.02 * amp * (0.5 - 0.5 * (phase * TAU).cos());
            pane = pane
                .child(ripple(rp.accent.opacity((0.3 + 0.34 * amp) * k), phase, cs * 0.5 + 10., 20., 14.).absolute().inset_0())
                .child(posed(
                    div()
                        .size(px(cs))
                        .rounded(twilight_ui::nova::rad(14.))
                        .shadow(cover_shadow(0.8))
                        .child(CoverImg::new(g.cover_url.clone(), px(cs), px(14.)).fallback_slot(ThemeIconSlot::PlaybackQueue)),
                    breathe + 0.03 * phv,
                    0.,
                    0.,
                ));
        } else if member.connected {
            pane = pane.child(mark(4, rp.mute, 20.));
        } else {
            pane = pane
                .gap(px(8.))
                .child(bang(rp.warn, rp.page, 24., enter))
                .child(hei(12., FontWeight::SEMIBOLD).text_color(rp.ink).child(nz.t("输出桥离线", "Bridge Offline")));
        }
        if ins > 0.01 {
            pane = pane.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(twilight_ui::nova::rad(20.))
                    .border(px(2.5))
                    .border_color(rp.accent.opacity(ins)),
            );
        }
        let accent = rp.accent;
        let pane_el = press(
            format!("grp-window-{gi}-{mid}"),
            member.name.clone(),
            true,
            pane,
            nz.act(ZonesAction::InspectGroupMember { group_id: gid.clone(), member_id: mid.clone() }),
        )
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&pover));
        let mut cell = div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(posed(pane_el, 1. + 0.015 * phv, 0., 0.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(4.))
                    .child(hei(13.5, FontWeight::BOLD).text_color(rp.ink).truncate().child(member.name.clone()))
                    .child(hei(12., FontWeight::NORMAL).text_color(rp.mute).truncate().child(member.output_label.clone()))
                    .when(member.downstream_delay_ms > 0., |d| {
                        d.child(hei(12., FontWeight::NORMAL).text_color(rp.mute).child(if nz.en() {
                            format!("Downstream delay {:.0} ms", member.downstream_delay_ms)
                        } else {
                            format!("下游延迟 {:.0} ms", member.downstream_delay_ms)
                        }))
                    }),
            );
        if index + 1 < g.members.len() {
            cell = cell.child(
                div()
                    .absolute()
                    .top(px(pane_h / 2. - 14.))
                    .right(px(-gap / 2. - 14.))
                    .size(px(28.))
                    .rounded_full()
                    .bg(rp.page)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(link_node(rp.accent, amp, phase)),
            );
        }
        panes = panes.child(cell);
    }

    let phase_tone = match g.phase {
        SyncPhaseKind::Playing => rp.good,
        SyncPhaseKind::Failed => danger(&rp),
        _ => rp.mute,
    };
    let mut chips = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap(px(6.))
        .child(chip(g.phase.label_for(nz.locale), phase_tone, if g.phase == SyncPhaseKind::Playing { amp } else { 0. }, phase, &rp));
    if let Some(ms) = g.skew_ms {
        chips = chips.child(chip(
            if nz.en() { format!("Skew {ms:.2} ms") } else { format!("偏差 {ms:.2} ms") },
            if ms <= g.tolerance_ms { rp.mute } else { rp.warn },
            0.,
            0.,
            &rp,
        ));
    }
    let head = div()
        .flex()
        .items_start()
        .flex_wrap()
        .justify_between()
        .gap(px(10.))
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(hei(18., FontWeight::BOLD).text_color(rp.ink).truncate().child(g.name.clone()))
                .child(hei(12., FontWeight::MEDIUM).text_color(rp.mute).child(if nz.en() {
                    format!("Sync Group · {} zones", g.members.len())
                } else {
                    format!("同步组 · {} 个声区", g.members.len())
                })),
        )
        .child(chips);

    let title = g.track_title.clone().unwrap_or_else(|| nz.t("组队列为空", "Group queue is empty").into());
    let artist = g.track_artist.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| {
        if g.track_title.is_some() {
            nz.t("未知艺术家", "Unknown Artist").into()
        } else {
            nz.t("从曲库为整个同步组载入一份队列", "Load a queue from your library for this sync group").into()
        }
    });
    let info = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(hei(17., FontWeight::BOLD).text_color(rp.ink).truncate().child(title))
        .child(hei(12.5, FontWeight::MEDIUM).text_color(rp.mute).truncate().child(artist));

    let (raw, dur) = g.transport_clock.unwrap_or((0., 0.));
    let pos = live_position(format!("zg-clock-{gid}"), raw, dur, g.playing, w, cx);
    let sc = scrub(format!("zg-scrub-{gid}"), w, cx);
    let shown = scrubbed(&sc, pos, 1.5);
    let seek = {
        let (sc, bus, gid) = (sc.clone(), nz.a.clone(), gid.clone());
        slider(
            format!("zg-seek-{gid}"),
            format!("grp-seek-{gi}"),
            shown,
            (0., dur.max(1.), 0.1),
            0.,
            !playable || dur <= 0.,
            &rp,
            mo,
            w,
            cx,
            move |v, committed, w, _| {
                scrub_change(&sc, v, committed);
                if committed {
                    bus.emit(&ZonesAction::SeekGroup { group_id: gid.clone(), position: v });
                }
                w.refresh();
            },
        )
    };
    let times = div()
        .flex()
        .justify_between()
        .text_color(rp.mute)
        .child(figure(11.5, FontWeight::MEDIUM).child(format_duration_mmss(shown).replace("--:--", "0:00")))
        .child(figure(11.5, FontWeight::MEDIUM).child(if dur > 0. { format_duration_mmss(dur) } else { "--:--".into() }));

    let pp_k = glide(format!("zg-pp-{gid}"), if g.playing { 1. } else { 0. }, 0.32, mo, w, cx);
    let transport = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(deck_button(
            &rp,
            mo,
            format!("grp-prev-{gi}"),
            nz.t("上一首", "Previous"),
            Key::Prev,
            playable,
            nz.act(ZonesAction::GroupPrevious(gid.clone())),
            w,
            cx,
        ))
        .child(deck_button(
            &rp,
            mo,
            format!("grp-pp-{gi}"),
            if g.playing { nz.t("暂停", "Pause") } else { nz.t("播放", "Play") },
            Key::Play(pp_k),
            playable || g.playing,
            nz.act(ZonesAction::ToggleGroupPlayPause(gid.clone())),
            w,
            cx,
        ))
        .child(deck_button(
            &rp,
            mo,
            format!("grp-next-{gi}"),
            nz.t("下一首", "Next"),
            Key::Next,
            playable,
            nz.act(ZonesAction::GroupNext(gid.clone())),
            w,
            cx,
        ));

    let vd = scrub(format!("zg-vold-{gid}"), w, cx);
    let vol = scrubbed(&vd, (f64::from(g.volume) * 100.).round(), 0.5);
    let volume = {
        let (vd, bus, gid) = (vd.clone(), nz.a.clone(), gid.clone());
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_1()
            .min_w(px(160.))
            .child(speaker(rp.mute, 18., if vol <= 0. { 0 } else if vol < 34. { 1 } else if vol < 67. { 2 } else { 3 }, amp))
            .child(div().flex_1().min_w_0().child(slider(
                format!("zg-vol-{gid}"),
                format!("grp-vol-{gi}"),
                vol,
                (0., 100., 1.),
                0.,
                false,
                &rp,
                mo,
                w,
                cx,
                move |v, committed, w, _| {
                    scrub_change(&vd, v, committed);
                    bus.emit(&ZonesAction::SetGroupVolume { group_id: gid.clone(), volume: (v / 100.) as f32 });
                    w.refresh();
                },
            )))
            .child(figure(12.5, FontWeight::SEMIBOLD).w(px(28.)).text_right().text_color(rp.soft).child(format!("{}", vol as i64)))
    };

    let deck = div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .w_full()
        .child(div().flex().items_center().gap(px(16.)).w_full().child(info))
        .child(div().flex().flex_col().gap(px(4.)).child(seek).child(times))
        .child(div().flex().items_center().flex_wrap().gap(px(18.)).w_full().child(transport).child(volume));

    let mut shared = div().flex().flex_col().gap(px(14.)).w_full().child(head).child(deck);
    if let Some(err) = g.error.as_ref() {
        shared = shared.child(hei(12., FontWeight::MEDIUM).text_color(danger(&rp)).child(err.clone()));
    }
    let offline: Vec<_> = g
        .members
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.connected && m.zone_id != "local")
        .collect();
    if !offline.is_empty() {
        let mut row = div().flex().flex_wrap().gap(px(8.));
        for (ix, m) in offline {
            row = row.child(pill(
                format!("grp-reconnect-{gi}-{ix}"),
                &if nz.en() { format!("Reconnect · {}", m.name) } else { format!("重新连接 · {}", m.name) },
                Pill::Soft,
                true,
                nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::Connect(m.zone_id.clone()))),
                &rp,
                mo,
                w,
                cx,
            ));
        }
        shared = shared.child(row);
    }
    shared = shared.child(
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(12.))
            .border_t_1()
            .border_color(rp.hair)
            .child(chain_mark(rp.mute, amp, phase))
            .child(
                hei(12., FontWeight::MEDIUM)
                    .text_color(rp.mute)
                    .truncate()
                    .min_w_0()
                    .child(g.format_line.clone().unwrap_or_else(|| "—".into())),
            ),
    );

    let accent = base.accent;
    let body = div()
        .relative()
        .w(px(width))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(px(18.))
        .p(px(18.))
        .rounded(twilight_ui::nova::rad(28.))
        .bg(rp.page)
        .shadow(lift_shadow(base.dark, hv.max(0.35 * k)))
        .child(fill())
        .children(selection_rim(sel, accent, 28.))
        .child(panes)
        .child(shared);
    let el = press(
        format!("zone-group-card-{gi}"),
        g.name.clone(),
        true,
        body,
        nz.act(ZonesAction::SelectGroup(gid.clone())),
    )
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over));
    posed(rise(el, enter, 26.), 1. + 0.006 * hv, 0., -3. * hv)
}

/// The knot between two member windows: two rings, and a pulse that leaves both together.
fn link_node(color: Hsla, amp: f32, phase: f32) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let f = phase.rem_euclid(1.);
            if amp > 0.01 {
                stroke_line(w, o, &circle_pts(10., 10., 6. + 8. * f, 48), true, 1.2, color.opacity(0.5 * (1. - f) * amp));
            }
            stroke_line(w, o, &circle_pts(7.2, 10., 4.2, 32), true, 1.7, color);
            stroke_line(w, o, &circle_pts(12.8, 10., 4.2, 32), true, 1.7, color);
        },
    )
    .w(px(20.))
    .h(px(20.))
    .flex_shrink_0()
    .into_any_element()
}
