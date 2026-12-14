//! The two choices. Each card carries a small living sketch of its interface instead of a
//! screenshot: Nova's page takes the colour of the record that is playing, Classic keeps its
//! quiet sidebar and grid. Both are flat shapes, so they stay sharp at any size and cost almost
//! nothing to draw every frame.
use gpui::{
    Background, Bounds, Corners, Hsla, PathBuilder, Pixels, Rgba, Window, fill, linear_color_stop,
    linear_gradient, point, px, size,
};
use std::f32::consts::{PI, TAU};

use super::lettering::ramp;

pub(super) struct Sketch<'a> {
    pub dark: bool,
    /// Seconds, for the idle motion.
    pub clock: f32,
    /// The wordmark's own pastel ramp.
    pub pastel: &'a [[f32; 4]; 12],
}

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w.max(0.)), px(h.max(0.))))
}

pub(super) fn block(w: &mut Window, b: Bounds<Pixels>, r: f32, c: impl Into<Background>) {
    w.paint_quad(fill(b, c).corner_radii(px(r)));
}

pub(super) fn disc(w: &mut Window, x: f32, y: f32, r: f32, c: impl Into<Background>) {
    if r > 0.05 {
        block(w, rect(x - r, y - r, r * 2., r * 2.), r, c);
    }
}

pub(super) fn ring(w: &mut Window, x: f32, y: f32, r: f32, width: f32, c: Hsla) {
    w.paint_quad(
        fill(rect(x - r, y - r, r * 2., r * 2.), gpui::transparent_black())
            .corner_radii(px(r))
            .border_widths(px(width))
            .border_color(c),
    );
}

pub(super) fn hsla(c: Rgba) -> Hsla {
    c.into()
}

pub(super) fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0., 1.);
    Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// A colour from the ramp pushed into a deep, saturated page tone.
fn page_tone(pastel: &[[f32; 4]; 12], x: f32, dark: bool) -> Hsla {
    let mut c = hsla(ramp(pastel, x));
    c.s = (c.s * 1.05).min(1.);
    c.l *= if dark { 0.46 } else { 0.66 };
    c
}

