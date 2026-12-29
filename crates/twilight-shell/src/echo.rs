//! Print geometry and interruptible Echo motion shared by search and the library.
use gpui::{App, Canvas, ElementId, Entity, Hsla, PathBuilder, Rgba, Window, canvas, point, prelude::*, px};
use std::{
    cell::Cell,
    f32::consts::{PI, TAU},
    rc::Rc,
    time::Instant,
};

pub const HEI: &str = "MiSans";
pub const NUM: &str = "Inter";
pub const MONO: &str = "Twilight Deck Mono";
pub const HOVER_SECS: f32 = 0.26;
pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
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

pub fn hex(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

/// Resolve the layout against this window's theme, including local previews.
pub fn nova(window: &Window, cx: &App) -> bool {
    !twilight_ui::classic_frontend(cx)
        && twilight_ui::ActiveThemeState::for_window(window, cx)
            .is_some_and(twilight_ui::ActiveThemeState::supports_nova_layout)
}

pub fn expo(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t >= 1. { 1. } else { 1. - 2f32.powf(-10. * t) }
}
pub fn quart(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(4)
}
pub fn cubic_io(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}
/// Ease-out with a small overshoot, for dots and chips that pop into place.
pub fn back(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let (c1, c3) = (1.70158, 2.70158);
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}

/// Shared motion switches for one render pass.
#[derive(Clone)]
pub struct Mo {
    pub on: bool,
    /// Seconds since this home was entered.
    pub enter: f32,
    /// Free-running clock for loops.
    pub clock: f32,
    pub vh: f32,
    pub want: Rc<Cell<bool>>,
}

impl Mo {
    pub fn entrance(id: impl Into<ElementId>, enabled: bool, w: &mut Window, cx: &mut App) -> Self {
        let start = *w.use_keyed_state(id, cx, |_, _| Instant::now()).read(cx);
        let on = enabled && !cx.reduce_motion();
        // The look's pace runs the whole page faster or slower; turning the
        // entrance off starts every page already settled.
        let clock = start.elapsed().as_secs_f32() * twilight_ui::nova::pace();
        Self {
            on,
            clock,
            enter: if on && twilight_ui::nova::entrance() { clock } else { 100. },
            vh: w.viewport_size().height.as_f32(),
            want: Rc::new(Cell::new(false)),
        }
    }

    /// The clock for ambient loops (spinning records, drifting fields); holds
    /// still when the look turns ambient motion off.
    pub fn loop_clock(&self) -> f32 {
        if twilight_ui::nova::ambient() { self.clock } else { 0. }
    }

    pub fn schedule(&self, w: &mut Window) {
        if self.on && self.want.get() {
            w.request_animation_frame();
        }
    }

    pub fn beat(&self, t: Option<f32>) -> Beat {
        Beat {
            t: if self.on { t } else { Some(1e4) },
            want: self.want.clone(),
        }
    }
}

/// A local timeline: `t` is seconds since it started, `None` while it has not started.
#[derive(Clone)]
pub struct Beat {
    pub t: Option<f32>,
    pub want: Rc<Cell<bool>>,
}

impl Beat {
    pub fn lin(&self, delay: f32, dur: f32) -> f32 {
        let Some(t) = self.t else { return 0. };
        let x = ((t - delay) / dur).clamp(0., 1.);
        if x < 1. {
            self.want.set(true);
        }
        x
    }
    pub fn out(&self, delay: f32, dur: f32) -> f32 {
        expo(self.lin(delay, dur))
    }
}

pub struct Hover {
    pub over: bool,
    pub from: f32,
    pub to: f32,
    pub at: Instant,
}

pub fn hover(key: impl Into<ElementId>, mo: &Mo, w: &mut Window, cx: &mut App) -> (Entity<Hover>, f32) {
    let state = w.use_keyed_state(key, cx, |_, _| Hover {
        over: false,
        from: 0.,
        to: 0.,
        at: Instant::now(),
    });
    let touch = w.last_input_was_touch();
    let on = mo.on;
    let secs = twilight_ui::nova::secs(HOVER_SECS);
    let (value, moving) = state.update(cx, |s, _| {
        let sample = |s: &Hover| s.from + (s.to - s.from) * quart(s.at.elapsed().as_secs_f32() / secs);
        let target = if s.over && !touch { 1. } else { 0. };
        if target != s.to {
            s.from = sample(s);
            s.to = target;
            s.at = Instant::now();
        }
        if !on {
            return (s.to, false);
        }
        (sample(s), s.at.elapsed().as_secs_f32() < secs && s.from != s.to)
    });
    if moving {
        mo.want.set(true);
    }
    (state, value)
}

pub fn track_hover(state: &Entity<Hover>) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |over, _, cx| {
        state.update(cx, |s, cx| {
            if s.over != *over {
                s.over = *over;
                // use_keyed_state notifies its owning view, leaving unrelated chrome cached.
                cx.notify();
            }
        });
    }
}

/// A value easing towards `target` over `dur` seconds whenever the target changes.
pub struct Glide {
    pub from: f32,
    pub to: f32,
    pub at: Instant,
}

