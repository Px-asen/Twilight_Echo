//! Cached radial light fields from dynamicIsland.css; animation changes opacity, not pixels.
use gpui::{Hsla, RenderImage};
use image::{Frame, Rgba, RgbaImage};
use std::sync::Arc;

#[derive(Clone, PartialEq)]
pub(super) struct Key {
    pub width: u32,
    pub height: u32,
    pub surface_width: u32,
    pub surface_height: u32,
    pub offset_x: u32,
    pub accent: Hsla,
    pub visualizer: Hsla,
    pub background: Hsla,
    pub text: Hsla,
    pub radius: f32,
    pub loading: bool,
}
pub(super) struct Texture {
    pub key: Key,
    pub image: Arc<RenderImage>,
    pub base: Arc<RenderImage>,
}
impl Texture {
    pub fn new(key: Key) -> Self {
        let a = key.accent.to_rgb();
        let v = key.visualizer.to_rgb();
        let background = key.background.to_rgb();
        let text = key.text.to_rgb();
        let distance = |x: u32, y: u32| {
            let half_x = key.width as f32 * 0.5;
            let half_y = key.height as f32 * 0.5;
            let qx = (x as f32 + 0.5 - half_x).abs() - half_x + key.radius;
            let qy = (y as f32 + 0.5 - half_y).abs() - half_y + key.radius;
            qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - key.radius
        };
        let base = RgbaImage::from_fn(key.width.max(1), key.height.max(1), |x, y| {
            let d = distance(x, y);
            let coverage = (0.5 - d).clamp(0., 1.);
            let along = ((x as f32 + 0.5) * 0.5735764 + (y as f32 + 0.5) * 0.819152)
                / (key.width as f32 * 0.5735764 + key.height as f32 * 0.819152);
            let ba = background.a * (1. - 0.16 * along);
            let border = (1.5 + d).clamp(0., 1.) * (0.08 + 0.92 * 0.09 * 0.92);
            let alpha = border + ba * (1. - border);
            let channel = |b: f32, t: f32| {
                if alpha > 0. {
                    ((t * border + b * ba * (1. - border)) / alpha * 255.).round() as u8
                } else {
                    0
                }
            };
            Rgba([
                channel(background.b, text.b),
                channel(background.g, text.g),
                channel(background.r, text.r),
                (alpha * coverage * 255.).round() as u8,
            ])
        });
        let pixels = RgbaImage::from_fn(key.width.max(1), key.height.max(1), |x, y| {
            let coverage = (0.5 - distance(x, y)).clamp(0., 1.);
            let x = (x as f32 + key.offset_x as f32 + 0.5) / key.surface_width.max(1) as f32;
            let y = (y as f32 + 0.5) / key.surface_height.max(1) as f32;
            let accent_distance = ((x - 0.05) / 0.95).hypot(y / 1.25);
            let aa = (1. - accent_distance / 0.58).max(0.) * if key.loading { 0.16 } else { 0.20 };
            let visualizer_distance = ((x - 1.) / 0.80).hypot((y - 1.) / 1.10);
            let va = if key.loading {
                0.
            } else {
                (1. - visualizer_distance / 0.64).max(0.) * 0.13
            };
            let alpha = aa + va * (1. - aa);
            let mix = |ac: f32, vc: f32| {
                if alpha > 0. {
                    (ac * aa + vc * va * (1. - aa)) / alpha
                } else {
                    0.
                }
            };
            // GPUI's image upload expects unpremultiplied BGRA.
            Rgba([
                (mix(a.b, v.b) * 255.).round() as u8,
                (mix(a.g, v.g) * 255.).round() as u8,
                (mix(a.r, v.r) * 255.).round() as u8,
                (alpha * coverage * 255.).round() as u8,
            ])
        });
        Self {
            key,
            image: Arc::new(RenderImage::new(vec![Frame::new(pixels)])),
            base: Arc::new(RenderImage::new(vec![Frame::new(base)])),
        }
    }
}
