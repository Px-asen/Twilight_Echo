//! Two reusable Gaussian alpha masks and a fixed halo. Drifting the discs only
//! changes the image quads; it never rasterizes another texture per frame.
use gpui::{prelude::*, *};
use image::{Frame, GrayImage, Luma, Rgba, RgbaImage};
use std::sync::{Arc, OnceLock};
const STEP: f32 = 8.;
fn mask(radius: f32) -> GrayImage {
    let sigma = 110. / STEP;
    let half = (radius / STEP + 3.75 * sigma).ceil();
    let source = GrayImage::from_fn((half * 2. + 1.) as u32, (half * 2. + 1.) as u32, |x, y| {
        let d = (x as f32 - half).hypot(y as f32 - half);
        Luma([((radius / STEP + 0.5 - d).clamp(0., 1.) * 255.).round() as u8])
    });
    image::imageops::blur(&source, sigma)
}

#[cfg(test)]
mod tests {
    use super::Sky;
    use std::sync::Arc;

    #[test]
    fn masks_are_ready_immediately_and_motion_reuses_textures() {
        let mut cache = None;
        let colors = [gpui::rgb(0x2563eb).into(), gpui::rgb(0x93c5fd).into()];
        let _ = Sky::render(&mut cache, 1200., 760., colors, [[0., 0., 1., 1., 0.]; 2]);
        let images = cache.as_ref().unwrap().images.clone();
        for image in &images {
            let pixels = image.as_bytes(0).unwrap();
            assert!(pixels.chunks_exact(4).any(|p| p[3] > 10));
            assert_eq!(pixels[3], 0, "blurred texture must fade at its boundary");
        }
        assert!(images[1].as_bytes(0).unwrap()[2] > images[0].as_bytes(0).unwrap()[2]);
        let _ = Sky::render(&mut cache, 900., 600., colors, [[20., -12., 1.1, 0.9, 0.]; 2]);
        for (before, after) in images.iter().zip(&cache.as_ref().unwrap().images) {
            assert!(Arc::ptr_eq(before, after), "resize and motion must reuse masks");
        }
        let _ = Sky::render(&mut cache, 900., 600., [gpui::rgb(0xc06020).into(); 2], [[0., 0., 1., 1., 0.]; 2]);
        assert!(!Arc::ptr_eq(&images[0], &cache.as_ref().unwrap().images[0]));
    }
}
fn tint(mask: &GrayImage, c: Hsla, strength: f32) -> Arc<RenderImage> {
    let c = c.to_rgb();
    let rgb = [c.b, c.g, c.r].map(|f| (f * 255.).round() as u8);
    Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::from_fn(
        mask.width(),
        mask.height(),
        |x, y| {
            Rgba([
                rgb[0],
                rgb[1],
                rgb[2],
                (mask.get_pixel(x, y)[0] as f32 * strength * c.a).round() as u8,
            ])
        },
    ))]))
}
pub(super) struct Sky {
    key: [Hsla; 2],
    images: [Arc<RenderImage>; 3],
    sides: [f32; 2],
}
impl Sky {
    pub fn render(
        cache: &mut Option<Self>,
        width: f32,
        height: f32,
        colors: [Hsla; 2],
        poses: [[f32; 5]; 2],
    ) -> Div {
        if cache.as_ref().is_none_or(|s| s.key != colors) {
            static MASKS: OnceLock<[GrayImage; 3]> = OnceLock::new();
            let m = MASKS.get_or_init(|| {
                [
                    mask(260.),
                    mask(210.),
                    GrayImage::from_fn(192, 192, |x, y| {
                        let d = ((x as f32 + 0.5) / 96. - 1.).hypot((y as f32 + 0.5) / 96. - 1.);
                        Luma([((1. - d).clamp(0., 1.) * 255.).round() as u8])
                    }),
                ]
            });
            *cache = Some(Self {
                key: colors,
                images: [
                    tint(&m[0], colors[0], 0.18),
                    tint(&m[1], colors[1], 0.20),
                    tint(&m[2], colors[0], 0.07),
                ],
                sides: [m[0].width() as f32 * STEP, m[1].width() as f32 * STEP],
            });
        }
        let s = cache.as_ref().unwrap();
        let image = |i: usize, cx: f32, cy: f32, w: f32, h: f32| {
            img(ImageSource::Render(s.images[i].clone()))
                .absolute()
                .left(px(cx - w * 0.5))
                .top(px(cy - h * 0.5))
                .w(px(w))
                .h(px(h))
                .object_fit(ObjectFit::Fill)
        };
        let mut layer = div().absolute().inset_0().overflow_hidden();
        for (i, (x, y)) in [(width - 140., 80.), (90., height - 50.)]
            .into_iter()
            .enumerate()
        {
            let [dx, dy, sx, sy, _] = poses[i];
            layer = layer.child(image(i, x + dx, y + dy, s.sides[i] * sx, s.sides[i] * sy));
        }
        layer.child(image(
            2,
            width * 0.5,
            height * 0.308,
            width * 1.244,
            height * 1.54,
        ))
    }
}
