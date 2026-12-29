//! The sign-off wordmark, "TwilightEcho Nova", printed as one halftone in the dots mark's
//! hexagonal screen.
//!
//! The letters are drawn rather than set: geometric monoline strokes with round ends, heavy
//! enough that a screen this fine still carries them at footer size (a typeface's hairlines
//! would print as dust). "TwilightEcho" prints in the page's quiet ink and swells towards
//! "Nova", which prints in the accent and thins out again, so the dots crest where the two
//! words meet.

use gpui::prelude::*;
use gpui::{Bounds, Canvas, Hsla, canvas, fill, point, px, size};
use std::cell::RefCell;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;

/// Stroke half-width and x-height, in cap heights. The cap line is at 0, the baseline at 1.
const HW: f32 = 0.11;
const X: f32 = 0.72;
/// The i's dot rides above the cap line; the g hangs below the baseline.
const TOP: f32 = -0.1;
const BOTTOM: f32 = 1.4;
/// Screen pitch, in cap heights.
const PITCH: f32 = 0.1;

const WORDS: [(&str, bool); 2] = [("TwilightEcho", false), ("Nova", true)];
const WORD_GAP: f32 = 0.45;

#[derive(Clone, Copy, Debug)]
enum Stroke {
    Line((f32, f32), (f32, f32)),
    /// Centre, radius and the angles swept, clockwise from three o'clock (y grows downwards).
    Arc((f32, f32), f32, f32, f32),
}

impl Stroke {
    fn shifted(self, dx: f32) -> Self {
        match self {
            Stroke::Line(a, b) => Stroke::Line((a.0 + dx, a.1), (b.0 + dx, b.1)),
            Stroke::Arc(c, r, a0, a1) => Stroke::Arc((c.0 + dx, c.1), r, a0, a1),
        }
    }

    /// Distance from `p` to the stroke's centre line.
    fn distance(self, p: (f32, f32)) -> f32 {
        match self {
            Stroke::Line(a, b) => {
                let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / (vx * vx + vy * vy).max(1e-6)).clamp(0., 1.);
                (p.0 - a.0 - vx * t).hypot(p.1 - a.1 - vy * t)
            }
            Stroke::Arc(c, r, a0, a1) => {
                let (dx, dy) = (p.0 - c.0, p.1 - c.1);
                let mut t = dy.atan2(dx);
                while t < a0 {
                    t += TAU;
                }
                while t >= a0 + TAU {
                    t -= TAU;
                }
                if t <= a1 {
                    (dx.hypot(dy) - r).abs()
                } else {
                    let end = |a: f32| (p.0 - c.0 - r * a.cos()).hypot(p.1 - c.1 - r * a.sin());
                    end(a0).min(end(a1))
                }
            }
        }
    }
}

/// One letter's advance width and centre lines, in cap heights from its left edge.
fn letter(ch: char) -> (f32, Vec<Stroke>) {
    use Stroke::{Arc, Line};
    let (top, base, mid) = (HW, 1. - HW, 1. - X + HW);
    // The round letters share one bowl; a right-hand stem runs down its edge.
    let (bx, by, br) = (X / 2., 1. - X / 2., X / 2. - HW);
    let bowl = Arc((bx, by), br, 0., TAU);
    let edge = X - HW;
    match ch {
        'T' => (0.74, vec![Line((HW, top), (0.74 - HW, top)), Line((0.37, top), (0.37, base))]),
        'w' => (1.1, vec![Line((HW, mid), (0.33, base)), Line((0.33, base), (0.55, mid)), Line((0.55, mid), (0.77, base)), Line((0.77, base), (1.1 - HW, mid))]),
        'i' => (2. * HW, vec![Line((HW, mid), (HW, base)), Line((HW, 0.05), (HW, 0.05))]),
        'l' => (2. * HW, vec![Line((HW, top), (HW, base))]),
        'g' => (X, vec![bowl, Line((edge, mid), (edge, 1.06)), Arc((edge - 0.2, 1.06), 0.2, 0., 0.75 * PI)]),
        'h' => (X, vec![Line((HW, top), (HW, base)), Arc((bx, by), br, PI, TAU), Line((edge, by), (edge, base))]),
        't' => (0.5, vec![Line((0.25, 0.16), (0.25, base)), Line((HW, mid), (0.5 - HW, mid))]),
        'E' => (0.62, vec![Line((HW, top), (HW, base)), Line((HW, top), (0.62 - HW, top)), Line((HW, 0.5), (0.56 - HW, 0.5)), Line((HW, base), (0.62 - HW, base))]),
        'c' => (0.66, vec![Arc((bx, by), br, 0.25 * PI, 1.75 * PI)]),
        'o' => (X, vec![bowl]),
        'N' => (0.8, vec![Line((HW, top), (HW, base)), Line((0.8 - HW, top), (0.8 - HW, base)), Line((HW, top), (0.8 - HW, base))]),
        'v' => (0.68, vec![Line((HW, mid), (0.34, base)), Line((0.34, base), (0.68 - HW, mid))]),
        'a' => (X, vec![bowl, Line((edge, mid), (edge, base))]),
        _ => (0.3, Vec::new()),
    }
}

