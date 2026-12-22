//! Cached texture primitives shared by the Metal and Vulkan GPUI backends.
use gpui::{Bounds, Corners, Pixels, RenderImage, Window, point, px, size};
use image::{Frame, Rgba, RgbaImage};
use std::sync::Arc;

pub(crate) mod liquid_glass;

pub(crate) fn texture(mut rgba: RgbaImage) -> Arc<RenderImage> {
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(rgba)]))
}

pub(crate) fn disk(color: [f32; 4], density: impl Fn(f32) -> f32) -> Arc<RenderImage> {
    const SIDE: u32 = 256;
    let [r, g, b, a] = color.map(|v| v * 255.);
    let axis = |x: u32| (x as f32 + 0.5) * (2. / SIDE as f32) - 1.;
    texture(RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let d = (axis(x).powi(2) + axis(y).powi(2)).sqrt();
        let coverage = if d < 1. { density(d) } else { 0. };
        Rgba([r as u8, g as u8, b as u8, (a * coverage).round() as u8])
    }))
}

pub(crate) fn paint_disk(
    w: &mut Window, clip: Bounds<Pixels>, corners: Corners<Pixels>, image: &Arc<RenderImage>,
    [x, y]: [f32; 2], radius: f32, opacity: f32,
) {
    let origin = clip.origin + point(px(x - radius), px(y - radius));
    let side = px(radius * 2.);
    let rect = Bounds::new(origin, size(side, side));
    w.with_element_opacity(Some(opacity), |w| {
        if let Err(error) = w.paint_image_subpixel(clip, rect, corners, image.clone(), 0, false) {
            tracing::warn!(%error, "radial texture upload failed");
        }
    });
}
