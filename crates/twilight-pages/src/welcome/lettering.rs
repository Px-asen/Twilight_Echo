//! The handwritten wordmark. `resources/welcome/lettering.json` holds the artwork traced into
//! pen strokes in writing order (`twilight-gpu-fx/examples/bake_lettering.rs`): each stroke
//! starts at `at` on a timeline measured in drawn length, so the pen moves at an even pace and
//! lifts between letters the way a hand would.
use gpui::{Bounds, PathBuilder, Pixels, Point, Window, fill, point, px, size};
use std::sync::OnceLock;
#[cfg(windows)]
use twilight_gpu_fx::lettering_ink::{LetteringInk, LetteringInkSurface};

#[derive(serde::Deserialize)]
struct Raw {
    size: [f32; 2],
    duration: f32,
    stops: Vec<[f32; 4]>,
    strokes: Vec<RawStroke>,
}

#[derive(serde::Deserialize)]
struct RawStroke {
    at: f32,
    nib: f32,
    points: Vec<f32>,
}

pub(super) struct Stroke {
    pub at: f32,
    pub nib: f32,
    points: Vec<[f32; 2]>,
    /// Drawn length at each point.
    reach: Vec<f32>,
}

impl Stroke {
    fn length(&self) -> f32 {
        self.reach.last().copied().unwrap_or(0.)
    }
    fn is_dot(&self) -> bool {
        self.points.len() == 1
    }
}

pub(super) struct Lettering {
    /// Width and height of the ink box in source units.
    pub size: [f32; 2],
    /// Timeline length, in drawn source units.
    pub duration: f32,
    /// Ramp across the artwork: red, green, blue and position.
    pub stops: [[f32; 4]; 12],
    pub strokes: Vec<Stroke>,
}

pub(super) fn lettering() -> &'static Lettering {
    static LETTERING: OnceLock<Lettering> = OnceLock::new();
    LETTERING.get_or_init(|| parse(include_str!("../../../../resources/welcome/lettering.json")))
}

fn parse(json: &str) -> Lettering {
    let raw: Raw = serde_json::from_str(json).expect("bundled lettering is valid");
    let mut stops = [[1.; 4]; 12];
    for (slot, s) in stops.iter_mut().zip(&raw.stops) {
        *slot = [s[1], s[2], s[3], s[0]];
    }
    let strokes = raw
        .strokes
        .into_iter()
        .map(|s| {
            let points: Vec<[f32; 2]> = s.points.chunks_exact(2).map(|p| [p[0], p[1]]).collect();
            let mut reach = Vec::with_capacity(points.len());
            let mut total = 0.;
            for (i, p) in points.iter().enumerate() {
                if i > 0 {
                    let q = points[i - 1];
                    total += (p[0] - q[0]).hypot(p[1] - q[1]);
                }
                reach.push(total);
            }
            Stroke { at: s.at, nib: s.nib, points, reach }
        })
        .collect();
    Lettering { size: raw.size, duration: raw.duration, stops, strokes }
}

/// Everything about one frame of the wordmark except where the pen is.
#[derive(Clone, Copy)]
pub(super) struct Look {
    /// Top-left corner of the ink box and logical pixels per source unit.
    pub origin: Point<Pixels>,
    pub scale: f32,
    pub stops: [[f32; 4]; 12],
    pub halo: f32,
    pub halo_white: f32,
    pub nib_light: f32,
    /// Glint centre across the box and strength.
    pub sheen: (f32, f32),
    pub opacity: f32,
}

const DOT_POP: f32 = 0.07;

fn back_out(t: f32) -> f32 {
    let t = t.clamp(0., 1.) - 1.;
    let c = 1.9;
    1. + (c + 1.) * t * t * t + c * t * t
}