/// Space between two letters, in cap heights: the T's bar reaches over the w; straight stems
/// stand a little further apart than round sides.
fn spacing(a: char, b: char) -> f32 {
    match (a, b) {
        ('T', 'w') => -0.04,
        ('o', 'v') | ('v', 'a') => 0.07,
        ('E', 'c') | ('h', 'o') => 0.1,
        ('t', 'E') => 0.14,
        _ => 0.12,
    }
}

#[derive(Clone, Debug)]
struct Glyph {
    /// Which letter this is; the tests find letters by it.
    #[cfg_attr(not(test), allow(dead_code))]
    ch: char,
    x: f32,
    w: f32,
    accent: bool,
    strokes: Vec<Stroke>,
}

/// The letters laid out along the line, and the line's width, in cap heights.
fn layout() -> (Vec<Glyph>, f32) {
    let mut glyphs = Vec::new();
    let mut x = 0.;
    for (n, (word, accent)) in WORDS.iter().enumerate() {
        if n > 0 {
            x += WORD_GAP;
        }
        let mut prev = None;
        for ch in word.chars() {
            if let Some(p) = prev {
                x += spacing(p, ch);
            }
            let (w, strokes) = letter(ch);
            glyphs.push(Glyph { ch, x, w, accent: *accent, strokes: strokes.into_iter().map(|s| s.shifted(x)).collect() });
            x += w;
            prev = Some(ch);
        }
    }
    (glyphs, x)
}

/// How much of a screen dot at `p` (cap heights) the strokes cover: whole inside a stroke,
/// half on its edge, none a dot clear of it. Also whether the nearest letter prints in accent.
fn coverage(glyphs: &[Glyph], p: (f32, f32)) -> (f32, bool) {
    let mut best = (f32::MAX, false);
    for g in glyphs.iter().filter(|g| p.0 > g.x - 0.3 && p.0 < g.x + g.w + 0.3) {
        for s in &g.strokes {
            let d = s.distance(p);
            if d < best.0 {
                best = (d, g.accent);
            }
        }
    }
    ((0.5 - (best.0 - HW) / (PITCH * 0.9)).clamp(0., 1.), best.1)
}

struct Dot {
    x: f32,
    y: f32,
    r: f32,
    accent: bool,
}

struct Print {
    w: f32,
    h: f32,
    dots: Vec<Dot>,
}

fn print(cap: f32) -> Print {
    let (glyphs, width) = layout();
    let crest = glyphs.iter().find(|g| g.accent).map_or(width, |g| g.x - WORD_GAP / 2.);
    let p = PITCH * cap;
    // Whole rows to the cap height, so the screen sits square on the letters.
    let q = cap / (1. / (PITCH * 0.866)).round();
    let (w, h) = (width * cap, (BOTTOM - TOP) * cap);
    let rows = (h / q).ceil() as usize;
    let cols = (w / p).ceil() as usize + 1;
    let mut dots = Vec::new();
    for j in 0..rows {
        let y = (j as f32 + 0.5) * q;
        let shift = if j % 2 == 1 { 0.5 } else { 0. };
        for i in 0..cols {
            let x = (i as f32 + 0.25 + shift) * p;
            let u = (x / cap, y / cap + TOP);
            let (c, accent) = coverage(&glyphs, u);
            if c <= 0. {
                continue;
            }
            // The swell: rising through "TwilightEcho", easing off through "Nova".
            let swell = if u.0 < crest { 0.68 + 0.32 * u.0 / crest } else { 1. - 0.3 * ((u.0 - crest) / (width - crest)).clamp(0., 1.) };
            let r = p * 0.5 * 0.92 * (c * swell).sqrt();
            if r >= 0.4 {
                dots.push(Dot { x, y, r, accent });
            }
        }
    }
    Print { w, h, dots }
}

thread_local! {
    static PRINTS: RefCell<Vec<(u32, Rc<Print>)>> = const { RefCell::new(Vec::new()) };
}

