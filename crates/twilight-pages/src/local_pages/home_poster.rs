//! Poster home: the default preset's flat landing page.
//!
//! The first screen is a lobby. Typography sits on paper at the left: a brand line, the
//! greeting with its tracked counterpart and four slanted navigation tiles. A dark plate slides
//! in from the right edge and carries the current track like a poster: the cover with an offset
//! colour block and a hairline frame, a white name plate laid across it, annotated callouts,
//! transport and progress. Below the lobby, numbered sheets hold recent additions, the most
//! played tracks, this month's dot calendar, a staggered album row and the signal path.
//!
//! Type is two faces only: MiSans for every word and a geometric grotesk for every figure.
//! There are no decorative Latin captions; labels are real words in the UI language.
//!
//! Motion is derived from time during render, and frames are only requested while something
//! is actually moving.

use super::super::LocalPagesView;
use super::super::home_shelves_css::{Painted, Pose};
use super::super::types::*;
use super::HomeRenderCtx;
use crate::home_text::TrackedText;
use chrono::{Datelike, NaiveDate};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Canvas, Context, Div, ElementId, Entity, FontFeatures, FontWeight,
    Hsla, MouseButton, ObjectFit, PathBuilder, Rgba, Role, SharedString, Window, canvas, div,
    fill, img, point, px, relative, size,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveThemeState, ThemeIcon, l, resolve_image_source};

const HEI: &str = "MiSans";
/// Space Grotesk under a reserved family name; ships at 500 and 700.
const NUM: &str = "Twilight Poster Grotesk";
const GLYPH: &str = "Phosphor";
const ARROW_UP: &str = "\u{e092}";
const FOLDER_PLUS: &str = "\u{e25e}";
/// Entrance choreography length; entrance frames stop being requested after it.
const ENTER_END: f32 = 2.4;
const HOVER_SECS: f32 = 0.22;

// ---------------------------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------------------------

/// Paper and ink, a dark plate for the stage, a light card for name plates, the theme accent as
/// the one strong colour and a small warm signal colour reserved for tiny marks.
#[derive(Clone, Copy)]
struct Kit {
    dark: bool,
    ink: Hsla,
    paper: Hsla,
    steel: Hsla,
    hair: Hsla,
    tint: Hsla,
    plate: Hsla,
    on_plate: Hsla,
    plate_dim: Hsla,
    plate_hair: Hsla,
    card: Hsla,
    on_card: Hsla,
    card_dim: Hsla,
    accent: Hsla,
    on_accent: Hsla,
    signal: Hsla,
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let a: Rgba = a.into();
    let b: Rgba = b.into();
    let t = t.clamp(0., 1.);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}

fn hex(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

impl Kit {
    fn new(h: &HomeRenderCtx<'_>, theme: &ActiveThemeState) -> Self {
        let accent = Hsla { a: 1., ..h.home_accent };
        let paper = Hsla { a: 1., ..theme.tokens.color("surface.app") };
        let ink = Hsla { a: 1., ..h.home_ink };
        let (plate, on_plate, card) = if h.dark {
            (mix(paper, gpui::white(), 0.075), hex(0xeeeeec), hex(0xf1f1ef))
        } else {
            (hex(0x16171a), hex(0xf3f3f1), hex(0xffffff))
        };
        // The signal colour must stay distinct from the accent: a yellow accent gets cyan.
        let hue = accent.h * 360.;
        let signal =
            if (35. ..80.).contains(&hue) && accent.s > 0.35 { hex(0x3fd5e8) } else { hex(0xffc83d) };
        let on_card = hex(0x16171a);
        Self {
            dark: h.dark,
            ink,
            paper,
            steel: h.home_muted,
            hair: ink.opacity(0.14),
            tint: ink.opacity(0.05),
            plate,
            on_plate,
            plate_dim: on_plate.opacity(0.58),
            plate_hair: on_plate.opacity(0.18),
            card,
            on_card,
            card_dim: on_card.opacity(0.56),
            accent,
            on_accent: gpui::white(),
            signal,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Motion {
    on: bool,
    /// Seconds since this home was entered.
    enter: f32,
    /// Free-running clock for loops (EQ bars).
    clock: f32,
}

fn quart(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(4)
}

impl Motion {
    /// Eased entrance progress of a beat that starts at `delay` and lasts `dur` seconds.
    fn at(&self, delay: f32, dur: f32) -> f32 {
        if self.on { quart((self.enter - delay) / dur) } else { 1. }
    }
}

/// Paint-only translate/scale that keeps the element's layout box.
fn posed(el: impl IntoElement, scale: f32, x: f32, y: f32) -> AnyElement {
    let el = el.into_any_element();
    if (scale - 1.).abs() < 1e-4 && x.abs() < 0.01 && y.abs() < 0.01 {
        return el;
    }
    Painted {
        child: el,
        pose: Rc::new(Cell::new(Pose { scale: scale.max(0.01), x, y })),
    }
    .into_any_element()
}

/// Fade and lift entrance.
fn rise<E: Styled + IntoElement>(el: E, k: f32, dist: f32) -> AnyElement {
    if k >= 1. {
        return el.into_any_element();
    }
    posed(el.opacity(k), 1., 0., dist * (1. - k))
}

/// Fade and slide in from the right.
fn dock<E: Styled + IntoElement>(el: E, k: f32, dist: f32) -> AnyElement {
    if k >= 1. {
        return el.into_any_element();
    }
    posed(el.opacity(k), 1., dist * (1. - k), 0.)
}

/// Left-to-right wipe: the box keeps its width while a clip grows over its content.
fn wipe(el: impl IntoElement, width: f32, height: f32, k: f32) -> AnyElement {
    if k >= 1. {
        return el.into_any_element();
    }
    div()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .child(div().w(px(width * k)).h_full().overflow_hidden().child(el))
        .into_any_element()
}

struct Hover {
    over: bool,
    from: f32,
    to: f32,
    at: Instant,
}

fn hover(key: impl Into<ElementId>, on: bool, w: &mut Window, cx: &mut App) -> (Entity<Hover>, f32) {
    let state = w.use_keyed_state(key, cx, |_, _| Hover {
        over: false,
        from: 0.,
        to: 0.,
        at: Instant::now(),
    });
    let touch = w.last_input_was_touch();
    let (value, moving) = state.update(cx, |s, _| {
        let sample =
            |s: &Hover| s.from + (s.to - s.from) * quart(s.at.elapsed().as_secs_f32() / HOVER_SECS);
        let target = if s.over && !touch { 1. } else { 0. };
        if target != s.to {
            s.from = sample(s);
            s.to = target;
            s.at = Instant::now();
        }
        if !on {
            return (s.to, false);
        }
        let t = s.at.elapsed().as_secs_f32() / HOVER_SECS;
        (sample(s), t < 1. && s.from != s.to)
    });
    if moving {
        w.request_animation_frame();
    }
    (state, value)
}

fn track_hover(state: &Entity<Hover>) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |over, w, cx| {
        state.update(cx, |s, _| s.over = *over);
        w.refresh();
    }
}

// ---------------------------------------------------------------------------------------------
// Flat geometry
// ---------------------------------------------------------------------------------------------

type Pts = Vec<(f32, f32)>;

/// Sutherland–Hodgman clip of a polygon to the `w`×`h` box, so shapes never leak out of the
/// element that paints them.
fn clip(poly: &[(f32, f32)], w: f32, h: f32) -> Pts {
    let mut out: Pts = poly.to_vec();
    for edge in 0..4 {
        let input = std::mem::take(&mut out);
        if input.is_empty() {
            break;
        }
        let inside = |p: (f32, f32)| match edge {
            0 => p.0 >= 0.,
            1 => p.0 <= w,
            2 => p.1 >= 0.,
            _ => p.1 <= h,
        };
        let cross = |a: (f32, f32), b: (f32, f32)| {
            let t = match edge {
                0 => -a.0 / (b.0 - a.0),
                1 => (w - a.0) / (b.0 - a.0),
                2 => -a.1 / (b.1 - a.1),
                _ => (h - a.1) / (b.1 - a.1),
            };
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let n = input.len();
        for i in 0..n {
            let cur = input[i];
            let prev = input[(i + n - 1) % n];
            match (inside(prev), inside(cur)) {
                (true, true) => out.push(cur),
                (true, false) => out.push(cross(prev, cur)),
                (false, true) => {
                    out.push(cross(prev, cur));
                    out.push(cur);
                }
                _ => {}
            }
        }
    }
    out
}

/// Flat polygons in box-local pixels, clipped to the box and painted as one path.
fn shape(color: Hsla, polys: impl FnOnce(f32, f32) -> Vec<Pts> + 'static) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            if color.a <= 0.001 {
                return;
            }
            let (x0, y0) = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let mut pb = PathBuilder::fill();
            let mut any = false;
            for poly in polys(bw, bh) {
                let poly = clip(&poly, bw, bh);
                if poly.len() < 3 {
                    continue;
                }
                let pts: Vec<_> = poly.iter().map(|(x, y)| point(px(x0 + x), px(y0 + y))).collect();
                pb.add_polygon(&pts, true);
                any = true;
            }
            if any && let Ok(path) = pb.build() {
                w.paint_path(path, color);
            }
        },
    )
}

/// Parallelogram leaning right ("/"): the top edge starts `run` to the right of the bottom edge.
fn lean_pts(w: f32, h: f32, run: f32) -> Pts {
    vec![(run, 0.), (w, 0.), (w - run, h), (0., h)]
}

/// Filled slanted panel that sizes to its parent when absolutely inset.
fn lean(color: Hsla, run: f32) -> Canvas<()> {
    shape(color, move |w, h| vec![lean_pts(w, h, run)])
}

/// Stroked slanted outline, inset so the stroke stays inside the box.
fn lean_line(color: Hsla, width: f32, run: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            if color.a <= 0.001 {
                return;
            }
            let i = width / 2.;
            let (x0, y0) = (b.origin.x.as_f32() + i, b.origin.y.as_f32() + i);
            let (bw, bh) = (b.size.width.as_f32() - width, b.size.height.as_f32() - width);
            let r = run * bh / (bh + width).max(1.);
            let pts: Vec<_> =
                lean_pts(bw, bh, r).into_iter().map(|(x, y)| point(px(x0 + x), px(y0 + y))).collect();
            let mut pb = PathBuilder::stroke(px(width));
            pb.add_polygon(&pts, true);
            if let Ok(path) = pb.build() {
                w.paint_path(path, color);
            }
        },
    )
}

/// A straight bar of thickness `t` between two points.
fn segment(a: (f32, f32), b: (f32, f32), t: f32) -> Pts {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let (nx, ny) = (-dy / len * t / 2., dx / len * t / 2.);
    vec![(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)]
}