/// Paints the wordmark written up to `pen` (source units along the timeline).
pub(super) fn paint(w: &mut Window, look: Look, pen: f32) {
    let l = lettering();
    if look.opacity <= 0.002 || pen <= 0. {
        return;
    }
    let at = |p: [f32; 2]| look.origin + point(px(p[0] * look.scale), px(p[1] * look.scale));
    let mut paths = Vec::new();
    let mut dots = Vec::new();
    let mut tip: Option<(Point<Pixels>, f32)> = None;
    for s in &l.strokes {
        let drawn = pen - s.at;
        if drawn <= 0. {
            continue;
        }
        if s.is_dot() {
            let pop = back_out(drawn / (l.duration * DOT_POP));
            dots.push((at(s.points[0]), s.nib * look.scale * pop));
            continue;
        }
        let length = s.length();
        let mut path = PathBuilder::stroke(px(s.nib * 2. * look.scale)).with_style(gpui::PathStyle::Stroke(
            gpui::StrokeOptions {
                line_width: s.nib * 2. * look.scale,
                line_cap: gpui::LineCap::Round,
                line_join: gpui::LineJoin::Round,
                miter_limit: 4.,
            },
        ));
        path.move_to(at(s.points[0]));
        let mut end = s.points[0];
        for i in 1..s.points.len() {
            let (a, b) = (s.points[i - 1], s.points[i]);
            if s.reach[i] <= drawn {
                end = b;
                path.line_to(at(b));
                continue;
            }
            let span = (s.reach[i] - s.reach[i - 1]).max(1e-4);
            let f = ((drawn - s.reach[i - 1]) / span).clamp(0., 1.);
            end = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
            path.line_to(at(end));
            break;
        }
        if drawn < length {
            // The newest stroke still being written carries the light.
            if tip.is_none_or(|(_, t)| s.at >= t) {
                tip = Some((at(end), s.at));
            }
        }
        if drawn < 0.5 {
            // A zero-length subpath strokes nothing; show the nib touching down instead.
            dots.push((at(s.points[0]), s.nib * look.scale * (drawn / 0.5)));
            continue;
        }
        if let Ok(path) = path.build() {
            #[cfg(windows)]
            paths.push(path);
            #[cfg(unix)]
            {
                let count = s.reach.partition_point(|&distance| distance <= drawn);
                paths.push((path, &s.points[..count], end));
            }
        }
    }

    let nib = l.strokes.iter().map(|s| s.nib).fold(0., f32::max) * look.scale;
    let halo_radius = (nib * 3.2).max(6.);
    #[cfg(unix)]
    paint_ink(w, look, paths, dots, tip.map(|(p, _)| p), halo_radius);
    #[cfg(windows)]
    {
    let sf = w.scale_factor();
    let ink_box = Bounds::new(look.origin, size(px(l.size[0] * look.scale), px(l.size[1] * look.scale)));
    let area = ink_box.dilate(px(halo_radius + nib + 6.));
    let tip_px = tip.map_or([0.; 4], |(p, _)| {
        [p.x.as_f32() * sf, p.y.as_f32() * sf, look.nib_light, nib * 3.4 * sf]
    });
    let [begin, end] = LetteringInkSurface::pair(LetteringInk {
        ink_box: [
            ink_box.origin.x.as_f32() * sf,
            ink_box.origin.y.as_f32() * sf,
            ink_box.size.width.as_f32() * sf,
            ink_box.size.height.as_f32() * sf,
        ],
        tip: tip_px,
        sheen: [look.sheen.0, 0.085, look.sheen.1, l.size[1] / l.size[0] * 1.35],
        glow: [look.halo, halo_radius * sf, look.halo_white],
        stops: look.stops,
        opacity: look.opacity,
    });
    let white = gpui::white();
    w.paint_transformed_layer(Point::default(), 1., Point::default(), |w| {
        twilight_ui::paint_gpu_surface(w, area, Default::default(), begin);
        for path in paths {
            w.paint_path(path, white);
        }
        for (c, r) in dots {
            if r > 0.05 {
                let r = px(r);
                w.paint_quad(fill(Bounds::new(c - point(r, r), size(r * 2., r * 2.)), white).corner_radii(r));
            }
        }
        twilight_ui::paint_gpu_surface(w, area, Default::default(), end);
    });
    }
}