/// Nova: a page washed in the colour of the cover, the record sliding out from its sleeve,
/// poster-weight title bars and a few tiles that borrow the same hues.
pub(super) fn paint_nova(w: &mut Window, b: Bounds<Pixels>, s: &Sketch) {
    let (x0, y0) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (wd, ht) = (b.size.width.as_f32(), b.size.height.as_f32());
    if wd < 8. || ht < 8. {
        return;
    }
    let t = s.clock;
    let drift = 0.5 - 0.5 * (t * 0.3).cos();
    let hue = 0.08 + 0.74 * drift;
    let field = linear_gradient(
        135.,
        linear_color_stop(page_tone(s.pastel, hue, s.dark), 0.),
        linear_color_stop(page_tone(s.pastel, (hue + 0.26).min(1.), s.dark), 1.),
    );
    block(w, b, 12., field);

    let pad = wd * 0.075;
    let side = ht * 0.58;
    let cover = rect(x0 + pad, y0 + (ht - side) * 0.5 - ht * 0.04, side, side);
    let (cx, cy) = (cover.origin.x.as_f32(), cover.origin.y.as_f32());

    // The record slides out of its sleeve and back, turning as it goes.
    let slide = smooth(0.5 - 0.5 * (t * 0.8).cos());
    let vr = side * 0.47;
    let vx = cx + side * (0.5 + 0.08 + 0.36 * slide);
    let vy = cy + side * 0.5;
    disc(w, vx, vy, vr, hsla(Rgba { r: 0.055, g: 0.055, b: 0.07, a: 0.96 }));
    for k in [0.86, 0.72, 0.58] {
        ring(w, vx, vy, vr * k, 1., gpui::white().opacity(0.055));
    }
    disc(w, vx, vy, vr * 0.33, hsla(ramp(s.pastel, (hue + 0.45).fract())));
    let turn = t * 2.4;
    disc(w, vx + turn.cos() * vr * 0.2, vy + turn.sin() * vr * 0.2, vr * 0.045, gpui::white().opacity(0.85));
    disc(w, vx, vy, vr * 0.05, hsla(Rgba { r: 0.055, g: 0.055, b: 0.07, a: 1. }));

    // Sleeve: a flat shadow, the artwork, a low sun over a horizon.
    block(w, rect(cx, cy + 3., side, side), 5., gpui::black().opacity(if s.dark { 0.28 } else { 0.16 }));
    let art_a = hsla(ramp(s.pastel, (hue + 0.18).min(1.)));
    let art_b = hsla(ramp(s.pastel, (hue + 0.55).fract()));
    block(w, cover, 5., linear_gradient(170., linear_color_stop(art_a, 0.), linear_color_stop(art_b, 1.)));
    let sun = (t * 0.5).sin() * side * 0.03;
    disc(w, cx + side * 0.64, cy + side * 0.42 + sun, side * 0.17, gpui::white().opacity(0.82));
    let mut ground = page_tone(s.pastel, (hue + 0.4).fract(), true);
    ground.a = 0.85;
    w.paint_quad(
        fill(rect(cx, cy + side * 0.64, side, side * 0.36), ground).corner_radii(Corners {
            top_left: px(0.),
            top_right: px(0.),
            bottom_right: px(5.),
            bottom_left: px(5.),
        }),
    );

    // Poster type.
    let tx = cx + side * 1.42 + pad * 0.5;
    let tw = (x0 + wd - pad - tx).max(10.);
    let bar = ht * 0.085;
    let ink = gpui::white();
    let mut y = cy + side * 0.04;
    block(w, rect(tx, y, tw, bar), 2., ink.opacity(0.96));
    y += bar + ht * 0.035;
    block(w, rect(tx, y, tw * 0.7, bar), 2., ink.opacity(0.96));
    y += bar + ht * 0.07;
    block(w, rect(tx, y, tw * 0.56, ht * 0.03), ht * 0.015, ink.opacity(0.6));
    y += ht * 0.065;
    block(w, rect(tx, y, tw * 0.4, ht * 0.03), ht * 0.015, ink.opacity(0.38));

    // Tiles in neighbouring hues.
    let gap = tw * 0.09;
    let tile = (tw - gap * 2.) / 3.;
    for i in 0..3 {
        let lift = (t * 1.1 - i as f32 * 0.5).sin().max(0.).powi(6) * 2.5;
        let c = hsla(ramp(s.pastel, (hue + 0.2 + i as f32 * 0.23).fract()));
        block(w, rect(tx + i as f32 * (tile + gap), cy + side - tile - lift, tile, tile), 3., c);
    }

    // Playback.
    let py = y0 + ht - pad * 0.95;
    let track = wd - pad * 2.;
    block(w, rect(x0 + pad, py - 1.5, track, 3.), 1.5, ink.opacity(0.24));
    let played = (t * 0.045 + 0.2).fract();
    block(w, rect(x0 + pad, py - 1.5, track * played, 3.), 1.5, ink.opacity(0.92));
    disc(w, x0 + pad + track * played, py, 3.6, ink);
}

const MUTED: [u32; 6] = [0x7f9cc7, 0xc79aa6, 0x8fb5a0, 0xd1b27e, 0xa595c9, 0x7fb7bd];