fn circle_pts(cx: f32, cy: f32, r: f32) -> Pts {
    (0..48)
        .map(|i| {
            let a = i as f32 / 48. * std::f32::consts::TAU;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// ◆
fn diamond(color: Hsla) -> Canvas<()> {
    shape(color, |w, h| vec![vec![(w / 2., 0.), (w, h / 2.), (w / 2., h), (0., h / 2.)]])
}

/// A long thin arrow pointing right: a hairline shaft and a solid head.
fn arrow(color: Hsla) -> Canvas<()> {
    shape(color, |w, h| {
        let head = h * 0.9;
        vec![
            vec![
                (0., h / 2. - 0.75),
                (w - head * 0.5, h / 2. - 0.75),
                (w - head * 0.5, h / 2. + 0.75),
                (0., h / 2. + 0.75),
            ],
            vec![(w - head, 0.), (w, h / 2.), (w - head, h)],
        ]
    })
}

/// Halftone field: a staggered dot grid whose dots grow towards the bottom-right corner.
fn halftone(color: Hsla, step: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            if color.a <= 0.001 {
                return;
            }
            let (x0, y0) = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let max_r = step * 0.42;
            let mut y = step / 2.;
            let mut row = 0;
            while y < bh {
                let mut x = step / 2. + if row % 2 == 1 { step / 2. } else { 0. };
                while x < bw {
                    let t = ((x / bw + y / bh) / 2. - 0.3) / 0.7;
                    let r = max_r * t.clamp(0., 1.);
                    if r >= 0.5 {
                        w.paint_quad(
                            fill(
                                Bounds::new(point(px(x0 + x - r), px(y0 + y - r)), size(px(r * 2.), px(r * 2.))),
                                color,
                            )
                            .corner_radii(px(r)),
                        );
                    }
                    x += step;
                }
                y += step * 0.866;
                row += 1;
            }
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Type & small helpers
// ---------------------------------------------------------------------------------------------

fn heavy(size: f32) -> Div {
    div()
        .font_family(HEI)
        .font_weight(FontWeight::BLACK)
        .text_size(px(size))
        .line_height(px(size * 1.12))
}
fn bold(size: f32) -> Div {
    div()
        .font_family(HEI)
        .font_weight(FontWeight::BOLD)
        .text_size(px(size))
        .line_height(px(size * 1.42))
}
fn medium(size: f32) -> Div {
    div()
        .font_family(HEI)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(size))
        .line_height(px(size * 1.6))
}
/// Figures and format codes; `weight` picks the shipped 500 or 700 face.
fn num(size: f32, weight: f32) -> Div {
    div()
        .font_family(NUM)
        .font_weight(if weight >= 600. { FontWeight::BOLD } else { FontWeight::MEDIUM })
        .text_size(px(size))
        .line_height(px((size * 1.15).round()))
        .whitespace_nowrap()
}
/// Display figures in a 1em line box: digits span 0.15em–0.85em of it.
fn figure(size: f32) -> Div {
    num(size, 700.).line_height(px(size.round()))
}
/// Tabular figures, for values that change in place (clocks, count-ups).
fn tabular(el: Div) -> Div {
    el.font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
}
/// A short letter-spaced word, for brand marks.
fn spaced(id: impl Into<SharedString>, text: impl Into<SharedString>, size: f32, track: f32) -> Div {
    bold(size)
        .line_height(px((size * 1.4).round()))
        .whitespace_nowrap()
        .child(TrackedText::new(id, text).tracking(px(track)))
}
fn glyph(code: &'static str, size: f32) -> Div {
    div()
        .font_family(GLYPH)
        .font_weight(FontWeight::BOLD)
        .text_size(px(size))
        .line_height(px(size))
        .child(code)
}

fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
fn clock_text(sec: f64) -> String {
    let s = sec.max(0.) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}
fn khz(rate: i64) -> String {
    if rate % 1000 == 0 { format!("{}", rate / 1000) } else { format!("{:.1}", rate as f64 / 1000.) }
}
fn hash(s: &str) -> u32 {
    s.bytes().fold(2_166_136_261_u32, |h, b| (h ^ b as u32).wrapping_mul(16_777_619))
}
/// A duration as its figure and unit word: ("38", "分钟"), ("12.5", "小时").
fn duration_parts(minutes: f64, en: bool) -> (String, &'static str) {
    if minutes < 60. {
        let m = minutes.round().max(0.) as u64;
        (m.to_string(), if en { "min" } else { "分钟" })
    } else {
        let h = minutes / 60.;
        let v = if h >= 100. { format!("{}", h.round() as u64) } else { format!("{h:.1}") };
        (v, if en { "hours" } else { "小时" })
    }
}
/// "38 分钟" / "12.5 小时" style duration words, for running text.
fn duration_words(minutes: f64, en: bool) -> String {
    let (v, unit) = duration_parts(minutes, en);
    format!("{v} {unit}")
}
/// A duration set as a bold figure followed by a smaller unit word, bottoms aligned.
fn amount(minutes: f64, en: bool, size: f32, color: Hsla, unit_color: Hsla) -> Div {
    let (v, unit) = duration_parts(minutes, en);
    let u = (size * 0.56).round().max(11.);
    div()
        .flex()
        .items_end()
        .gap(px((size * 0.18).round()))
        .child(figure(size).text_color(color).child(v))
        .child(bold(u).line_height(px((u * 1.3).round())).mb(px((size * 0.04).round())).text_color(unit_color).child(unit))
}

/// Animated equaliser bars; frozen at a resting silhouette when not playing.
fn eq_bars(color: Hsla, height: f32, playing: bool, mo: Motion) -> Div {
    let rest = [0.42, 0.86, 0.62, 0.3];
    let mut row = div().flex().items_end().gap(px(2.)).h(px(height));
    for (i, r) in rest.iter().enumerate() {
        let f = i as f32;
        let v = if playing && mo.on {
            (0.55 + 0.3 * (mo.clock * (6.1 + f * 1.9) + f * 1.3).sin()
                + 0.15 * (mo.clock * (11.3 - f * 2.2) + f).sin())
            .clamp(0.12, 1.)
        } else if playing {
            *r
        } else {
            r * 0.55
        };
        row = row.child(div().w(px(3.)).h(px(height * v)).bg(color));
    }
    row
}

/// Generated flat jacket: a block colour, one quiet motif, a short rule and a bold initial.
fn jacket(k: &Kit, title: &str, seed: &str, w: f32, h: f32) -> Div {
    let hs = hash(seed);
    let side = w.min(h);
    let night = hex(0x1c1e23);
    let slot = (hs % 4) as usize;
    let bg = [night, k.accent, hex(0xdcdee3), mix(night, k.accent, 0.5)][slot];
    let fg = [hex(0xf2f2f0), gpui::white(), night, hex(0xf2f2f0)][slot];
    let ch = title
        .chars()
        .find(|c| c.is_alphabetic())
        .or_else(|| title.chars().find(|c| !c.is_whitespace()))
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "♪".into());
    let motif = fg.opacity(0.14);
    let mut el = div().relative().w(px(w)).h(px(h)).flex_shrink_0().overflow_hidden().bg(bg);
    el = match (hs / 4) % 3 {
        0 => el.child(
            shape(motif, |w, h| vec![circle_pts(w * 0.8, h * 0.78, w.min(h) * 0.52)])
                .absolute()
                .inset_0(),
        ),
        1 => el.child(
            shape(motif, |w, h| vec![vec![(w * 0.58, 0.), (w * 0.86, 0.), (w * 0.5, h), (w * 0.22, h)]])
                .absolute()
                .inset_0(),
        ),
        _ => el.child(halftone(fg.opacity(0.24), (side * 0.07).max(4.)).absolute().inset_0()),
    };
    // Latin initials use the figure face; anything else falls to the heavy CJK face.
    let latin = ch.is_ascii();
    let glyph_size = (side * if latin { 0.56 } else { 0.42 }).round();
    el.when(side >= 120., |el| {
        el.child(
            div()
                .absolute()
                .left(px(side * 0.08))
                .top(px(side * 0.08))
                .w(px(side * 0.12))
                .h(px((side * 0.018).max(2.).round()))
                .bg(fg.opacity(0.7)),
        )
    })
    .child(
        div()
            .absolute()
            .left(px(side * 0.07))
            .bottom(px(side * if latin { 0.0 } else { 0.06 }))
            .font_family(if latin { NUM } else { HEI })
            .font_weight(if latin { FontWeight::BOLD } else { FontWeight::BLACK })
            .text_size(px(glyph_size))
            .line_height(px(glyph_size))
            .whitespace_nowrap()
            .text_color(fg)
            .child(ch),
    )
}

/// Cover image over its generated jacket (the jacket stays visible if the image fails).
fn cover_art(k: &Kit, title: &str, seed: &str, src: Option<&str>, w: f32, h: f32) -> Div {
    let mut el = jacket(k, title, seed, w, h);
    if let Some(src) = src.filter(|s| !s.trim().is_empty()) {
        el = el.child(
            img(resolve_image_source(src))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover),
        );
    }
    el
}

/// A cover that lifts off an accent block on hover, like a print shifted off its registration.
fn lifted(k: &Kit, cover: Div, side: f32, lift: f32) -> Div {
    div()
        .relative()
        .size(px(side))
        .flex_shrink_0()
        .child(div().absolute().inset_0().bg(k.accent))
        .child(posed(cover, 1., -lift, -lift))
}

/// Slanted play chip laid on a cover corner.
fn play_chip(k: &Kit, playing: bool, shown: f32) -> AnyElement {
    posed(
        div()
            .absolute()
            .right(px(10.))
            .bottom(px(10.))
            .w(px(50.))
            .h(px(30.))
            .opacity(shown)
            .child(lean(k.accent, 9.).absolute().inset_0())
            .child(
                div().absolute().inset_0().flex().items_center().justify_center().child(
                    ThemeIcon::new(if playing { ThemeIconSlot::PlaybackPause } else { ThemeIconSlot::PlaybackPlay })
                        .size(px(14.))
                        .color(k.on_accent),
                ),
            ),
        1.,
        0.,
        8. * (1. - shown),
    )
}

fn record(id: &'static str) -> impl Fn(Vec<gpui::Bounds<gpui::Pixels>>, &mut Window, &mut App) + 'static {
    move |b, _, cx| twilight_ui::audit::record(id.into(), b, cx)
}

fn weekday_name(h: &HomeRenderCtx<'_>) -> &'static str {
    let i = h.now.weekday().num_days_from_sunday() as usize;
    if h.locale.is_en() {
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][i]
    } else {
        ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][i]
    }
}

fn brand(h: &HomeRenderCtx<'_>) -> &'static str {
    l(h.locale, "暮光回响", "Twilight Echo")
}

// ---------------------------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------------------------

impl LocalPagesView {
    /// `bleed` is the distance from the content's right edge to the host's right edge; the
    /// stage plate runs into it so the poster reads as cut by the window.
    pub(super) fn render_poster_home(
        &self,
        h: &HomeRenderCtx<'_>,
        cw: f32,
        bleed: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let k = {
            let theme = ActiveThemeState::for_window(w, cx)
                .unwrap_or_else(|| cx.global::<ActiveThemeState>());
            Kit::new(h, theme)
        };
        let on = self.home_chrome.motion && !cx.reduce_motion() && self.home_visual_frame.is_none();
        let started = *w
            .use_keyed_state("poster-home-entrance", cx, |_, _| Instant::now())
            .read(cx);
        let enter = if on { started.elapsed().as_secs_f32() } else { 100. };
        let clock = self
            .home_visual_frame
            .unwrap_or_else(|| self.home_animation_started.elapsed().as_secs_f32());
        let mo = Motion { on, enter, clock };
        if on && enter < ENTER_END {
            w.request_animation_frame();
        }
        let m = h.m;
        let active = h
            .hero_track
            .is_some_and(|t| m.active_track_id.as_deref() == Some(t.id.as_str()));
        let playing = active && m.playback.is_playing;
        if on && playing {
            w.request_animation_frame();
        }
        let vh = w.viewport_size().height.as_f32();
        let month = month_days(h);

        let mut page = div()
            .w_full()
            .flex()
            .flex_col()
            .font_family(HEI)
            .text_color(k.ink)
            .child(self.lobby(h, &k, mo, cw, bleed, vh, active, playing, &month, w, cx));
        if h.track_count == 0 {
            return page.child(footer(h, &k, mo));
        }

        let mut index = 0;
        let mut next = move || {
            index += 1;
            index
        };
        if let Some(fresh) = self.fresh(h, &k, mo, cw, w, cx) {
            let head = self.sheet_head(
                &k,
                next(),
                l(h.locale, "最近添加", "Recently Added"),
                Some((l(h.locale, "全部歌曲", "All songs"), "allSongs")),
                "fresh",
                mo,
                0.8,
                w,
                cx,
            );
            page = page.child(div().mt(px(96.)).child(head).child(fresh));
        }

        let wide = cw >= 940.;
        let cal_w = if wide { (cw * 0.38).clamp(340., 460.) } else { cw };
        let rank_w = if wide { cw - cal_w - 64. } else { cw };
        let recorded = m.home_shelves.recorded;
        let rank_head = self.sheet_head(
            &k,
            next(),
            if recorded { l(h.locale, "常听", "On Repeat") } else { l(h.locale, "从这里听起", "Start Here") },
            Some((l(h.locale, "听歌统计", "Insights"), "analytics")),
            "rank",
            mo,
            0.9,
            w,
            cx,
        );
        let rank = self.rank(h, &k, mo, w, cx);
        let cal_head = self.sheet_head(
            &k,
            next(),
            l(h.locale, "本月足迹", "This Month"),
            Some((l(h.locale, "最近播放", "Recent"), "recent")),
            "days",
            mo,
            0.95,
            w,
            cx,
        );
        let cal = self.calendar(h, &k, mo, cal_w, &month, w, cx);
        let rank_col = div().w(px(rank_w)).flex_shrink_0().child(rank_head).child(rank);
        let cal_col = div().w(px(cal_w)).flex_shrink_0().child(cal_head).child(cal);
        page = page.child(if wide {
            div().mt(px(112.)).w_full().flex().gap(px(64.)).child(rank_col).child(cal_col)
        } else {
            div().mt(px(112.)).w_full().flex().flex_col().gap(px(96.)).child(rank_col).child(cal_col)
        });

        if let Some(albums) = self.albums(h, &k, mo, cw, w, cx) {
            let head = self.sheet_head(
                &k,
                next(),
                l(h.locale, "专辑", "Albums"),
                Some((l(h.locale, "全部专辑", "All albums"), "albums")),
                "albums",
                mo,
                1.05,
                w,
                cx,
            );
            page = page.child(div().mt(px(112.)).child(head).child(albums));
        }

        if let Some(signal) = &self.home_signal {
            signal.update(cx, |signal, _| {
                signal.content_width = cw;
                signal.flat = true;
            });
            let head = self.sheet_head(
                &k,
                next(),
                l(h.locale, "信号链路", "Signal Path"),
                None,
                "signal",
                mo,
                1.15,
                w,
                cx,
            );
            page = page.child(div().mt(px(112.)).child(head).child(signal.clone()));
        }
        page.child(footer(h, &k, mo))
    }

    // -----------------------------------------------------------------------------------------
    // Lobby
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn lobby(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        cw: f32,
        bleed: f32,
        vh: f32,
        active: bool,
        playing: bool,
        month: &Month,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let en = h.locale.is_en();
        let empty = h.track_count == 0;
        if cw >= 980. {
            let hgt: f32 = (vh - 160.).clamp(480., 720.);
            let lw = (cw * 0.4).clamp(420., 600.);
            let run = (hgt * 0.075).round();
            let slope = 2. * run / hgt;
            // x of the plate's slanted edge at height y, in lobby coordinates.
            let edge = move |y: f32| lw + run - y * slope;
            let g = if en { (lw * 0.12).clamp(44., 64.) } else { (lw * 0.21).clamp(72., 112.) };
            let th: f32 = if hgt >= 560. { 96. } else { 86. };
            let gap = 12.;
            // Approximate copy height: brand row, greeting, accent bar and a two-line sentence.
            let copy_h = 18. + 28. + g * 1.1 + 14. + 4. + 18. + 48.;
            let lower_top = if empty { hgt - 3. * STEP_H } else { hgt - th * 2. - gap };
            let mut el = div()
                .relative()
                .w(px(cw))
                .h(px(hgt))
                .child(ghost(h, k, mo, copy_h, lower_top))
                .child(div().absolute().left_0().top_0().child(lobby_copy(h, k, mo, lw + run - 72., g, month)));
            if empty {
                el = el.child(div().absolute().left_0().bottom_0().child(steps(h, k, mo, edge(hgt) - 56.)));
            } else {
                let trun = th * slope;
                for row in 0..2_usize {
                    let bottom = hgt - (1 - row) as f32 * (th + gap);
                    // Rows step right with the slope so their left edges line up on it too.
                    let shift = (hgt - bottom) * slope;
                    let right = edge(bottom) - 30.;
                    let tw = ((right - shift - 10.) / 2.).floor();
                    for col in 0..2_usize {
                        let i = row * 2 + col;
                        el = el.child(
                            div()
                                .absolute()
                                .left(px(shift + col as f32 * (tw + 10.)))
                                .top(px(bottom - th))
                                .child(self.tile(h, k, mo, i, tw, th, trun, month, w, cx)),
                        );
                    }
                }
            }
            // A hairline set off the plate edge on the paper side.
            let lk = mo.at(0.6, 0.9);
            let (y0, y1) = (hgt - (hgt * 0.44) * lk, hgt);
            let (xa, xb) = (edge(y0) - 16., edge(y1) - 16.);
            el = el.child(
                shape(k.ink.opacity(0.3), move |_, _| vec![segment((xa, y0), (xb, y1), 1.)])
                    .absolute()
                    .inset_0(),
            );
            let px0 = lw - run;
            let stage = self.stage(h, k, mo, cw - px0, hgt, run, bleed, true, active, playing, w, cx);
            return el.child(div().absolute().left(px(px0)).top_0().child(stage)).into_any_element();
        }

        let g = if en { (cw * 0.075).clamp(36., 56.) } else { (cw * 0.15).clamp(64., 100.) };
        let mut col = div().w(px(cw)).flex().flex_col().child(lobby_copy(h, k, mo, cw, g, month));
        let bare = empty || h.hero_track.is_none();
        if !empty {
            let gap = 10.;
            let per = if cw >= 640. { 4 } else { 2 };
            let th = 86.;
            let tw = ((cw - gap * (per - 1) as f32) / per as f32).floor();
            let mut grid = div().mt(px(32.)).w(px(cw)).flex().flex_wrap().gap(px(gap));
            for i in 0..4 {
                grid = grid.child(self.tile(h, k, mo, i, tw, th, 12., month, w, cx));
            }
            col = col.child(grid);
        }
        let hgt = if bare { 380. } else { 520. };
        let run = (hgt * 0.06_f32).round();
        col.child(
            div()
                .mt(px(28.))
                .w(px(cw))
                .h(px(hgt))
                .child(self.stage(h, k, mo, cw, hgt, run, bleed, false, active, playing, w, cx)),
        )
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        i: usize,
        tw: f32,
        th: f32,
        trun: f32,
        month: &Month,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let en = h.locale.is_en();
        let month_minutes = month.secs.iter().sum::<f64>() / 60.;
        let (listen, listen_unit, listen_decimals) = if month_minutes >= 60. {
            (month_minutes / 60., l(h.locale, "小时", "h"), 1)
        } else {
            (month_minutes.round(), l(h.locale, "分钟", "min"), 0)
        };
        let (label, unit, value, decimals, route, icon) = match i {
            0 => (
                l(h.locale, "歌曲", "Songs"),
                if en { "" } else { "首" },
                h.track_count as f64,
                0,
                "allSongs",
                ThemeIconSlot::NavigationSongs,
            ),
            1 => (
                l(h.locale, "专辑", "Albums"),
                if en { "" } else { "张" },
                album_total(h) as f64,
                0,
                "albums",
                ThemeIconSlot::NavigationAlbums,
            ),
            2 => (
                l(h.locale, "艺术家", "Artists"),
                if en { "" } else { "位" },
                artist_total(h) as f64,
                0,
                "artists",
                ThemeIconSlot::NavigationArtists,
            ),
            _ => (
                l(h.locale, "本月聆听", "This month"),
                listen_unit,
                listen,
                listen_decimals,
                "analytics",
                ThemeIconSlot::NavigationAnalytics,
            ),
        };
        let (state, hv) = hover(format!("lobby-hv-tile-{i}"), mo.on, w, cx);
        let (bg, fg, line) = match i {
            0 => (mix(k.accent, k.ink, hv), mix(k.on_accent, k.paper, hv), None),
            3 => (mix(k.plate, k.accent, hv), mix(k.on_plate, k.on_accent, hv), None),
            _ => (k.ink.opacity(hv), mix(k.ink, k.paper, hv), Some(k.ink.opacity(0.32))),
        };
        let count = mo.at(0.45 + i as f32 * 0.08, 1.3);
        let shown = value * count as f64;
        let text = if decimals == 0 { grouped(shown.round() as u64) } else { format!("{shown:.1}") };
        let size = (th * 0.38).clamp(30., 38.);
        let act = self.actions.clone();
        let tile = div()
            .id(SharedString::from(format!("lobby-tile-{route}")))
            .role(Role::Link)
            .aria_label(label)
            .relative()
            .w(px(tw))
            .h(px(th))
            .flex_shrink_0()
            .cursor_pointer()
            .on_hover(track_hover(&state))
            .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::HomeShelfRoute(route)))
            .child(lean(bg, trun).absolute().inset_0())
            .when_some(line, |d, c| d.child(lean_line(c, 1., trun).absolute().inset_0()))
            .child(
                bold(15.)
                    .absolute()
                    .left(px(trun + 14.))
                    .top(px(12.))
                    .line_height(px(20.))
                    .text_color(fg)
                    .child(label),
            )
            .child(
                div()
                    .absolute()
                    .top(px(13.))
                    .right(px(16.))
                    .child(ThemeIcon::new(icon).size(px(18.)).color(fg.opacity(0.88))),
            )
            .child(
                div()
                    .absolute()
                    .left(px(16.))
                    .bottom(px(8.))
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .child(tabular(figure(size)).text_color(fg).child(text))
                    .when(!unit.is_empty(), |d| {
                        d.child(bold(12.).line_height(px(16.)).mb(px(3.)).text_color(fg.opacity(0.75)).child(unit))
                    }),
            )
            .child(
                div()
                    .absolute()
                    .right(px(trun + 14.))
                    .bottom(px(13.))
                    .child(posed(glyph(ARROW_UP, 14.).text_color(fg), 1., 4. * hv, -4. * hv)),
            );
        rise(tile, mo.at(0.35 + i as f32 * 0.07, 0.8), 24.)
    }

    /// The dark plate: slides in from the right and carries the current track, or the empty
    /// state when there is nothing to play.
    #[allow(clippy::too_many_arguments)]
    fn stage(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        pw: f32,
        hgt: f32,
        run: f32,
        bleed: f32,
        wide: bool,
        active: bool,
        playing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let r2 = run * 2.;
        let pk = mo.at(0., 1.1);
        let slab = shape(k.plate, move |w, h| vec![vec![(r2, 0.), (w, 0.), (w, h), (0., h)]])
            .absolute()
            .left_0()
            .top_0()
            .w(px(pw + bleed))
            .h(px(hgt));
        let sk = mo.at(0.5, 0.9);
        let sliver = shape(k.accent, move |_, h| {
            let c = 0.36 * sk;
            vec![vec![(r2 + 16., 0.), (r2 + 20., 0.), (r2 + 20. - r2 * c, h * c), (r2 + 16. - r2 * c, h * c)]]
        })
        .absolute()
        .inset_0();
        let dots = halftone(k.on_plate.opacity(0.085 * mo.at(0.6, 1.0)), 11.)
            .absolute()
            .right(px(-bleed))
            .bottom_0()
            .w(px(320. + bleed))
            .h(px(170.));
        let x0 = r2 + if wide { 56. } else { 40. };
        // Leaves the vertical brand mark a gutter clear of the cover's offset block.
        let right_pad = 54.;
        // The brand set vertically, one character per line, like a spine label.
        let mut mark = div().flex().flex_col().items_center().w(px(14.));
        if h.locale.is_en() {
            mark = mark.child(diamond(k.plate_dim).size(px(7.)));
        } else {
            for (i, c) in brand(h).chars().enumerate() {
                mark = mark.child(
                    bold(12.)
                        .line_height(px(17.))
                        .text_color(if i == 0 { k.on_plate } else { k.plate_dim })
                        .child(c.to_string()),
                );
            }
        }
        mark = mark
            .child(div().mt(px(12.)).w(px(1.)).h(px(56.)).bg(k.plate_hair))
            .child(diamond(k.signal).mt(px(8.)).size(px(7.)));
        let el = div()
            .relative()
            .w(px(pw))
            .h(px(hgt))
            .child(posed(slab, 1., pw * 0.5 * (1. - pk), 0.))
            .child(dots)
            .child(sliver)
            .child(rise(mark.absolute().left(px(pw - right_pad / 2. - 7.)).top(px(44.)), mo.at(0.8, 0.8), 12.));
        let body = match h.hero_track {
            Some(t) if h.track_count > 0 => {
                self.stage_track(h, k, mo, t, pw, hgt, x0, right_pad, active, playing, w, cx)
            }
            _ => self.stage_empty(h, k, mo, pw, hgt, x0, right_pad, h.track_count == 0, w, cx),
        };
        el.child(body).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_track(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        t: &LibraryTrackItem,
        pw: f32,
        hgt: f32,
        x0: f32,
        right_pad: f32,
        active: bool,
        playing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let m = h.m;
        let avail = pw - right_pad - x0;
        let s = (hgt - 200.).min(avail * 0.62).max(160.).floor();
        let (cx0, cy0) = (pw - right_pad - s, 44.);

        let recent = m.recent_tracks.first().is_some_and(|r| r.id == t.id);
        let state_word = if playing {
            l(h.locale, "正在播放", "Now playing")
        } else if active {
            l(h.locale, "已暂停", "Paused")
        } else if recent {
            l(h.locale, "上次播放", "Last played")
        } else {
            l(h.locale, "从这里开始", "Start here")
        };
        let codec = if active && !m.playback.codec.trim().is_empty() {
            m.playback.codec.to_uppercase()
        } else {
            t.format_badge.to_uppercase()
        };
        let rate = active.then_some(m.playback.sample_rate_hz).flatten().or(t.sample_rate_hz);
        let depth = active.then_some(m.playback.bit_depth).flatten().or(t.bit_depth);
        let duration = if active && m.playback.duration_sec > 0. { m.playback.duration_sec } else { t.duration_sec };
        let position = if active { m.playback.position_sec } else { 0. };
        let ratio = if duration > 0. { (position / duration).clamp(0., 1.) as f32 } else { 0. };

        // ---- status tag: a slanted chip, solid while sound is (or was just) coming out
        let (tag_bg, tag_fg, tag_line) = if playing {
            (k.signal, k.on_card, None)
        } else if active {
            (k.accent, k.on_accent, None)
        } else {
            (k.on_plate.opacity(0.), k.on_plate, Some(k.on_plate.opacity(0.4)))
        };
        let status = div()
            .absolute()
            .left(px(x0))
            .top(px(cy0))
            .h(px(32.))
            .pl(px(18.))
            .pr(px(20.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(lean(tag_bg, 8.).absolute().inset_0())
            .when_some(tag_line, |d, c| d.child(lean_line(c, 1., 8.).absolute().inset_0()))
            .child(div().relative().child(eq_bars(tag_fg, 12., playing, mo)))
            .child(bold(13.).relative().line_height(px(18.)).text_color(tag_fg).child(state_word));
        let status_h = 32. + 18.;

        // ---- cover, offset block and frame
        let ck = mo.at(0.25, 1.0);
        let ok = mo.at(0.6, 0.8);
        let off = 16. * ok;
        let frame = div()
            .absolute()
            .left(px(cx0 - 14.))
            .top(px(cy0 - 14.))
            .size(px(s))
            .border_1()
            .border_color(k.on_plate.opacity(0.3 * ok));
        let block = posed(div().absolute().left(px(cx0)).top(px(cy0)).size(px(s)).bg(k.accent), 1., off, off);
        let cover = dock(
            div()
                .absolute()
                .left(px(cx0))
                .top(px(cy0))
                .size(px(s))
                .overflow_hidden()
                .child(cover_art(k, &t.title, &t.id, t.cover_url.as_deref(), s, s))
                .child(
                    shape(k.signal.opacity(ok), |w, _| vec![vec![(w - 22., 0.), (w, 0.), (w, 22.)]])
                        .absolute()
                        .inset_0(),
                ),
            ck,
            70.,
        );

        // ---- callouts tied to the frame
        let mut cells: Vec<(&'static str, String)> = Vec::new();
        if !codec.trim().is_empty() {
            cells.push((
                l(h.locale, "格式", "Format"),
                match depth {
                    Some(b) => format!("{codec} · {b} bit"),
                    None => codec.clone(),
                },
            ));
        }
        if let Some(r) = rate {
            cells.push((l(h.locale, "采样率", "Sample rate"), format!("{} kHz", khz(r))));
        }
        if duration > 0. {
            cells.push((l(h.locale, "时长", "Length"), clock_text(duration)));
        }
        let name_h = 88.;
        let name_y = cy0 + s - 44.;
        let call_y = cy0 + status_h + 4.;
        let row_h = 52.;
        let fit = ((name_y - 12. - call_y) / row_h).floor().max(0.) as usize;
        let line_w = cx0 - 14. - x0;
        let mut el = div()
            .absolute()
            .inset_0()
            .child(self.home_track_marker(&t.id))
            .child(frame)
            .child(block)
            .child(cover)
            .child(rise(status, mo.at(0.3, 0.8), 10.));
        for (i, (label, value)) in cells.into_iter().take(fit).enumerate() {
            let lk = mo.at(0.75 + i as f32 * 0.08, 0.8);
            el = el.child(rise(
                div()
                    .absolute()
                    .left(px(x0))
                    .top(px(call_y + i as f32 * row_h))
                    .w(px(line_w))
                    .flex()
                    .flex_col()
                    .child(medium(11.5).line_height(px(16.)).text_color(k.plate_dim).child(label))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(num(20., 700.).line_height(px(26.)).text_color(k.on_plate).child(value))
                            .child(div().flex_1().h(px(1.)).child(div().h_full().w(relative(lk)).bg(k.plate_hair)))
                            .child(div().size(px(5.)).bg(if i == 0 { k.signal } else { k.on_plate })),
                    ),
                lk,
                8.,
            ));
        }

        // ---- name plate laid across the cover
        let name_w = (cx0 + s * 0.5 - x0).min(pw - right_pad - x0 - 24.);
        let album = t.album.trim();
        let card = div()
            .relative()
            .w(px(name_w))
            .h(px(name_h))
            .bg(k.card)
            .child(div().absolute().left_0().top_0().bottom_0().w(px(6.)).bg(k.accent))
            .child(
                div()
                    .absolute()
                    .left(px(26.))
                    .right(px(22.))
                    .top(px(12.))
                    .flex()
                    .flex_col()
                    .child(
                        medium(11.5)
                            .line_height(px(15.))
                            .text_color(k.card_dim)
                            .truncate()
                            .child(if album.is_empty() { l(h.locale, "单曲", "Single").to_string() } else { album.to_string() }),
                    )
                    .child(heavy(26.).line_height(px(34.)).text_color(k.on_card).truncate().child(t.title.clone()))
                    .child(medium(13.).line_height(px(18.)).text_color(k.card_dim).truncate().child(t.artist.clone())),
            )
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .right_0()
                    .bottom_0()
                    .h(px(3.))
                    .bg(k.on_card.opacity(0.08))
                    .child(div().h_full().w(relative(ratio)).bg(k.accent)),
            );
        el = el.child(
            div().absolute().left(px(x0)).top(px(name_y)).child(wipe(card, name_w, name_h, mo.at(0.55, 0.7))),
        );

        // ---- transport
        let (play_state, play_hv) = hover("stage-hv-play", mo.on, w, cx);
        let play_bg = mix(k.accent, k.on_plate, play_hv);
        let play_fg = mix(k.on_accent, k.on_card, play_hv);
        let play_label = if playing {
            l(h.locale, "暂停", "Pause")
        } else if active {
            l(h.locale, "继续播放", "Resume")
        } else {
            l(h.locale, "播放", "Play")
        };
        let id = t.id.clone();
        let act = self.actions.clone();
        let play = div().on_children_prepainted(record("poster-play")).child(
            div()
                .id("poster-play")
                .role(Role::Button)
                .aria_label(play_label)
                .relative()
                .h(px(46.))
                .pl(px(26.))
                .pr(px(30.))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .on_hover(track_hover(&play_state))
                .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::TogglePlayPauseHero(id.clone())))
                .child(lean(play_bg, 10.).absolute().inset_0())
                .child(
                    div().relative().child(
                        ThemeIcon::new(if playing { ThemeIconSlot::PlaybackPause } else { ThemeIconSlot::PlaybackPlay })
                            .size(px(16.))
                            .color(play_fg),
                    ),
                )
                .child(bold(14.).relative().text_color(play_fg).child(play_label)),
        );
        let (mix_state, mix_hv) = hover("stage-hv-shuffle", mo.on, w, cx);
        let act = self.actions.clone();
        let shuffle = div().on_children_prepainted(record("poster-shuffle")).child(
            div()
                .id("poster-shuffle")
                .role(Role::Button)
                .aria_label(l(h.locale, "随机播放", "Shuffle"))
                .relative()
                .h(px(46.))
                .pl(px(22.))
                .pr(px(26.))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .on_hover(track_hover(&mix_state))
                .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::ShuffleAllTracks))
                .child(lean(k.on_plate.opacity(0.12 * mix_hv), 10.).absolute().inset_0())
                .child(lean_line(mix(k.on_plate.opacity(0.3), k.on_plate, mix_hv), 1., 10.).absolute().inset_0())
                .child(
                    div()
                        .relative()
                        .child(ThemeIcon::new(ThemeIconSlot::LibraryShuffle).size(px(16.)).color(k.on_plate)),
                )
                .child(bold(14.).relative().text_color(k.on_plate).child(l(h.locale, "随机播放", "Shuffle"))),
        );
        let ctrl_y = name_y + name_h + 24.;
        let mut row = div()
            .absolute()
            .left(px(x0))
            .top(px(ctrl_y))
            .w(px(pw - right_pad - x0))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(play)
            .child(shuffle);
        if self.home_bar_yields_transport && active {
            for (key, slot, step, aria) in [
                ("poster-prev", ThemeIconSlot::PlaybackPrevious, -1_isize, l(h.locale, "上一首", "Previous")),
                ("poster-next", ThemeIconSlot::PlaybackNext, 1, l(h.locale, "下一首", "Next")),
            ] {
                let (state, hv) = hover(format!("stage-hv-{key}"), mo.on, w, cx);
                let act = self.actions.clone();
                row = row.child(
                    div()
                        .id(key)
                        .role(Role::Button)
                        .aria_label(aria)
                        .relative()
                        .w(px(52.))
                        .h(px(46.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_hover(track_hover(&state))
                        .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::StepPlayback(step)))
                        .child(lean(k.on_plate.opacity(0.12 * hv), 10.).absolute().inset_0())
                        .child(lean_line(mix(k.on_plate.opacity(0.3), k.on_plate, hv), 1., 10.).absolute().inset_0())
                        .child(div().relative().child(ThemeIcon::new(slot).size(px(16.)).color(k.on_plate))),
                );
            }
        }
        if duration > 0. {
            row = row.child(div().flex_1()).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(tabular(num(14., 700.)).text_color(k.on_plate).child(clock_text(position)))
                    .child(num(14., 500.).text_color(k.plate_dim).child("/"))
                    .child(tabular(num(14., 500.)).text_color(k.plate_dim).child(clock_text(duration))),
            );
        }
        el.child(rise(row, mo.at(0.8, 0.8), 12.))
    }

    /// Empty plate. `import` offers the folder picker (no library yet); otherwise the library
    /// has songs but nothing to feature, so it offers shuffle.
    #[allow(clippy::too_many_arguments)]
    fn stage_empty(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        pw: f32,
        hgt: f32,
        x0: f32,
        right_pad: f32,
        import: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let avail = pw - right_pad - x0;
        let s = (hgt - 88.).min(avail * 0.46).max(120.).floor();
        let (fx, fy) = (pw - right_pad - s, 44.);
        let col_w = (fx - 40. - x0).max(200.);
        let fk = mo.at(0.3, 0.9);
        let slot = dock(
            div()
                .absolute()
                .left(px(fx))
                .top(px(fy))
                .size(px(s))
                .child(div().absolute().inset_0().border_1().border_color(k.on_plate.opacity(0.32)))
                .child(
                    shape(k.on_plate.opacity(0.14), |w, h| vec![segment((0., h), (w, 0.), 1.)])
                        .absolute()
                        .inset_0(),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glyph(FOLDER_PLUS, (s * 0.16).clamp(28., 48.)).text_color(k.on_plate.opacity(0.6))),
                ),
            fk,
            60.,
        );
        let frame = posed(
            div()
                .absolute()
                .left(px(fx))
                .top(px(fy))
                .size(px(s))
                .border_2()
                .border_color(k.accent.opacity(fk)),
            1.,
            14. * fk,
            14. * fk,
        );
        let copy = div()
            .absolute()
            .left(px(x0))
            .top(px(44.))
            .w(px(col_w))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .child(
                        div()
                            .relative()
                            .h(px(32.))
                            .pl(px(18.))
                            .pr(px(20.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(lean_line(k.on_plate.opacity(0.4), 1., 8.).absolute().inset_0())
                            .child(diamond(k.signal).relative().size(px(7.)))
                            .child(bold(13.).relative().line_height(px(18.)).text_color(k.on_plate).child(if import {
                                l(h.locale, "等待导入音乐", "Waiting for music")
                            } else {
                                l(h.locale, "随时开始", "Ready when you are")
                            })),
                    ),
            )
            .child(heavy(30.).mt(px(28.)).text_color(k.on_plate).child(if import {
                l(h.locale, "还没有本地音乐", "No local music yet")
            } else {
                l(h.locale, "随便听听", "Play something")
            }))
            .child(medium(14.).mt(px(6.)).text_color(k.plate_dim).child(if import {
                l(
                    h.locale,
                    "选择一个文件夹，扫描完成后，歌曲、专辑与艺术家都会出现在这里。",
                    "Pick a folder. Once the scan finishes, your songs, albums and artists show up here.",
                )
            } else {
                l(h.locale, "从整个音乐库里随机挑选。", "Shuffle the whole library.")
            }));

        let (state, hv) = hover("stage-hv-empty", mo.on, w, cx);
        let bg = mix(k.accent, k.on_plate, hv);
        let fg = mix(k.on_accent, k.on_card, hv);
        let button = if import {
            let focus = w
                .use_keyed_state("stage-import-focus", cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            let act = h.act_import.clone();
            let label = l(h.locale, "添加音乐文件夹", "Add Music Folder");
            div().on_children_prepainted(record("home-empty-import")).child(
                div()
                    .id("home-empty-import")
                    .role(Role::Button)
                    .aria_label(label)
                    .track_focus(&focus)
                    .tab_stop(true)
                    .relative()
                    .h(px(50.))
                    .pl(px(26.))
                    .pr(px(30.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::OpenImportSettings))
                    .child(lean(bg, 11.).absolute().inset_0())
                    .child(glyph(FOLDER_PLUS, 18.).relative().text_color(fg))
                    .child(bold(15.).relative().text_color(fg).child(label))
                    .child(posed(arrow(fg).w(px(24.)).h(px(8.)), 1., 5. * hv, 0.)),
            )
        } else {
            let act = self.actions.clone();
            let label = l(h.locale, "随机播放", "Shuffle");
            div().on_children_prepainted(record("poster-shuffle")).child(
                div()
                    .id("poster-shuffle")
                    .role(Role::Button)
                    .aria_label(label)
                    .relative()
                    .h(px(50.))
                    .pl(px(26.))
                    .pr(px(30.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::ShuffleAllTracks))
                    .child(lean(bg, 11.).absolute().inset_0())
                    .child(div().relative().child(ThemeIcon::new(ThemeIconSlot::LibraryShuffle).size(px(17.)).color(fg)))
                    .child(bold(15.).relative().text_color(fg).child(label))
                    .child(posed(arrow(fg).w(px(24.)).h(px(8.)), 1., 5. * hv, 0.)),
            )
        };
        // The button sits on the frame's bottom edge so copy, button and frame read as one block,
        // never closer than one gap under the two-line copy and never past the plate's foot.
        let copy_foot = 44. + 32. + 28. + 40. + 6. + 2. * 22.;
        let button_top = (fy + s - 50.).max(copy_foot + 32.).min(hgt - 44. - 50.);
        div()
            .absolute()
            .inset_0()
            .child(frame)
            .child(slot)
            .child(rise(copy, mo.at(0.3, 0.8), 12.))
            .child(rise(
                div().absolute().left(px(x0)).top(px(button_top)).child(button),
                mo.at(0.6, 0.8),
                12.,
            ))
    }

    // -----------------------------------------------------------------------------------------
    // Sheets
    // -----------------------------------------------------------------------------------------

    /// Numbered header: the index in a slanted accent tab, a heavy title, a slanted link and a
    /// hairline rule that draws in.
    #[allow(clippy::too_many_arguments)]
    fn sheet_head(
        &self,
        k: &Kit,
        index: usize,
        title: &'static str,
        link: Option<(&'static str, &'static str)>,
        key: &'static str,
        mo: Motion,
        delay: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kk = mo.at(delay, 0.8);
        let lk = mo.at(delay + 0.1, 1.0);
        let tab = div()
            .relative()
            .w(px(68.))
            .h(px(46.))
            .flex_shrink_0()
            .child(lean(k.accent, 11.).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(figure(26.).text_color(k.on_accent).child(format!("{index:02}"))),
            );
        let mut row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(20.))
            .child(tab)
            .child(heavy(30.).text_color(k.ink).child(title))
            .child(div().flex_1());
        if let Some((label, route)) = link {
            let (state, hv) = hover(format!("sheet-hv-link-{key}"), mo.on, w, cx);
            let act = self.actions.clone();
            let fg = mix(k.ink, k.paper, hv);
            row = row.child(
                div()
                    .id(SharedString::from(format!("sheet-link-{key}")))
                    .role(Role::Link)
                    .aria_label(label)
                    .cursor_pointer()
                    .relative()
                    .h(px(36.))
                    .pl(px(22.))
                    .pr(px(24.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::HomeShelfRoute(route)))
                    .child(lean(k.ink.opacity(hv), 9.).absolute().inset_0())
                    .child(lean_line(k.ink.opacity(0.3 + 0.7 * hv), 1., 9.).absolute().inset_0())
                    .child(bold(13.).relative().text_color(fg).child(label))
                    .child(posed(arrow(fg).w(px(22.)).h(px(7.)), 1., 4. * hv, 0.)),
            );
        }
        let rule = div()
            .relative()
            .mt(px(16.))
            .w_full()
            .h(px(7.))
            .child(div().absolute().left_0().top(px(3.)).h(px(1.)).w(relative(lk)).bg(k.hair))
            .child(div().absolute().left_0().top(px(2.)).h(px(3.)).w(px(57. * lk)).bg(k.ink))
            .child(diamond(k.ink.opacity(0.55 * lk)).absolute().right_0().top_0().size(px(7.)));
        div()
            .w_full()
            .mb(px(32.))
            .child(rise(row, kk, 14.))
            .child(rule)
            .into_any_element()
    }

    fn fresh(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        cw: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let m = h.m;
        let list = if m.added_tracks.is_empty() { &m.tracks } else { &m.added_tracks };
        if list.is_empty() {
            return None;
        }
        let gap = 24.;
        let cols = (((cw + gap) / (184. + gap)).floor() as usize).clamp(3, 7);
        let side = ((cw - gap * (cols as f32 - 1.)) / cols as f32).floor();
        let mut row = div().w_full().flex().gap(px(gap));
        for (i, t) in list.iter().take(cols).enumerate() {
            row = row.child(self.fresh_card(h, k, mo, t, i, side, w, cx));
        }
        Some(row.into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn fresh_card(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        t: &LibraryTrackItem,
        i: usize,
        side: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = h.m;
        let (state, hv) = hover(format!("sheet-hv-fresh-{}", t.id), mo.on, w, cx);
        let active = m.active_track_id.as_deref() == Some(t.id.as_str());
        let playing = active && m.playback.is_playing;
        let mut cover = cover_art(k, &t.title, &t.id, t.cover_url.as_deref(), side, side);
        if active {
            cover = cover.child(
                div()
                    .absolute()
                    .left(px(10.))
                    .bottom(px(10.))
                    .p(px(7.))
                    .bg(k.plate)
                    .child(eq_bars(k.signal, 12., playing, mo)),
            );
        }
        cover = cover.child(play_chip(k, playing, hv.max(if active { 1. } else { 0. })));
        let caption = div()
            .mt(px(16.))
            .w(px(side))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(num(11., 700.).text_color(k.accent).child(format!("{:02}", i + 1)))
                    .child(div().flex_1().h(px(1.)).bg(k.hair))
                    .when(!t.format_badge.trim().is_empty(), |d| {
                        d.child(num(11., 500.).text_color(k.steel).child(t.format_badge.to_uppercase()))
                    }),
            )
            .child(bold(15.).mt(px(6.)).text_color(k.ink).truncate().child(t.title.clone()))
            .child(medium(13.).line_height(px(18.)).text_color(k.steel).truncate().child(t.artist.clone()));
        let act = self.actions.clone();
        let id = t.id.clone();
        let revision = m.home_shelves.library_revision;
        let tile = div()
            .id(SharedString::from(format!("sheet-fresh-{}", t.id)))
            .role(Role::Button)
            .aria_label(format!("{} · {}", t.title, t.artist))
            .relative()
            .w(px(side))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .cursor_pointer()
            .on_hover(track_hover(&state))
            .on_click(move |_, _, _| {
                act.dispatch(&LocalPagesAction::HomeShelfQueue { album: None, track: Some(id.clone()), revision })
            })
            .on_mouse_down(MouseButton::Right, self.actions.track_context_handler(t.id.clone(), None))
            .child(self.home_track_marker(&t.id))
            .child(lifted(k, cover, side, 8. * hv))
            .child(caption);
        rise(tile, mo.at(0.85 + i as f32 * 0.06, 0.8), 28.)
    }

    fn rank(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let data = &h.m.home_shelves;
        let en = h.locale.is_en();
        let rows = data.rank.iter().take(6).collect::<Vec<_>>();
        if let Some(err) = &data.error {
            let (state, hv) = hover("sheet-hv-shelves-retry", mo.on, w, cx);
            let act = self.actions.clone();
            let label = l(h.locale, "重新读取", "Reload");
            let fg = mix(k.on_accent, k.paper, hv);
            let retry = div().on_children_prepainted(record("home-shelves-retry")).child(
                div()
                    .id("home-shelves-retry")
                    .role(Role::Button)
                    .aria_label(label)
                    .relative()
                    .mt(px(22.))
                    .h(px(42.))
                    .pl(px(22.))
                    .pr(px(26.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::RefreshLibrary))
                    .child(lean(mix(k.accent, k.ink, hv), 9.).absolute().inset_0())
                    .child(bold(14.).relative().text_color(fg).child(label))
                    .child(posed(arrow(fg).w(px(22.)).h(px(7.)), 1., 4. * hv, 0.)),
            );
            return rise(
                div()
                    .relative()
                    .w_full()
                    .min_h(px(280.))
                    .p(px(36.))
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(lean(k.tint, 26.).absolute().inset_0())
                    .child(div().w(px(40.)).h(px(4.)).mb(px(16.)).bg(k.accent))
                    .child(bold(20.).text_color(k.ink).child(l(h.locale, "首页资料读取失败", "Home shelves failed to load")))
                    .child(medium(14.).mt(px(4.)).text_color(k.steel).child(err.clone()))
                    .child(div().flex().child(retry)),
                mo.at(1.0, 0.8),
                20.,
            );
        }
        if rows.is_empty() {
            return rise(
                div()
                    .relative()
                    .w_full()
                    .h(px(420.))
                    .p(px(36.))
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(lean(k.tint, 26.).absolute().inset_0())
                    .child(
                        halftone(k.ink.opacity(0.08), 12.)
                            .absolute()
                            .right(px(26.))
                            .top_0()
                            .w(px(260.))
                            .h(px(200.)),
                    )
                    .child(figure(120.).text_color(k.ink.opacity(0.1)).child("00"))
                    .child(div().mt(px(14.)).w(px(40.)).h(px(4.)).mb(px(14.)).bg(k.accent))
                    .child(bold(20.).text_color(k.ink).child(l(h.locale, "还没有播放记录", "Nothing played yet")))
                    .child(medium(14.).text_color(k.steel).child(l(
                        h.locale,
                        "多听几首歌，最常听的歌曲会按时长排在这里。",
                        "Play a few songs — your most played tracks will line up here.",
                    ))),
                mo.at(1.0, 0.8),
                20.,
            );
        }
        let max = rows.iter().map(|r| r.seconds).fold(0_f64, f64::max);
        let recorded = data.recorded;
        let mut list = div().w_full().flex().flex_col();
        for (i, r) in rows.into_iter().enumerate() {
            let (state, hv) = hover(format!("sheet-hv-rank-{i}"), mo.on, w, cx);
            let ratio = if max > 0. { (r.seconds / max) as f32 } else { 0. };
            let bar = mo.at(1.1 + i as f32 * 0.08, 1.0);
            let action = r.track_id.as_ref().map(|id| {
                if r.remote {
                    LocalPagesAction::Analytics(AnalyticsAction::PlayTrack(r.key.clone()))
                } else {
                    LocalPagesAction::HomeShelfQueue {
                        album: None,
                        track: Some(id.clone()),
                        revision: data.library_revision,
                    }
                }
            });
            let plays =
                (r.plays > 0).then(|| if en { format!("{} plays", r.plays) } else { format!("{} 次", r.plays) });
            let minutes = r.seconds / 60.;
            let local_id = r.track_id.clone().filter(|_| !r.remote);
            let base = div()
                .id(SharedString::from(format!("sheet-rank-{i}")))
                .relative()
                .w_full()
                .on_hover(track_hover(&state))
                .when_some(action, |d, a| {
                    let act = self.actions.clone();
                    d.cursor_pointer().on_click(move |_, _, _| act.dispatch(&a))
                })
                .when_some(local_id, |d, id| {
                    d.child(self.home_track_marker(&id))
                        .on_mouse_down(MouseButton::Right, self.actions.track_context_handler(id, None))
                });
            let row = if i == 0 {
                let bg = mix(k.plate, k.accent, hv);
                let fg = mix(k.on_plate, k.on_accent, hv);
                let dim = fg.opacity(0.62);
                base.h(px(116.))
                    .mb(px(8.))
                    .child(lean(bg, 18.).absolute().inset_0())
                    .child(
                        div()
                            .absolute()
                            .left(px(30.))
                            .right(px(38.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .gap(px(18.))
                            .child(figure(60.).w(px(76.)).flex_shrink_0().text_color(fg).child("01"))
                            .child(cover_art(k, &r.title, &r.key, r.cover.as_deref(), 76., 76.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        bold(12.)
                                            .line_height(px(17.))
                                            .text_color(mix(k.signal, fg, hv))
                                            .child(if recorded {
                                                l(h.locale, "听得最多", "Most played")
                                            } else {
                                                l(h.locale, "今日推荐", "Pick of the day")
                                            }),
                                    )
                                    .child(heavy(20.).line_height(px(28.)).text_color(fg).truncate().child(r.title.clone()))
                                    .child(medium(13.).line_height(px(18.)).text_color(dim).truncate().child(r.artist.clone())),
                            )
                            .when(recorded, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_col()
                                        .items_end()
                                        .gap(px(4.))
                                        .child(amount(minutes, en, 26., fg, fg.opacity(0.8)))
                                        .when_some(plays.clone(), |d, n| {
                                            d.child(medium(12.).line_height(px(16.)).text_color(dim).child(n))
                                        }),
                                )
                            }),
                    )
            } else {
                base.h(px(66.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .pl(px(12.))
                    .pr(px(8.))
                    .border_b(px(1.))
                    .border_color(k.hair)
                    .bg(k.ink.opacity(0.04 * hv))
                    .child(div().absolute().left_0().top(px(16.)).bottom(px(16.)).w(px(3. * hv)).bg(k.accent))
                    .child(posed(
                        figure(26.)
                            .w(px(44.))
                            .flex_shrink_0()
                            .text_color(mix(k.steel, k.ink, hv))
                            .child(format!("{:02}", i + 1)),
                        1.,
                        4. * hv,
                        0.,
                    ))
                    .child(cover_art(k, &r.title, &r.key, r.cover.as_deref(), 44., 44.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(bold(15.).line_height(px(20.)).text_color(k.ink).truncate().child(r.title.clone()))
                            .child(
                                medium(12.5).line_height(px(17.)).text_color(k.steel).truncate().child(r.artist.clone()),
                            )
                            .when(recorded, |d| {
                                d.child(
                                    div()
                                        .mt(px(6.))
                                        .w_full()
                                        .h(px(2.))
                                        .bg(k.hair)
                                        .child(div().h_full().w(relative(ratio * bar)).bg(k.accent)),
                                )
                            }),
                    )
                    .when(recorded, |d| {
                        d.child(
                            div()
                                .w(px(92.))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .items_end()
                                .gap(px(2.))
                                .child(amount(minutes, en, 18., k.ink, k.steel))
                                .when_some(plays.clone(), |d, n| {
                                    d.child(medium(11.5).line_height(px(16.)).text_color(k.steel).child(n))
                                }),
                        )
                    })
            };
            list = list.child(rise(row, mo.at(1.0 + i as f32 * 0.07, 0.8), 16.));
        }
        list.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn calendar(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        width: f32,
        month: &Month,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let en = h.locale.is_en();
        let gap = 6.;
        let cell = ((width - gap * 6.) / 7.).floor();
        let cell_h = cell.min(46.);
        let today = h.now.day();
        let max = month.secs.iter().copied().fold(0_f64, f64::max);
        let total_min = month.secs.iter().sum::<f64>() / 60.;
        let active_days = month.secs.iter().filter(|s| **s > 0.).count();
        let hovered = w.use_keyed_state("sheet-day-hover", cx, |_, _| None::<u32>);
        let focus_day = *hovered.read(cx);

        let (minutes, bottom) = match focus_day.and_then(|d| month.secs.get(d as usize - 1).map(|s| (d, *s))) {
            Some((d, s)) => (
                s / 60.,
                if en { format!("{} {d}", month.first.format("%b")) } else { format!("{} 月 {d} 日", month.first.month()) },
            ),
            None => (
                total_min,
                if en {
                    format!("{active_days} of {} days", month.secs.len())
                } else {
                    format!("{} 天里有 {active_days} 天在听", month.secs.len())
                },
            ),
        };
        let top = if minutes > 0. {
            amount(minutes, en, 30., k.ink, k.ink)
        } else {
            bold(18.).line_height(px(30.)).text_color(k.ink).child(l(h.locale, "没有聆听", "No listening"))
        };
        let header = div()
            .flex()
            .items_end()
            .justify_between()
            .pb(px(18.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(10.))
                    .child(figure(80.).text_color(k.ink).child(format!("{:02}", month.first.month())))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .mb(px(11.))
                            .child(
                                bold(16.)
                                    .line_height(px(20.))
                                    .text_color(k.accent)
                                    .child(if en { month.first.format("%b").to_string() } else { "月".to_string() }),
                            )
                            .child(num(12., 500.).text_color(k.steel).child(month.first.year().to_string())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .mb(px(11.))
                    .child(top)
                    .child(medium(12.).line_height(px(18.)).text_color(k.steel).child(bottom)),
            );
        let rule = div()
            .relative()
            .w_full()
            .h(px(3.))
            .mb(px(16.))
            .child(div().absolute().left_0().right_0().top(px(1.)).h(px(1.)).bg(k.hair))
            .child(div().absolute().left_0().top_0().h(px(3.)).w(px(40.)).bg(k.ink));

        let names = if en { ["M", "T", "W", "T", "F", "S", "S"] } else { ["一", "二", "三", "四", "五", "六", "日"] };
        let mut weekdays = div().flex().gap(px(gap)).mb(px(6.));
        for (i, n) in names.into_iter().enumerate() {
            weekdays = weekdays.child(
                medium(11.)
                    .w(px(cell))
                    .flex()
                    .justify_center()
                    .text_color(if i >= 5 { k.accent } else { k.steel })
                    .child(n),
            );
        }

        let offset = month.first.weekday().num_days_from_monday() as usize;
        let dmax = (cell_h * 0.52).min(24.);
        let mut grid = div().w(px(cell * 7. + gap * 6.)).flex().flex_wrap().gap(px(gap));
        for _ in 0..offset {
            grid = grid.child(div().w(px(cell)).h(px(cell_h)));
        }
        for (i, s) in month.secs.iter().copied().enumerate() {
            let day = i as u32 + 1;
            let future = day > today;
            let is_today = day == today;
            let kk = mo.at(1.05 + (i + offset) as f32 * 0.016, 0.6);
            let d = if s > 0. && max > 0. {
                6. + (dmax - 6.) * (s / max).sqrt() as f32
            } else if future {
                0.
            } else {
                3.
            } * kk;
            let color = if s > 0. { k.accent } else { k.ink.opacity(0.2) };
            let lit = focus_day == Some(day);
            let state = hovered.clone();
            let cy = cell_h / 2. + 5.;
            let ring = dmax + 8.;
            let el = div()
                .id(SharedString::from(format!("sheet-day-{day}")))
                .relative()
                .w(px(cell))
                .h(px(cell_h))
                .when(lit, |d| d.bg(k.tint))
                .on_hover(move |over, w, cx| {
                    state.update(cx, |v, _| {
                        if *over {
                            *v = Some(day);
                        } else if *v == Some(day) {
                            *v = None;
                        }
                    });
                    w.refresh();
                })
                .child(
                    num(10., if is_today { 700. } else { 500. })
                        .absolute()
                        .left(px(3.))
                        .top(px(1.))
                        .text_color(if is_today {
                            k.ink
                        } else if future {
                            k.steel.opacity(0.45)
                        } else {
                            k.steel
                        })
                        .child(format!("{day:02}")),
                )
                .when(is_today, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left(px((cell - ring) / 2.))
                            .top(px(cy - ring / 2.))
                            .size(px(ring))
                            .rounded_full()
                            .border(px(1.5))
                            .border_color(k.ink),
                    )
                })
                .when(d > 0.2, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left(px((cell - d) / 2.))
                            .top(px(cy - d / 2.))
                            .size(px(d))
                            .rounded_full()
                            .bg(color),
                    )
                });
            grid = grid.child(el);
        }

        let legend_word = |text: &'static str| medium(11.5).line_height(px(16.)).text_color(k.steel).child(text);
        let mut legend = div().mt(px(16.)).flex().items_center().gap(px(8.));
        legend = legend.child(legend_word(l(h.locale, "少", "Less")));
        for d in [5., 9., 13., 17.] {
            legend = legend.child(div().size(px(d)).rounded_full().bg(k.accent));
        }
        legend = legend
            .child(legend_word(l(h.locale, "多", "More")))
            .child(div().flex_1())
            .child(div().size(px(12.)).rounded_full().border(px(1.5)).border_color(k.ink))
            .child(legend_word(l(h.locale, "今天", "Today")));

        rise(
            div().w_full().flex().flex_col().child(header).child(rule).child(weekdays).child(grid).child(legend),
            mo.at(1.0, 0.8),
            16.,
        )
    }

    fn albums(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        cw: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let src = if h.m.home_shelves.albums.is_empty() { &h.m.albums } else { &h.m.home_shelves.albums };
        if src.is_empty() {
            return None;
        }
        let max_items = if cw >= 1000. {
            6
        } else if cw >= 700. {
            4
        } else {
            3
        };
        let n = src.len().min(max_items - 1);
        let items = n + 1;
        let gap = 28.;
        let side = ((cw - gap * (items as f32 - 1.)) / items as f32).min(280.).floor();
        let drop = 48.;
        let mut row = div().w_full().flex().items_start().gap(px(gap));
        for (i, a) in src.iter().take(n).enumerate() {
            row = row.child(
                div().when(i % 2 == 1, |d| d.mt(px(drop))).child(self.album_card(h, k, mo, a, i, side, w, cx)),
            );
        }
        row = row
            .child(div().when(n % 2 == 1, |d| d.mt(px(drop))).child(self.album_total_tile(h, k, mo, side, w, cx)));
        Some(row.into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn album_card(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        a: &AlbumSummaryItem,
        i: usize,
        side: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let en = h.locale.is_en();
        let (state, hv) = hover(format!("sheet-hv-album-{}", a.id), mo.on, w, cx);
        let play_act = self.actions.clone();
        let album = a.id.clone();
        let revision = h.m.home_shelves.library_revision;
        let chip = div()
            .id(SharedString::from(format!("sheet-album-play-{}", a.id)))
            .role(Role::Button)
            .aria_label(l(h.locale, "播放专辑", "Play album"))
            .absolute()
            .inset_0()
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                play_act.dispatch(&LocalPagesAction::HomeShelfQueue { album: Some(album.clone()), track: None, revision });
            })
            .child(play_chip(k, false, hv));
        let cover = cover_art(k, &a.title, &a.id, a.cover_url.as_deref(), side, side).child(
            div().absolute().right_0().bottom_0().w(px(70.)).h(px(50.)).when(hv > 0.05, |d| d.child(chip)),
        );
        let tracks = if en { format!("{} tracks", a.track_count) } else { format!("{} 首", a.track_count) };
        let caption = div()
            .mt(px(16.))
            .w(px(side))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(num(11., 700.).text_color(k.accent).child(format!("{:02}", i + 1)))
                    .child(div().flex_1().h(px(1.)).bg(k.hair))
                    .child(medium(11.).line_height(px(14.)).text_color(k.steel).child(tracks)),
            )
            .child(bold(16.).mt(px(6.)).text_color(k.ink).truncate().child(a.title.clone()))
            .child(medium(13.).line_height(px(18.)).text_color(k.steel).truncate().child(a.artist.clone()));
        let open = self.actions.clone();
        let id = a.id.clone();
        let tile = div()
            .id(SharedString::from(format!("sheet-album-{}", a.id)))
            .role(Role::Button)
            .aria_label(format!("{} · {}", a.title, a.artist))
            .relative()
            .w(px(side))
            .flex()
            .flex_col()
            .cursor_pointer()
            .on_hover(track_hover(&state))
            .on_click(move |_, _, _| open.dispatch(&LocalPagesAction::OpenAlbum(id.clone())))
            .child(lifted(k, cover, side, 10. * hv))
            .child(caption);
        rise(tile, mo.at(1.15 + i as f32 * 0.06, 0.8), 28.)
    }

    fn album_total_tile(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        mo: Motion,
        side: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let en = h.locale.is_en();
        let (state, hv) = hover("sheet-hv-album-total", mo.on, w, cx);
        let total = album_total(h);
        let kk = mo.at(1.25, 1.3);
        let bg = mix(k.plate, k.accent, hv);
        let fg = mix(k.on_plate, k.on_accent, hv);
        let run = (side * 0.14).round();
        let face = div()
            .relative()
            .size(px(side))
            .child(lean(bg, run).absolute().inset_0())
            .child(
                halftone(fg.opacity(0.12), 10.)
                    .absolute()
                    .right(px(run))
                    .bottom_0()
                    .w(px(side * 0.55))
                    .h(px(side * 0.42)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(run + 22.))
                    .top(px(24.))
                    .w(px(side * 0.12))
                    .h(px(4.))
                    .bg(fg.opacity(0.75)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(24.))
                    .bottom(px(16.))
                    .flex()
                    .items_end()
                    .gap(px(8.))
                    .child(
                        tabular(figure((side * 0.38).clamp(48., 112.)))
                            .text_color(fg)
                            .child(grouped((total as f32 * kk).round() as u64)),
                    )
                    .when(!en, |d| {
                        let unit = (side * 0.07).clamp(14., 20.).round();
                        let lift = ((side * 0.38).clamp(48., 112.) * 0.12).round();
                        d.child(bold(unit).line_height(px(unit * 1.3)).mb(px(lift)).text_color(fg.opacity(0.8)).child("张"))
                    }),
            )
            .child(
                div()
                    .absolute()
                    .right(px(run + 22.))
                    .top(px(22.))
                    .child(posed(arrow(fg).w(px(30.)).h(px(9.)), 1., 6. * hv, 0.)),
            );
        let act = self.actions.clone();
        let tile = div()
            .id("sheet-album-total")
            .role(Role::Link)
            .aria_label(l(h.locale, "全部专辑", "All albums"))
            .w(px(side))
            .flex()
            .flex_col()
            .cursor_pointer()
            .on_hover(track_hover(&state))
            .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::HomeShelfRoute("albums")))
            .child(face)
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(diamond(k.accent).size(px(7.)))
                            .child(div().flex_1().h(px(1.)).bg(k.hair)),
                    )
                    .child(bold(16.).mt(px(6.)).text_color(k.ink).child(l(h.locale, "全部专辑", "All albums")))
                    .child(medium(13.).line_height(px(18.)).text_color(k.steel).child(if en {
                        format!("Browse {total} albums")
                    } else {
                        format!("浏览全部 {total} 张专辑")
                    })),
            );
        rise(tile, mo.at(1.3, 0.8), 28.)
    }
}

