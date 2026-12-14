//! Small living pictures for the setup chapters: miniature windows for the themes, a record and
//! ripples for the ways of listening, a working model of the player bar, and the waves and bars
//! that show something is happening.
use super::cards::{block, disc, rect, ring};
use super::kit::turn;
use super::mix;
use gpui::{Bounds, ContentMask, Hsla, Pixels, Window, linear_color_stop, linear_gradient, rgb};
use std::f32::consts::{PI, TAU};

fn hex(c: u32) -> Hsla {
    rgb(c).into()
}

/// The colours of a miniature window.
#[derive(Clone, Copy)]
struct Mini {
    bg: Hsla,
    side: Hsla,
    card: Hsla,
    line: Hsla,
    ink: Hsla,
}

impl Mini {
    fn light() -> Self {
        Self {
            bg: hex(0xf6f6f8),
            side: hex(0xebebf0),
            card: hex(0xffffff),
            line: gpui::black().opacity(0.1),
            ink: gpui::black().opacity(0.55),
        }
    }
    fn dark() -> Self {
        Self {
            bg: hex(0x1b1b20),
            side: hex(0x24242b),
            card: hex(0x2e2e36),
            line: gpui::white().opacity(0.12),
            ink: gpui::white().opacity(0.6),
        }
    }
}

fn mini_window(w: &mut Window, b: Bounds<Pixels>, p: Mini, accent: Hsla, r: f32) {
    let (x, y) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (wd, ht) = (b.size.width.as_f32(), b.size.height.as_f32());
    let u = ht / 100.;
    block(w, b, r, p.bg);
    let side_w = wd * 0.24;
    block(w, rect(x + 5. * u, y + 5. * u, side_w, ht - 10. * u), 5. * u, p.side);
    for i in 0..4 {
        let c = if i == 0 { accent.opacity(0.85) } else { p.line };
        block(w, rect(x + 10. * u, y + 14. * u + i as f32 * 10. * u, side_w * (0.62 - i as f32 * 0.06), 3.6 * u), 1.8 * u, c);
    }
    let x0 = x + 5. * u + side_w + 7. * u;
    let room = x + wd - 6. * u - x0;
    block(w, rect(x0, y + 10. * u, room * 0.36, 5. * u), 2.5 * u, p.ink);
    block(w, rect(x0, y + 18. * u, room * 0.22, 3. * u), 1.5 * u, p.line);
    let s = ((room - 8. * u) / 3.).min(ht * 0.34);
    for i in 0..3 {
        let cx = x0 + i as f32 * (s + 4. * u);
        let cb = rect(cx, y + 27. * u, s, s);
        if i == 0 {
            let g = linear_gradient(135., linear_color_stop(accent, 0.), linear_color_stop(turn(accent, 0.09), 1.));
            block(w, cb, 3.5 * u, g);
        } else {
            block(w, cb, 3.5 * u, p.card);
        }
    }
    let bar = rect(x0, y + ht - 21. * u, room, 13. * u);
    block(w, bar, 4. * u, p.card);
    block(w, rect(x0 + 3. * u, y + ht - 18. * u, 7. * u, 7. * u), 2. * u, accent.opacity(0.8));
    block(w, rect(x0 + 13. * u, y + ht - 15.5 * u, room * 0.55, 2. * u), u, p.line);
    block(w, rect(x0 + 13. * u, y + ht - 15.5 * u, room * 0.22, 2. * u), u, accent);
}

/// The three themes: following the system (a light window that turns dark from the right as
/// the dividing line sways), light, and dark.
pub(super) fn paint_theme(w: &mut Window, b: Bounds<Pixels>, which: usize, accent: Hsla, clock: f32, r: f32) {
    match which {
        1 => mini_window(w, b, Mini::light(), accent, r),
        2 => mini_window(w, b, Mini::dark(), accent, r),
        _ => {
            mini_window(w, b, Mini::light(), accent, r);
            let wd = b.size.width.as_f32();
            let split = wd * (0.52 + 0.14 * (clock * 0.55).sin());
            let half = rect(b.origin.x.as_f32() + split, b.origin.y.as_f32(), wd - split, b.size.height.as_f32());
            w.with_content_mask(Some(ContentMask { bounds: half }), |w| mini_window(w, b, Mini::dark(), accent, r));
            block(w, rect(b.origin.x.as_f32() + split - 0.5, b.origin.y.as_f32(), 1., b.size.height.as_f32()), 0., gpui::white().opacity(0.5));
        }
    }
}

