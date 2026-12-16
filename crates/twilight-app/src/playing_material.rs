//! Static playing materials are sampled once off the UI thread, not blurred anew
//! behind every lyric frame. All positions below are in the CSS viewport, so the
//! cover crop and the two radial stops retain their aspect at any window size.
use gpui::RenderImage;
use image::{
    DynamicImage, Frame, Rgba, RgbaImage,
    imageops::{self, FilterType},
};
use std::sync::Arc;
use twilight_gpu_fx::{oklab_to_gamut_srgb, srgb_to_oklab};
use twilight_pages::playing_music::stage::{StaticMaterial, default_cover_bytes};

fn channels(rgb: u32) -> [f32; 3] {
    [
        (rgb >> 16 & 255) as f32,
        (rgb >> 8 & 255) as f32,
        (rgb & 255) as f32,
    ]
}
fn mix(a: [f32; 3], b: [f32; 3], amount: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * amount)
}
fn crop(image: DynamicImage, w: u32, h: u32, zoom: f32, sigma: f32) -> RgbaImage {
    let zw = ((w as f32 * zoom).ceil() as u32).max(w);
    let zh = ((h as f32 * zoom).ceil() as u32).max(h);
    let pixels = image
        .resize_to_fill(zw, zh, FilterType::Triangle)
        .to_rgba8();
    let blurred = if sigma > 0. {
        imageops::fast_blur(&pixels, sigma)
    } else {
        pixels
    };
    imageops::crop_imm(&blurred, (zw - w) / 2, (zh - h) / 2, w, h).to_image()
}
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
// A blurred cover keeps its own hues. A flat dark scrim over it left about a
// quarter of the color and read as gray, so grade in OkLab instead: compress
// lightness into a band white lyrics stay legible on and soft-lift chroma.
fn grade_blurred_cover(rgb: [f32; 3], y: f32) -> [f32; 3] {
    let [l, a, b] = srgb_to_oklab(
        f64::from(rgb[0]) / 255.,
        f64::from(rgb[1]) / 255.,
        f64::from(rgb[2]) / 255.,
    );
    let c = a.hypot(b);
    // Near-neutral pixels stay neutral rather than amplifying stray hue noise.
    let target_c = 0.19 * ((c * 1.45 + 0.02 * smoothstep(0.01, 0.05, c)) / 0.19).tanh();
    let scale = if c > 1e-5 { target_c / c } else { 0. };
    // Slightly deeper under the title bar and the transport controls.
    let y = f64::from(y);
    let shade = 1. - 0.12 * smoothstep(0.55, 1., y) - 0.05 * (1. - smoothstep(0., 0.2, y));
    let l = (0.18 + 0.30 * l + 0.05 * smoothstep(0.04, 0.14, target_c)) * shade;
    oklab_to_gamut_srgb(l, a * scale, b * scale).map(|v| (v * 255.) as f32)
}
fn radial(x: f32, y: f32, cx: f32, cy: f32, stop: f32, w: f32, h: f32) -> f32 {
    let radius = (cx.max(1. - cx) * w).hypot(cy.max(1. - cy) * h) * stop;
    (1. - ((x - cx) * w).hypot((y - cy) * h) / radius).max(0.)
}
// base.css supplies different scrim and accent stacks on the Pure White player.
// Interpolating the two composited stops is premultiplied-alpha interpolation
// over the same background. The upper three gradients share one group opacity.
fn pure_white_solid(base: [f32; 3], accent: [f32; 3], x: f32, y: f32, w: f32, h: f32) -> [f32; 3] {
    let under = mix(base, accent, radial(x, y, 0.5, 0.18, 0.42, w, h) * 0.18);
    let middle = mix(under, [8., 13., 24.], 0.28);
    let scrim = if y < 0.46 {
        mix(mix(under, [5., 10., 18.], 0.18), middle, y / 0.46)
    } else {
        mix(middle, mix(under, [6., 10., 18.], 0.78), (y - 0.46) / 0.54)
    };
    let highlight = mix(
        scrim,
        [255.; 3],
        radial(x, y, 0.72, 0.34, 0.30, w, h) * 0.08,
    );
    let tint = mix(
        highlight,
        accent,
        radial(x, y, 0.22, 0.24, 0.38, w, h) * 0.28,
    );
    let shade = if y < 0.68 {
        0.38 * y / 0.68
    } else {
        0.38 + (0.72 - 0.38) * (y - 0.68) / 0.32
    };
    mix(scrim, mix(tint, [6., 10., 18.], shade), 0.72)
}
pub fn render(k: &StaticMaterial) -> Arc<RenderImage> {
    let (vw, vh) = (k.width.max(1) as f32, k.height.max(1) as f32);
    let scale = (360. / vw.max(vh)).min(1.);
    let w = (vw * scale).round().max(1.) as u32;
    let h = (vh * scale).round().max(1.) as u32;
    let base = channels(k.base);
    let accent = channels(k.accent);
    let image = if k.blurred {
        k.asset
            .as_deref()
            .and_then(crate::cover_accent::read)
            .or_else(|| image::load_from_memory(default_cover_bytes(k.light)).ok())
            .map(|i| crop(i, w, h, 1.06, 58_f32.hypot(10.) * scale))
    } else {
        k.asset
            .as_deref()
            .and_then(crate::cover_accent::read)
            .map(|i| crop(i, w, h, 1., if k.light { 0. } else { 10. * scale }))
    };
    let output = RgbaImage::from_fn(w, h, |i, j| {
        let x = (i as f32 + 0.5) / w as f32;
        let y = (j as f32 + 0.5) / h as f32;
        let mut bg = base;
        if let Some(img) = &image {
            let [r, g, b, a] = img.get_pixel(i, j).0;
            bg = mix(bg, [f32::from(r), f32::from(g), f32::from(b)], f32::from(a) / 255.);
        }
        if k.blurred {
            bg = grade_blurred_cover(bg, y);
        } else if k.light {
            bg = pure_white_solid(bg, accent, x, y, vw, vh);
        } else {
            bg = mix(bg, accent, 0.08);
            let scrim = if y < 0.52 {
                0.72 + (0.74 - 0.72) * y / 0.52
            } else {
                0.74 + (0.78 - 0.74) * (y - 0.52) / 0.48
            };
            bg = mix(bg, [5., 7., 11.], scrim);
            let a = radial(x, y, 0.18, 0.26, 0.42, vw, vh) * 0.22;
            let b = radial(x, y, 0.88, 0.20, 0.26, vw, vh) * 0.12;
            let decorated = mix(mix(bg, [255.; 3], b), accent, a);
            bg = mix(bg, decorated, 0.8);
        }
        // The GPUI render image atlas takes BGRA8, unlike image::open.
        Rgba([
            bg[2].round() as u8,
            bg[1].round() as u8,
            bg[0].round() as u8,
            255,
        ])
    });
    Arc::new(RenderImage::new(vec![Frame::new(output)]))
}

#[cfg(test)]
mod tests {
    use super::grade_blurred_cover;
    use twilight_gpu_fx::relative_luminance;

    fn white_contrast(rgb: [f32; 3]) -> f64 {
        let [r, g, b] = rgb.map(|v| v.round().clamp(0., 255.) as u8);
        1.05 / (relative_luminance(r, g, b) + 0.05)
    }

    #[test]
    fn blurred_cover_keeps_its_hue_under_white_lyrics() {
        // A pale sky cover used to come out as slate gray (46, 61, 79).
        let [r, _, b] = grade_blurred_cover([170., 200., 230.], 0.4);
        assert!(b - r > 70., "pale blue cover lost its hue: {r} .. {b}");
        let [r, g, b] = grade_blurred_cover([128.; 3], 0.4);
        assert!((r - g).abs() < 2. && (g - b).abs() < 2., "gray cover gained a tint");
        for rgb in [[170., 200., 230.], [255.; 3], [240., 210., 40.], [235., 200., 180.], [60., 160., 80.]] {
            for y in [0., 0.5, 1.] {
                let out = grade_blurred_cover(rgb, y);
                assert!(white_contrast(out) >= 4.5, "{rgb:?} at {y} -> {out:?}");
            }
        }
    }
}