/// Classic: the sidebar, a search field and a grid of album cards, with a quiet wave of lift
/// running through the grid and the selection stepping down the sidebar.
pub(super) fn paint_classic(w: &mut Window, b: Bounds<Pixels>, s: &Sketch) {
    let (x0, y0) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (wd, ht) = (b.size.width.as_f32(), b.size.height.as_f32());
    if wd < 8. || ht < 8. {
        return;
    }
    let t = s.clock;
    let hex = |c: u32| -> Hsla { gpui::rgb(c).into() };
    let (bg, side, card, ink, accent) = if s.dark {
        (hex(0x1a1a1e), hex(0x212126), hex(0x2a2a30), gpui::white(), hex(0x0a84ff))
    } else {
        (hex(0xf3f3f6), hex(0xe8e8ed), hex(0xffffff), gpui::black(), hex(0x007aff))
    };
    block(w, b, 12., bg);

    let sw = wd * 0.25;
    w.paint_quad(fill(rect(x0, y0, sw, ht), side).corner_radii(Corners {
        top_left: px(12.),
        top_right: px(0.),
        bottom_right: px(0.),
        bottom_left: px(12.),
    }));
    block(w, rect(x0 + sw * 0.16, y0 + ht * 0.075, ht * 0.07, ht * 0.07), ht * 0.02, accent);
    block(w, rect(x0 + sw * 0.16 + ht * 0.1, y0 + ht * 0.095, sw * 0.38, ht * 0.03), ht * 0.015, ink.opacity(0.5));
    let row = ht * 0.105;
    let item = |i: f32| y0 + ht * 0.22 + i * row;
    // The highlight rests on an item, then glides to the next.
    let beat = t / 2.4;
    let from = beat.floor() as usize % 4;
    let glide = smooth((beat.fract() - 0.72) / 0.28);
    let to = (from + 1) % 4;
    let hy = item(from as f32) + (item(to as f32) - item(from as f32)) * glide;
    block(w, rect(x0 + sw * 0.08, hy, sw * 0.84, row * 0.8), 4., accent.opacity(if s.dark { 0.24 } else { 0.14 }));
    let lengths = [0.5, 0.4, 0.56, 0.36, 0.46];
    for (i, len) in lengths.iter().enumerate() {
        let near = 1. - ((hy - item(i as f32)) / row).abs().min(1.);
        let c = hsla(mix(ink.opacity(0.32).into(), accent.into(), near * 0.9));
        block(w, rect(x0 + sw * 0.18, item(i as f32) + row * 0.31, sw * len, row * 0.18), row * 0.09, c);
    }

    let gx = x0 + sw + wd * 0.045;
    let gr = x0 + wd - wd * 0.045;
    block(w, rect(gx, y0 + ht * 0.07, wd * 0.3, ht * 0.08), ht * 0.04, ink.opacity(if s.dark { 0.08 } else { 0.06 }));
    disc(w, gr - ht * 0.04, y0 + ht * 0.11, ht * 0.04, ink.opacity(0.14));

    let gy = y0 + ht * 0.24;
    let gb = y0 + ht - ht * 0.075;
    let gap = wd * 0.025;
    let cw = (gr - gx - gap * 2.) / 3.;
    let ch = (gb - gy - gap) / 2.;
    for i in 0..6 {
        let (col, rw) = ((i % 3) as f32, (i / 3) as f32);
        let wave = (t * 0.9 - i as f32 * 0.34).sin().max(0.).powi(6);
        let lift = wave * 3.;
        let x = gx + col * (cw + gap);
        let y = gy + rw * (ch + gap) - lift;
        if wave > 0.01 {
            block(w, rect(x, y + 2. + lift * 0.5, cw, ch), 5., gpui::black().opacity(0.14 * wave));
        }
        let mut cell = fill(rect(x, y, cw, ch), card).corner_radii(px(5.));
        if !s.dark {
            cell = cell.border_widths(px(0.5)).border_color(gpui::black().opacity(0.07));
        }
        w.paint_quad(cell);
        let p = cw * 0.09;
        let mut tone = hex(MUTED[i]);
        if s.dark {
            tone.l *= 0.86;
        }
        block(w, rect(x + p, y + p, cw - p * 2., ch * 0.56), 3., tone);
        let line = ch * 0.075;
        let ly = y + p + ch * 0.56 + ch * 0.08;
        block(w, rect(x + p, ly, (cw - p * 2.) * 0.72, line), line * 0.5, ink.opacity(0.38));
        block(w, rect(x + p, ly + line * 1.9, (cw - p * 2.) * 0.44, line), line * 0.5, ink.opacity(0.18));
    }
}