fn record(w: &mut Window, cx: f32, cy: f32, r: f32, accent: Hsla, spin: f32, night: f32) {
    disc(w, cx, cy + r * 0.06, r * 1.02, gpui::black().opacity(0.1 * (1. - night)));
    disc(w, cx, cy, r, hex(0x17171b));
    for i in 0..6 {
        let rr = r * (0.5 + i as f32 * 0.085);
        ring(w, cx, cy, rr, 0.7, gpui::white().opacity(0.055 + 0.02 * (i % 2) as f32));
    }
    // A sheen across the grooves, turning with the record.
    for j in 0..2 {
        let a = spin + j as f32 * PI;
        let (sx, sy) = (cx + a.cos() * r * 0.72, cy + a.sin() * r * 0.72);
        disc(w, sx, sy, r * 0.16, gpui::white().opacity(0.035));
        disc(w, sx, sy, r * 0.08, gpui::white().opacity(0.04));
    }
    let g = linear_gradient(140., linear_color_stop(accent, 0.), linear_color_stop(turn(accent, 0.1), 1.));
    disc(w, cx, cy, r * 0.36, g);
    let a = spin * 1.;
    disc(w, cx + a.cos() * r * 0.22, cy + a.sin() * r * 0.22, r * 0.045, gpui::white().opacity(0.8));
    disc(w, cx, cy, r * 0.05, hex(0x17171b));
}

fn ripples(w: &mut Window, cx: f32, cy: f32, r: f32, accent: Hsla, clock: f32, v: f32) {
    for j in 0..3 {
        let p = (clock * 0.42 + j as f32 / 3.).fract();
        let rr = r * (0.28 + 0.8 * p);
        ring(w, cx, cy, rr, 1.6, accent.opacity((1. - p).powf(1.4) * (0.4 + 0.4 * v)));
    }
    for i in 0..5 {
        let a = clock * 0.35 + i as f32 * TAU / 5.;
        let rr = r * (0.66 + 0.06 * (clock * 1.3 + i as f32).sin());
        disc(w, cx + a.cos() * rr, cy + a.sin() * rr, r * 0.075, turn(accent, i as f32 * 0.035).opacity(0.85));
    }
    let g = linear_gradient(140., linear_color_stop(accent, 0.), linear_color_stop(turn(accent, 0.1), 1.));
    disc(w, cx, cy, r * 0.24, g);
    disc(w, cx, cy, r * 0.08, gpui::white().opacity(0.9));
}

/// Local files as a turning record, streaming as ripples with songs orbiting, and both side by side.
pub(super) fn paint_usage(w: &mut Window, b: Bounds<Pixels>, which: usize, v: f32, accent: Hsla, clock: f32, night: f32) {
    let c = b.center();
    let (cx, cy) = (c.x.as_f32(), c.y.as_f32());
    let r = b.size.width.as_f32().min(b.size.height.as_f32()) * 0.36;
    let spin = clock * (0.5 + 1.6 * v);
    match which {
        0 => record(w, cx, cy, r, accent, spin, night),
        1 => ripples(w, cx, cy, r, accent, clock, v),
        _ => {
            ripples(w, cx + r * 0.55, cy, r * 0.8, turn(accent, 0.06), clock, v);
            record(w, cx - r * 0.5, cy, r * 0.8, accent, spin, night);
        }
    }
}

