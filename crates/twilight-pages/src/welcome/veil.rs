//! An opaque welcome background independent of the running app's surface materials.
//! The soft lights and accent follow the selected theme, including during setup replay.
use gpui::{Bounds, Hsla, Pixels, Point, Window, fill, point, px, rgb, size};
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use twilight_gpu_fx::backdrop_blur::{BackdropBlurCache, BackdropBlurSurface};

use super::lettering::ramp;

#[derive(Clone, Default)]
pub(super) struct Caches(#[cfg(windows)] BackdropBlurCache);

pub(super) struct Veil<'a> {
    /// 0 reveals the app, 1 covers it completely.
    pub frost: f32,
    /// Strength of the drifting lights.
    pub lights: f32,
    /// Seconds, for the drift.
    pub clock: f32,
    /// 0 on light glass, 1 on dark; anything between while the theme changes.
    pub night: f32,
    pub stops: &'a [[f32; 4]; 12],
    /// A drop of colour spreading through the glass: centre, radius and colour.
    pub dye: Option<(Point<Pixels>, f32, Hsla)>,
}

#[cfg(windows)]
fn blur(w: &mut Window, bounds: Bounds<Pixels>, sigma: f32, saturation: f32, cache: &BackdropBlurCache) {
    if sigma < 0.3 && saturation == 1. {
        return;
    }
    let surface = BackdropBlurSurface::new(sigma * w.scale_factor(), cache.clone())
        .rounded_filter(0., saturation)
        .clamp_to_bounds(true);
    twilight_ui::paint_gpu_surface(w, bounds, Default::default(), Arc::new(surface));
}

pub(super) fn paint(w: &mut Window, bounds: Bounds<Pixels>, veil: Veil, caches: &Caches) {
    #[cfg(unix)]
    let _ = caches;
    let f = veil.frost.clamp(0., 1.);
    if f <= 0.001 {
        return;
    }
    w.paint_transformed_layer(gpui::Point::default(), 1., gpui::Point::default(), |w| {
        let n = veil.night.clamp(0., 1.);
        let tint: Hsla = super::cards::mix(rgb(0xf7f7fa), rgb(0x0d0d12), n).into();
        w.paint_quad(fill(bounds, tint.opacity(f)));
        paint_lights(w, bounds, &veil, f);
        if let Some((at, r, color)) = veil.dye {
            #[cfg(unix)]
            light(w, at, r, color.opacity(f));
            // Stacked discs, softened by the wide pass below into a bloom with no edge.
            #[cfg(windows)]
            for k in 0..9 {
                let rr = r * (1. - k as f32 / 10.);
                if rr > 0.5 {
                    let disc = Bounds::new(point(at.x - px(rr), at.y - px(rr)), size(px(rr * 2.), px(rr * 2.)));
                    w.paint_quad(fill(disc, color.opacity(f / 9.)).corner_radii(px(rr)));
                }
            }
        }
        #[cfg(windows)]
        blur(w, bounds, 30. * f, 1. + 0.06 * f, &caches.0);
    });
}

#[cfg(unix)]
fn light(w: &mut Window, center: Point<Pixels>, radius: f32, color: Hsla) {
    if radius > 0.5 {
        let r = px(radius);
        let rect = Bounds::new(center - point(r, r), size(r * 2., r * 2.));
        w.paint_quad(fill(rect, gpui::radial_light(color)));
    }
}

/// The same drift, palette, and peak opacity on both rendering paths.
fn paint_lights(w: &mut Window, bounds: Bounds<Pixels>, veil: &Veil, f: f32) {
    let strength = veil.lights.clamp(0., 1.) * f;
    if strength <= 0.002 {
        return;
    }
    let (wd, ht) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
    let reach = wd.max(ht);
    let t = veil.clock;
    // Position (as a share of the window), drift phase, ramp position, size.
    let lights = [
        (0.16, 0.22, 0.0, 0.08, 0.50),
        (0.82, 0.18, 1.7, 0.36, 0.44),
        (0.70, 0.86, 3.1, 0.62, 0.52),
        (0.22, 0.80, 4.6, 0.90, 0.42),
    ];
    let n = veil.night.clamp(0., 1.);
    let per_ring = 0.032 - 0.006 * n;
    for (x, y, phase, hue, radius) in lights {
        let cx = bounds.origin.x.as_f32() + wd * (x + 0.07 * (t * 0.11 + phase).sin());
        let cy = bounds.origin.y.as_f32() + ht * (y + 0.06 * (t * 0.083 + phase * 1.3).cos());
        let mut color: Hsla = ramp(veil.stops, hue).into();
        // Muted well below the wordmark's own colours, so the glass reads as a hint of tint.
        color.s *= 0.5;
        color.l *= 1. - 0.18 * n;
        let r0 = reach * radius;
        #[cfg(unix)]
        light(w, point(px(cx), px(cy)), r0, color.opacity(1. - (1. - per_ring * strength).powi(7)));
        #[cfg(windows)]
        for k in 0..7 {
            let r = r0 * (1. - k as f32 / 8.);
            let disc = Bounds::new(point(px(cx - r), px(cy - r)), size(px(r * 2.), px(r * 2.)));
            w.paint_quad(fill(disc, color.opacity(per_ring * strength)).corner_radii(px(r)));
        }
    }
}