/// A selection mark that fills in and then writes its tick, echoing the wordmark.
pub(super) fn paint_check(w: &mut Window, b: Bounds<Pixels>, on: f32, outline: Hsla, solid: Hsla, tick: Hsla) {
    let r = b.size.width.as_f32().min(b.size.height.as_f32()) * 0.5;
    let (x, y) = (b.center().x.as_f32(), b.center().y.as_f32());
    let on = on.clamp(0., 1.);
    if on < 0.999 {
        ring(w, x, y, r - 0.75, 1.5, outline.opacity(outline.a * (1. - on)));
    }
    let fill_in = smooth(on / 0.6);
    if fill_in > 0. {
        disc(w, x, y, r * (0.55 + 0.45 * fill_in), solid.opacity(solid.a * fill_in));
    }
    let write = smooth((on - 0.35) / 0.65);
    if write <= 0.01 {
        return;
    }
    let pts: [[f32; 2]; 3] = [[-0.36, 0.02], [-0.1, 0.27], [0.38, -0.25]];
    let leg = |i: usize| (pts[i + 1][0] - pts[i][0]).hypot(pts[i + 1][1] - pts[i][1]);
    let legs = [leg(0), leg(1)];
    let total = legs[0] + legs[1];
    let mut reach = write * total;
    let at = |p: [f32; 2]| point(px(x + p[0] * r), px(y + p[1] * r));
    let width = (r * 0.17).max(1.4);
    let mut path = PathBuilder::stroke(px(width)).with_style(gpui::PathStyle::Stroke(gpui::StrokeOptions {
        line_width: width,
        line_cap: gpui::LineCap::Round,
        line_join: gpui::LineJoin::Round,
        miter_limit: 4.,
    }));
    path.move_to(at(pts[0]));
    for (i, leg) in legs.iter().enumerate() {
        let f = (reach / leg).min(1.);
        let (a, b) = (pts[i], pts[i + 1]);
        path.line_to(at([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]));
        reach -= leg;
        if reach <= 0. {
            break;
        }
    }
    if let Ok(path) = path.build() {
        w.paint_path(path, tick);
    }
}

/// A rounded ring drawn as a stroked path so it can carry a gradient without tinting the
/// translucent card inside it.
pub(super) fn paint_ring(w: &mut Window, b: Bounds<Pixels>, radius: f32, width: f32, paint: Background) {
    let inset = width * 0.5;
    let (x0, y0) = (b.origin.x.as_f32() + inset, b.origin.y.as_f32() + inset);
    let (x1, y1) = (b.origin.x.as_f32() + b.size.width.as_f32() - inset, b.origin.y.as_f32() + b.size.height.as_f32() - inset);
    let r = (radius - inset).max(0.).min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
    let mut path = PathBuilder::stroke(px(width)).with_style(gpui::PathStyle::Stroke(gpui::StrokeOptions {
        line_width: width,
        line_cap: gpui::LineCap::Round,
        line_join: gpui::LineJoin::Round,
        miter_limit: 4.,
    }));
    // Corner centres, walked clockwise from the top-left.
    let corners = [(x0 + r, y0 + r, PI), (x1 - r, y0 + r, PI * 1.5), (x1 - r, y1 - r, 0.), (x0 + r, y1 - r, PI * 0.5)];
    let steps = 10;
    let mut first = true;
    for (cx, cy, start) in corners {
        for k in 0..=steps {
            let a = start + (k as f32 / steps as f32) * (TAU / 4.);
            let p = point(px(cx + a.cos() * r), px(cy + a.sin() * r));
            if first {
                path.move_to(p);
                first = false;
            } else {
                path.line_to(p);
            }
        }
    }
    path.close();
    if let Ok(path) = path.build() {
        w.paint_path(path, paint);
    }
}