/// A working model of the player: a little app window whose bar takes the chosen shape and
/// visibility, beside the playing page with the chosen background.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_player(
    w: &mut Window,
    b: Bounds<Pixels>,
    mode: f32,
    vis: f32,
    bg: f32,
    accent: Hsla,
    clock: f32,
    night: f32,
    k: f32,
) {
    let (x, y) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (wd, ht) = (b.size.width.as_f32(), b.size.height.as_f32());
    let pad = 16. * k;
    let p = if night > 0.5 { Mini::dark() } else { Mini::light() };
    let gap = 14. * k;
    let app_w = (wd - pad * 2. - gap) * 0.6;
    let page_w = wd - pad * 2. - gap - app_w;
    let r = 10. * k;

    // The app window.
    let app = rect(x + pad, y + pad, app_w, ht - pad * 2.);
    let (ax, ay, aw, ah) = (app.origin.x.as_f32(), app.origin.y.as_f32(), app_w, ht - pad * 2.);
    if night < 0.5 {
        block(w, rect(ax, ay + 3. * k, aw, ah), r, gpui::black().opacity(0.05));
    }
    block(w, app, r, p.bg);
    let u = ah / 100.;
    let side_w = aw * 0.2;
    block(w, rect(ax + 4. * u, ay + 4. * u, side_w, ah - 8. * u), 4. * u, p.side);
    for i in 0..5 {
        let c = if i == 1 { accent.opacity(0.8) } else { p.line };
        block(w, rect(ax + 8. * u, ay + 12. * u + i as f32 * 8.5 * u, side_w * (0.6 - (i % 3) as f32 * 0.08), 3. * u), 1.5 * u, c);
    }
    let x0 = ax + side_w + 10. * u;
    let room = ax + aw - 5. * u - x0;
    block(w, rect(x0, ay + 9. * u, room * 0.3, 4.5 * u), 2.2 * u, p.ink);
    let s = ((room - 9. * u) / 4.).max(4.);
    for row in 0..2 {
        for i in 0..4 {
            let cb = rect(x0 + i as f32 * (s + 3. * u), ay + 19. * u + row as f32 * (s + 9. * u), s, s);
            block(w, cb, 2.5 * u, p.card);
            block(w, rect(cb.origin.x.as_f32(), cb.origin.y.as_f32() + s + 2.5 * u, s * 0.7, 2.2 * u), u, p.line);
        }
    }

    // The bar: full width, a floating strip, or a small pill.
    let m = mode.clamp(0., 2.);
    let seg = |a: f32, b: f32, c: f32| if m <= 1. { a + (b - a) * m } else { b + (c - b) * (m - 1.) };
    let bw = aw * seg(1., 0.66, 0.34);
    let bh = ah * seg(0.15, 0.12, 0.11);
    let lift = ah * seg(0., 0.05, 0.06);
    let br = seg(0., bh * 0.35, bh * 0.5);
    let bx = ax + (aw - bw) * 0.5;
    let by = ay + ah - bh - lift;
    // Hidden fades it out; appearing on approach brings it back whenever the pointer comes near.
    let approach = {
        let q = (clock * 0.32).fract();
        let near = ((q - 0.35) / 0.12).clamp(0., 1.) * (1. - ((q - 0.75) / 0.12).clamp(0., 1.));
        near * near * (3. - 2. * near)
    };
    let shown = if vis <= 1. { 1. - vis * (1. - approach) } else { approach * (2. - vis) };
    if vis > 0.02 {
        // The pointer drifting down to the bottom edge and away again.
        let q = (clock * 0.32).fract();
        let dip = (q * TAU).sin() * -0.5 + 0.5;
        let px_ = ax + aw * (0.55 + 0.12 * (clock * 0.5).sin());
        let py_ = ay + ah * (0.45 + 0.45 * dip);
        let c = mix(p.ink, accent, 0.3).opacity(vis.min(1.) * 0.9);
        disc(w, px_, py_, 2.6 * k, c);
        ring(w, px_, py_, 5. * k, 1., c.opacity(0.4));
    }
    if shown > 0.01 {
        let face = mix(p.card, if night > 0.5 { hex(0x3a3a44) } else { hex(0xffffff) }, 0.5).opacity(shown);
        if night < 0.5 && m > 0.05 {
            block(w, rect(bx, by + 2. * k, bw, bh), br, gpui::black().opacity(0.08 * shown * m.min(1.)));
        }
        block(w, rect(bx, by, bw, bh), br, face);
        if m < 0.99 {
            block(w, rect(bx, by, bw, 1.), 0., p.line.opacity(shown * (1. - m)));
        }
        let cs = bh * 0.62;
        let cy = by + (bh - cs) * 0.5;
        let cover = linear_gradient(135., linear_color_stop(accent, 0.), linear_color_stop(turn(accent, 0.09), 1.));
        block(w, rect(bx + bh * 0.22, cy, cs, cs), cs * seg(0.2, 0.3, 0.5), cover);
        let tx = bx + bh * 0.22 + cs + bh * 0.25;
        let tw = (bx + bw - tx - bh * 0.3).max(0.);
        block(w, rect(tx, by + bh * 0.3, tw * 0.45, bh * 0.13), bh * 0.065, p.ink.opacity(shown));
        block(w, rect(tx, by + bh * 0.58, tw, bh * 0.1), bh * 0.05, p.line.opacity(shown));
        let played = 0.18 + 0.6 * (clock * 0.06).fract();
        block(w, rect(tx, by + bh * 0.58, tw * played, bh * 0.1), bh * 0.05, accent.opacity(shown));
    } else {
        block(w, rect(ax + aw * 0.25, ay + ah - 3. * k, aw * 0.5, 1.), 0., p.line);
    }

    // The playing page.
    let page = rect(x + pad + app_w + gap, y + pad, page_w, ht - pad * 2.);
    let (gx, gy, gh) = (page.origin.x.as_f32(), page.origin.y.as_f32(), ht - pad * 2.);
    let base = if night > 0.5 { hex(0x141418) } else { hex(0xeeeef2) };
    block(w, page, r, base);
    let fluid = (1. - bg).clamp(0., 1.);
    let blur = (1. - (bg - 1.).abs()).clamp(0., 1.);
    let solid = (bg - 1.).clamp(0., 1.);
    let inner = page;
    w.with_content_mask(Some(ContentMask { bounds: inner }), |w| {
        if fluid > 0.01 {
            // Flowing light: a few soft blobs of the accent's family drifting about.
            for i in 0..4 {
                let a = clock * (0.35 + i as f32 * 0.07) + i as f32 * 1.7;
                let bx = gx + page_w * (0.5 + 0.32 * a.cos());
                let by = gy + gh * (0.45 + 0.3 * (a * 1.3).sin());
                let c = turn(accent, -0.08 + i as f32 * 0.06);
                for j in 0..5 {
                    let rr = page_w * (0.55 - j as f32 * 0.09);
                    disc(w, bx, by, rr, c.opacity(0.07 * fluid));
                }
            }
        }
        if blur > 0.01 {
            // The cover, enlarged and softened.
            let cxp = gx + page_w * 0.5;
            let cyp = gy + gh * 0.4;
            for j in 0..8 {
                let rr = page_w * (0.75 - j as f32 * 0.07);
                disc(w, cxp, cyp, rr, mix(accent, turn(accent, 0.12), j as f32 / 8.).opacity(0.075 * blur));
            }
        }
        if solid > 0.01 {
            block(w, page, r, mix(base, accent, if night > 0.5 { 0.22 } else { 0.14 }).opacity(solid));
        }
    });
    let cs = page_w * 0.46;
    let ccx = gx + (page_w - cs) * 0.5;
    let ccy = gy + gh * 0.17;
    let ink = if night > 0.5 { gpui::white() } else { hex(0x1d1d1f) };
    block(w, rect(ccx, ccy + 3. * k, cs, cs), 7. * k, gpui::black().opacity(0.12));
    let cover = linear_gradient(135., linear_color_stop(accent, 0.), linear_color_stop(turn(accent, 0.1), 1.));
    block(w, rect(ccx, ccy, cs, cs), 7. * k, cover);
    block(w, rect(gx + page_w * 0.22, ccy + cs + gh * 0.08, page_w * 0.56, 4. * k), 2. * k, ink.opacity(0.7));
    block(w, rect(gx + page_w * 0.32, ccy + cs + gh * 0.08 + 9. * k, page_w * 0.36, 3. * k), 1.5 * k, ink.opacity(0.3));
    for i in 0..3 {
        let yy = ccy + cs + gh * 0.08 + 22. * k + i as f32 * 8. * k;
        let lw = page_w * [0.62, 0.48, 0.56][i];
        block(w, rect(gx + (page_w - lw) * 0.5, yy, lw, 3. * k), 1.5 * k, ink.opacity(if i == 0 { 0.55 } else { 0.18 }));
    }
}

