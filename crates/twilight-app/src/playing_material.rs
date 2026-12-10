//! Static playing materials are sampled once off the UI thread, not blurred anew
//! behind every lyric frame. All positions below are in the CSS viewport, so the
//! cover crop and the two radial stops retain their aspect at any window size.
use gpui::RenderImage;
use image::{
    DynamicImage, Frame, Rgba, RgbaImage,
    imageops::{self, FilterType},
};
use std::sync::Arc;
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
            let mut rgb = [f32::from(r), f32::from(g), f32::from(b)];
            if k.blurred {
                let l = rgb[0] * 0.213 + rgb[1] * 0.715 + rgb[2] * 0.072;
                let (saturation, brightness) = if k.light { (1.22, 0.52) } else { (1.32, 1.) };
                rgb = rgb.map(|v| ((l + (v - l) * saturation) * brightness).clamp(0., 255.));
            }
            bg = mix(bg, rgb, f32::from(a) / 255.);
        }
        if k.light && !k.blurred {
            bg = pure_white_solid(bg, accent, x, y, vw, vh);
        } else {
            bg = mix(bg, accent, 0.08);
            let scrim = if y < 0.52 {
                0.72 + (0.74 - 0.72) * y / 0.52
            } else {
                0.74 + (0.78 - 0.74) * (y - 0.52) / 0.48
            };
            bg = mix(bg, [5., 7., 11.], scrim);
            if k.blurred && !k.light {
                // CSS dark-cover correction: a flat tint rather than two visible rings.
                bg = mix(bg, mix(accent, [255.; 3], 0.015 / 0.055), 0.055 * 0.8);
            } else {
                let a = radial(x, y, 0.18, 0.26, 0.42, vw, vh) * 0.22;
                let b = radial(x, y, 0.88, 0.20, 0.26, vw, vh) * 0.12;
                let decorated = mix(mix(bg, [255.; 3], b), accent, a);
                bg = mix(bg, decorated, 0.8);
            }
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