#[cfg(unix)]
fn paint_ink(
    w: &mut Window,
    look: Look,
    paths: Vec<(gpui::Path, &[[f32; 2]], [f32; 2])>,
    dots: Vec<(Point<Pixels>, f32)>,
    tip: Option<Point<Pixels>>,
    radius: f32,
) {
    use gpui::{Rgba, linear_color_stop, linear_gradient, radial_light};
    let [width, height] = lettering().size;
    let at = |[x, y]: [f32; 2]| look.origin + point(px(x * look.scale), px(y * look.scale));
    let local = |p: Point<Pixels>| {
        let delta = p - look.origin;
        [delta.x.as_f32() / look.scale, delta.y.as_f32() / look.scale]
    };
    let whiten = |mut color: Rgba, amount: f32| {
        for c in [&mut color.r, &mut color.g, &mut color.b] {
            *c += (1. - *c) * amount.clamp(0., 1.);
        }
        color
    };
    let ink = |[x, y]: [f32; 2]| {
        let (u, v) = (x / width, y / height - 0.5);
        let lean = u - look.sheen.0 + v * height / width * 1.35;
        let band = look.sheen.1 * (-(lean / 0.085).powi(2)).exp();
        whiten(ramp(&look.stops, u + v * 0.07), band).opacity(look.opacity)
    };
    let glow = |w: &mut Window, p: Point<Pixels>, r: f32, alpha: f32| {
        let color = whiten(ramp(&look.stops, local(p)[0] / width), look.halo_white);
        let r = px(r);
        let rect = Bounds::new(p - point(r, r), size(r * 2., r * 2.));
        w.paint_quad(fill(rect, radial_light(color.opacity(look.opacity * alpha))));
    };
    // Deposit light at regular screen-space intervals, independent of how densely
    // the source stroke was traced. All glow precedes the crisp path coverage.
    if look.halo > 0.001 {
        for (_, points, end) in &paths {
            let mut a = at(points[0]);
            let mut next = 0.;
            for b in points.iter().skip(1).chain(std::iter::once(end)).copied().map(at) {
                let delta = b - a;
                let length = delta.x.as_f32().hypot(delta.y.as_f32());
                while next < length {
                    glow(w, a + delta * (next / length), radius * 1.6, look.halo * 0.16);
                    next += radius;
                }
                next -= length;
                a = b;
            }
        }
        for &(p, _) in &dots {
            glow(w, p, radius * 1.6, look.halo * 0.16);
        }
    }
    for (path, points, end) in paths {
        let (mut left, mut right) = (end, end);
        for &p in points {
            if p[0] < left[0] { left = p; }
            if p[0] > right[0] { right = p; }
        }
        w.paint_path(path, linear_gradient(90., linear_color_stop(ink(left), 0.), linear_color_stop(ink(right), 1.)));
    }
    for (p, r) in dots {
        if r > 0.05 {
            let r = px(r);
            let rect = Bounds::new(p - point(r, r), size(r * 2., r * 2.));
            w.paint_quad(fill(rect, ink(local(p))).corner_radii(r));
        }
    }
    if let Some(p) = tip.filter(|_| look.nib_light > 0.) {
        glow(w, p, radius * 2., look.nib_light * 0.5);
        let r = px(radius);
        let rect = Bounds::new(p - point(r, r), size(r * 2., r * 2.));
        w.paint_quad(fill(rect, radial_light(gpui::white().opacity(look.nib_light * 0.55 * look.opacity))));
    }
}

/// The ramp, adjusted for the theme: pastel on dark glass, deeper and richer on light glass so
/// the word keeps its contrast.
pub(super) fn themed_stops(dark: bool) -> [[f32; 4]; 12] {
    let mut stops = lettering().stops;
    if !dark {
        for s in &mut stops {
            let [l, a, b] = twilight_gpu_fx::color::srgb_to_oklab(s[0] as f64, s[1] as f64, s[2] as f64);
            let [r, g, bl] = twilight_gpu_fx::color::oklab_to_gamut_srgb(l * 0.8 - 0.02, a * 1.75, b * 1.75);
            *s = [r as f32, g as f32, bl as f32, s[3]];
        }
    }
    stops
}

/// The ramp colour at `x` across the artwork, for the rest of the screen to borrow.
pub(super) fn ramp(stops: &[[f32; 4]; 12], x: f32) -> gpui::Rgba {
    let mut c = [stops[0][0], stops[0][1], stops[0][2]];
    for i in 1..12 {
        let span = (stops[i][3] - stops[i - 1][3]).max(1e-4);
        let f = ((x - stops[i - 1][3]) / span).clamp(0., 1.);
        for k in 0..3 {
            c[k] += (stops[i][k] - c[k]) * f;
        }
    }
    gpui::Rgba { r: c[0], g: c[1], b: c[2], a: 1. }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_strokes_are_ordered_left_to_right_and_fit_the_timeline() {
        let l = lettering();
        assert!(l.strokes.len() > 10 && l.duration > 1000.);
        let first = l.strokes.iter().min_by(|a, b| a.at.total_cmp(&b.at)).unwrap();
        let last = l.strokes.iter().max_by(|a, b| (a.at + a.length()).total_cmp(&(b.at + b.length()))).unwrap();
        assert!(first.points[0][0] < l.size[0] * 0.1);
        assert!(last.points.iter().any(|p| p[0] > l.size[0] * 0.8));
        for s in &l.strokes {
            assert!(s.at + s.length() <= l.duration + 1.);
            assert!(s.points.iter().all(|p| p[0] >= -20. && p[0] <= l.size[0] + 20. && p[1] >= -20. && p[1] <= l.size[1] + 20.));
        }
        assert!(l.stops.windows(2).all(|w| w[0][3] < w[1][3]));
    }

    #[test]
    fn ramp_ends_at_its_outer_stops_and_light_glass_deepens_it() {
        let l = lettering();
        let start = ramp(&l.stops, -1.);
        assert!((start.r - l.stops[0][0]).abs() < 1e-5);
        let end = ramp(&l.stops, 2.);
        assert!((end.b - l.stops[11][2]).abs() < 1e-5);
        let light = themed_stops(false);
        let lum = |s: &[f32; 4]| 0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2];
        assert!(light.iter().zip(l.stops.iter()).all(|(d, p)| lum(d) < lum(p)));
    }
}