// ---------------------------------------------------------------------------------------------
// Lobby pieces without view state
// ---------------------------------------------------------------------------------------------

/// Today's date printed huge and faint in the band between the copy and the lower block,
/// standing on that block's top edge.
fn ghost(h: &HomeRenderCtx<'_>, k: &Kit, mo: Motion, band_top: f32, band_bottom: f32) -> AnyElement {
    // In a 1em line box the figures span 0.15em–0.85em.
    let size = ((band_bottom - band_top - 20.) / 0.7).clamp(84., 180.).floor();
    rise(
        figure(size)
            .absolute()
            .left(px(-size * 0.05))
            .top(px(band_bottom - 12. - size * 0.85))
            .text_color(k.ink.opacity(if k.dark { 0.05 } else { 0.055 }))
            .child(format!("{:02}.{:02}", h.now.month(), h.now.day())),
        mo.at(0., 1.2),
        24.,
    )
}

fn lobby_copy(h: &HomeRenderCtx<'_>, k: &Kit, mo: Motion, width: f32, g: f32, month: &Month) -> Div {
    let en = h.locale.is_en();
    let month_minutes = month.secs.iter().sum::<f64>() / 60.;
    let lib = duration_words(h.total_minutes as f64, en);
    let sentence = if h.track_count == 0 {
        l(
            h.locale,
            "这里还很安静。添加一个音乐文件夹，暮光回响会替你整理好歌曲、专辑与艺术家。",
            "It's quiet here. Add a music folder and Twilight Echo will organise your songs, albums and artists.",
        )
        .to_string()
    } else if en {
        let mut s = format!("{} tracks in your library — {lib} of music.", grouped(h.track_count as u64));
        if month_minutes >= 1. {
            s += &format!(" {} listened this month.", duration_words(month_minutes, true));
        }
        s
    } else {
        let mut s = format!("音乐库里有 {} 首歌，共 {lib}。", grouped(h.track_count as u64));
        s += &if month_minutes >= 1. {
            format!("这个月你已经听了 {}。", duration_words(month_minutes, false))
        } else {
            "今天，从一首歌开始。".to_string()
        };
        s
    };
    let date = format!("{}.{:02}.{:02}", h.now.year(), h.now.month(), h.now.day());
    let brand_row = div()
        .w(px(width))
        .h(px(18.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(diamond(k.accent).size(px(9.)))
        .child(spaced("lobby-brand", brand(h), 12., if en { 1. } else { 4. }).text_color(k.ink))
        .child(div().flex_1().h(px(1.)).child(div().h_full().w(relative(mo.at(0.1, 1.0))).bg(k.hair)))
        .child(num(13., 700.).text_color(k.ink).child(date))
        .child(medium(12.).line_height(px(17.)).text_color(k.steel).child(weekday_name(h)));
    div()
        .w(px(width))
        .flex()
        .flex_col()
        .child(rise(brand_row, mo.at(0.05, 0.7), 8.))
        .child(rise(
            heavy(g).mt(px(28.)).line_height(px(g * 1.1)).whitespace_nowrap().text_color(k.ink).child(h.greeting),
            mo.at(0.1, 0.9),
            32.,
        ))
        .child(div().mt(px(14.)).w(px(48. * mo.at(0.4, 0.8))).h(px(4.)).bg(k.accent))
        .child(rise(
            medium(15.).mt(px(18.)).max_w(px((width - 40.).max(240.))).text_color(k.steel).child(sentence),
            mo.at(0.3, 0.8),
            12.,
        ))
}

/// Height of one onboarding step row.
const STEP_H: f32 = 64.;

/// Three numbered steps shown where the tiles sit while the library is empty.
fn steps(h: &HomeRenderCtx<'_>, k: &Kit, mo: Motion, width: f32) -> AnyElement {
    let items = [
        (
            l(h.locale, "选择音乐文件夹", "Pick a music folder"),
            l(h.locale, "可以添加多个文件夹，包括外接硬盘", "Add as many folders as you like, external drives too"),
        ),
        (
            l(h.locale, "自动扫描与整理", "Scanned and sorted for you"),
            l(h.locale, "歌曲、专辑与艺术家会自动归类", "Songs, albums and artists are grouped automatically"),
        ),
        (
            l(h.locale, "开始聆听", "Start listening"),
            l(h.locale, "回到首页，从任何一首继续", "Come back here and pick up anywhere"),
        ),
    ];
    let mut col = div().w(px(width)).flex().flex_col();
    for (i, (label, detail)) in items.into_iter().enumerate() {
        col = col.child(rise(
            div()
                .w_full()
                .h(px(STEP_H))
                .flex()
                .items_center()
                .gap(px(18.))
                .border_t(px(1.))
                .border_color(k.hair)
                .child(
                    figure(30.)
                        .w(px(48.))
                        .flex_shrink_0()
                        .text_color(if i == 0 { k.accent } else { k.ink })
                        .child(format!("{:02}", i + 1)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(bold(15.).line_height(px(21.)).text_color(k.ink).child(label))
                        .child(medium(12.).line_height(px(17.)).text_color(k.steel).truncate().child(detail)),
                ),
            mo.at(0.4 + i as f32 * 0.08, 0.8),
            14.,
        ));
    }
    col.into_any_element()
}

fn footer(h: &HomeRenderCtx<'_>, k: &Kit, mo: Motion) -> AnyElement {
    let date = format!("{}.{:02}.{:02}", h.now.year(), h.now.month(), h.now.day());
    rise(
        div()
            .mt(px(120.))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(3.))
                    .child(div().absolute().left_0().right_0().top(px(1.)).h(px(1.)).bg(k.hair))
                    .child(div().absolute().left_0().top_0().h(px(3.)).w(px(56.)).bg(k.accent)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(diamond(k.accent).size(px(8.)))
                            .child(spaced("footer-brand", brand(h), 12., if h.locale.is_en() { 1. } else { 4. }).text_color(k.ink)),
                    )
                    .child(num(12., 500.).text_color(k.steel).child(date)),
            ),
        mo.at(1.3, 0.8),
        10.,
    )
}

fn album_total(h: &HomeRenderCtx<'_>) -> usize {
    h.album_count.max(h.m.home_shelves.album_count)
}
fn artist_total(h: &HomeRenderCtx<'_>) -> usize {
    h.artist_count.max(h.m.home_shelves.artist_count)
}

/// The current month as seconds listened per day.
struct Month {
    first: NaiveDate,
    secs: Vec<f64>,
}

fn month_days(h: &HomeRenderCtx<'_>) -> Month {
    let today = h.now.date_naive();
    let first = today.with_day(1).unwrap_or(today);
    let secs = (1..=31)
        .map_while(|d| NaiveDate::from_ymd_opt(first.year(), first.month(), d))
        .map(|d| h.m.home_shelves.days.get(&d.to_string()).copied().unwrap_or(0.).max(0.))
        .collect();
    Month { first, secs }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_keeps_inside_polygons_and_trims_overhangs() {
        let inside = vec![(1., 1.), (5., 1.), (5., 5.)];
        assert_eq!(clip(&inside, 10., 10.), inside);
        let over = clip(&[(-5., 0.), (5., 0.), (5., 10.), (-5., 10.)], 10., 10.);
        assert!(over.iter().all(|(x, y)| (0. ..=10.).contains(x) && (0. ..=10.).contains(y)));
        assert!(clip(&[(20., 0.), (30., 0.), (30., 10.)], 10., 10.).is_empty());
    }

    #[test]
    fn lean_panels_shift_the_top_edge_right() {
        let p = lean_pts(100., 40., 10.);
        assert_eq!(p, vec![(10., 0.), (100., 0.), (90., 40.), (0., 40.)]);
        // Opposite edges stay parallel, so stacked rows can share one slope.
        assert_eq!(p[1].0 - p[2].0, p[0].0 - p[3].0);
    }

    #[test]
    fn segments_have_the_requested_thickness() {
        let s = segment((0., 0.), (10., 0.), 2.);
        assert_eq!(s, vec![(0., 1.), (10., 1.), (10., -1.), (0., -1.)]);
    }
}