pub fn glide(key: impl Into<ElementId>, target: f32, dur: f32, mo: &Mo, w: &mut Window, cx: &mut App) -> f32 {
    let state = w.use_keyed_state(key, cx, |_, _| Glide {
        from: target,
        to: target,
        at: Instant::now(),
    });
    let on = mo.on;
    let dur = twilight_ui::nova::secs(dur);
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
        mo.want.set(true);
    }
    v
}

pub type Pts = Vec<(f32, f32)>;

pub fn circle_pts(cx: f32, cy: f32, r: f32, n: usize) -> Pts {
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * TAU;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Points along an arc from `a0` to `a1` (radians, clockwise on screen).
pub fn arc_pts(cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Pts {
    let n = (((a1 - a0).abs() / TAU) * 120.).ceil().max(2.) as usize;
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Whether a dot of radius `r` at `x`, `y` stays inside the rounded corners of a `w`×`h` card.
/// Straight edges are left to the card's clip, so dots there bleed off like a print.
pub fn clear_of_corners(x: f32, y: f32, r: f32, w: f32, h: f32, radius: f32) -> bool {
    let qx = if x < radius {
        radius - x
    } else if x > w - radius {
        x - (w - radius)
    } else {
        0.
    };
    let qy = if y < radius {
        radius - y
    } else if y > h - radius {
        y - (h - radius)
    } else {
        0.
    };
    qx <= 0. || qy <= 0. || (qx * qx + qy * qy).sqrt() + r <= radius
}

pub fn fill_polys(w: &mut Window, origin: (f32, f32), polys: &[Pts], color: Hsla) {
    if color.a <= 0.002 {
        return;
    }
    let mut pb = PathBuilder::fill();
    let mut any = false;
    for poly in polys.iter().filter(|p| p.len() >= 3) {
        let pts: Vec<_> = poly
            .iter()
            .map(|(x, y)| point(px(origin.0 + x), px(origin.1 + y)))
            .collect();
        pb.add_polygon(&pts, true);
        any = true;
    }
    if any && let Ok(path) = pb.build() {
        w.paint_path(path, color);
    }
}

pub fn stroke_line(w: &mut Window, origin: (f32, f32), pts: &[(f32, f32)], closed: bool, width: f32, color: Hsla) {
    if color.a <= 0.002 || pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::stroke(px(width));
    let pts: Vec<_> = pts
        .iter()
        .map(|(x, y)| point(px(origin.0 + x), px(origin.1 + y)))
        .collect();
    pb.add_polygon(&pts, closed);
    if let Ok(path) = pb.build() {
        w.paint_path(path, color);
    }
}

pub fn dot(w: &mut Window, origin: (f32, f32), c: (f32, f32), r: f32, color: Hsla) {
    if r > 0.05 && color.a > 0.002 {
        let d = r * 2.;
        w.paint_quad(
            gpui::fill(
                gpui::Bounds::new(
                    point(px(origin.0 + c.0 - r), px(origin.1 + c.1 - r)),
                    gpui::size(px(d), px(d)),
                ),
                color,
            )
            .corner_radii(px(r)),
        );
    }
}

pub fn stroke_ring(w: &mut Window, origin: (f32, f32), c: (f32, f32), r: f32, width: f32, color: Hsla) {
    if r > 0.05 && width > 0.05 && color.a > 0.002 {
        let outer_r = r + width * 0.5;
        let d = outer_r * 2.;
        w.paint_quad(
            gpui::outline(
                gpui::Bounds::new(
                    point(px(origin.0 + c.0 - outer_r), px(origin.1 + c.1 - outer_r)),
                    gpui::size(px(d), px(d)),
                ),
                color,
                gpui::BorderStyle::Solid,
            )
            .corner_radii(px(outer_r))
            .border_widths(px(width)),
        );
    }
}

/// A thin arrow pointing right: a hairline shaft and an open head.
pub fn arrow(color: Hsla, width: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let y = bh / 2.;
            let head = bh * 0.42;
            stroke_line(w, o, &[(0.5, y), (bw - 1., y)], false, width, color);
            stroke_line(
                w,
                o,
                &[(bw - 1. - head, y - head), (bw - 1., y), (bw - 1. - head, y + head)],
                false,
                width,
                color,
            );
        },
    )
}

/// The page's small marks, one shape per role: a disc, a half disc, a quarter disc and a ring.
/// They key the figures and section headings to the colours of the stage.
pub fn glyph(kind: usize, color: Hsla, side: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side;
            match kind % 4 {
                0 => dot(w, o, (s / 2., s / 2.), s / 2., color),
                1 => fill_polys(w, o, &[arc_pts(s / 2., s * 0.78, s / 2., PI, TAU)], color),
                2 => {
                    let mut p = vec![(0., s)];
                    p.extend(arc_pts(0., s, s, -PI / 2., 0.));
                    fill_polys(w, o, &[p], color);
                }
                _ => stroke_ring(w, o, (s / 2., s / 2.), s / 2. - 1.4, 2.8, color),
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}