fn cached(cap: f32) -> Rc<Print> {
    PRINTS.with(|prints| {
        let mut prints = prints.borrow_mut();
        if let Some((_, p)) = prints.iter().find(|(k, _)| *k == cap.to_bits()) {
            return p.clone();
        }
        let p = Rc::new(print(cap));
        prints.push((cap.to_bits(), p.clone()));
        p
    })
}

/// "TwilightEcho Nova" at `cap` pixels a cap height: the name in `ink`, "Nova" in `accent`.
pub(crate) fn wordmark(ink: Hsla, accent: Hsla, cap: f32) -> Canvas<()> {
    let print = cached(cap);
    let (w, h) = (print.w, print.h);
    canvas(
        |_, _, _| (),
        move |b, _, win, _| {
            if !win.content_mask().bounds.intersects(&b.dilate(px(2.))) {
                return;
            }
            win.paint_layer(|win| {
                for d in &print.dots {
                    let side = px(d.r * 2.);
                    let color = if d.accent { accent } else { ink };
                    win.paint_quad(fill(Bounds::new(point(b.origin.x + px(d.x - d.r), b.origin.y + px(d.y - d.r)), size(side, side)), color).corner_radii(px(d.r)));
                }
            });
        },
    )
    .w(px(w))
    .h(px(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(glyphs: &[Glyph], ch: char, nth: usize) -> &Glyph {
        glyphs.iter().filter(|g| g.ch == ch).nth(nth).unwrap()
    }

    #[test]
    fn only_nova_prints_in_accent() {
        let (glyphs, _) = layout();
        let name: String = glyphs.iter().filter(|g| !g.accent).map(|g| g.ch).collect();
        let nova: String = glyphs.iter().filter(|g| g.accent).map(|g| g.ch).collect();
        assert_eq!((name.as_str(), nova.as_str()), ("TwilightEcho", "Nova"));
    }

    #[test]
    fn strokes_print_solid_and_counters_stay_open() {
        let (glyphs, _) = layout();
        let ink = |ch, nth, x: f32, y: f32| coverage(&glyphs, (glyph(&glyphs, ch, nth).x + x, y)).0;
        assert!(ink('l', 0, HW, 0.5) > 0.99, "l's stem");
        assert!(ink('N', 0, HW, 0.5) > 0.99, "N's stem");
        assert!(ink('o', 0, HW, 1. - X / 2.) > 0.99, "o's side");
        for (ch, nth) in [('o', 0), ('o', 1), ('a', 0), ('g', 0)] {
            assert!(ink(ch, nth, X / 2., 1. - X / 2.) < 0.01, "{ch}'s counter");
        }
        assert!(ink('h', 0, X / 2., 0.75) < 0.01, "under h's arch");
        assert!(ink('E', 0, 0.35, 0.3) < 0.01 && ink('E', 0, 0.35, 0.7) < 0.01, "between E's bars");
        assert!(ink('i', 0, HW, 0.22) < 0.01, "between i's dot and stem");
        assert!(ink('g', 0, X - HW - 0.2, 1.06) < 0.01, "inside g's tail");
        assert!(ink('c', 0, X - 0.04, 1. - X / 2.) < 0.01, "c's mouth");
    }

    #[test]
    fn neighbours_never_share_a_dot() {
        let (glyphs, width) = layout();
        for pair in glyphs.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let (x0, x1) = (b.x - 0.3, a.x + a.w + 0.3);
            for i in 0..=((x1 - x0) / 0.01) as usize {
                for j in 0..=((BOTTOM - TOP) / 0.01) as usize {
                    let p = (x0 + i as f32 * 0.01, TOP + j as f32 * 0.01);
                    let both = coverage(std::slice::from_ref(a), p).0 > 0. && coverage(std::slice::from_ref(b), p).0 > 0.;
                    assert!(!both, "{} and {} touch at {p:?}", a.ch, b.ch);
                }
            }
        }
        assert!(coverage(&glyphs, (width + 0.06, 0.6)).0 < 0.01);
        assert!(coverage(&glyphs, (2., TOP - 0.02)).0 < 0.01);
        assert!(coverage(&glyphs, (4., BOTTOM + 0.02)).0 < 0.01);
    }

    #[test]
    fn the_print_fits_its_box() {
        let p = print(20.);
        assert!(!p.dots.is_empty());
        assert!(p.dots.iter().all(|d| d.x - d.r > -1. && d.x + d.r < p.w + 1. && d.y - d.r > -1. && d.y + d.r < p.h + 1.));
    }
}