/// A row of bars answering the test tone; still and low while nothing plays.
pub(super) fn paint_wave(w: &mut Window, b: Bounds<Pixels>, clock: f32, amp: f32, accent: Hsla, rest: Hsla) {
    let (x, y) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (wd, ht) = (b.size.width.as_f32(), b.size.height.as_f32());
    let step = 6.;
    let n = (wd / step).floor().max(1.) as usize;
    let off = (wd - (n as f32 - 1.) * step) * 0.5;
    for i in 0..n {
        let f = i as f32;
        let e = (0.5 + 0.5 * (f * 0.7 + clock * 6.).sin()) * (0.55 + 0.45 * (f * 0.23 - clock * 2.4).sin());
        let env = (PI * (f + 0.5) / n as f32).sin();
        let h = (3. + (ht - 3.) * amp * e.max(0.) * env).max(3.);
        let c = mix(rest, accent, amp * (0.5 + 0.5 * env));
        block(w, rect(x + off + f * step - 1.25, y + (ht - h) * 0.5, 2.5, h), 1.25, c);
    }
}

/// Three bars bouncing, for work going on in the background.
pub(super) fn paint_busy(w: &mut Window, b: Bounds<Pixels>, clock: f32, accent: Hsla) {
    let (x, y) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (wd, ht) = (b.size.width.as_f32(), b.size.height.as_f32());
    let bw = wd / 5.;
    for i in 0..3 {
        let q = 0.5 + 0.5 * (clock * 7. + i as f32 * 1.9).sin();
        let h = ht * (0.3 + 0.7 * q);
        block(w, rect(x + bw * (i as f32 * 2.), y + ht - h, bw, h), bw * 0.5, accent);
    }
}

/// Three dots breathing in turn, while devices are being read.
pub(super) fn paint_dots(w: &mut Window, b: Bounds<Pixels>, clock: f32, color: Hsla) {
    let c = b.center();
    let r = b.size.height.as_f32() * 0.16;
    for i in 0..3 {
        let q = 0.5 + 0.5 * (clock * 5. - i as f32 * 0.9).sin();
        disc(w, c.x.as_f32() + (i as f32 - 1.) * r * 3.4, c.y.as_f32(), r * (0.7 + 0.3 * q), color.opacity(0.35 + 0.65 * q));
    }
}
