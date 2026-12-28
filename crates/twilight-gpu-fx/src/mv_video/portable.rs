use super::*;
use gpui::{Bounds, Corners, Pixels, RenderImage, Window, point, size};
fn convert(frame: &MvDecodedPixels, max_height: u32) -> Option<Arc<RenderImage>> {
    let pixels = match frame {
        MvDecodedPixels::Rgba(f) => {
            let len = (f.width as usize)
                .checked_mul(f.height as usize)?
                .checked_mul(4)?;
            let mut data =
                image::RgbaImage::from_raw(f.width, f.height, f.pixels.get(..len)?.to_vec())?;
            if !f.is_bgra {
                for pixel in data.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
            }
            data
        }
        MvDecodedPixels::Nv12(f) | MvDecodedPixels::ProfiledNv12(f, _) => {
            if f.width % 2 != 0
                || f.height % 2 != 0
                || f.y_stride < f.width
                || f.uv_stride < f.width
                || f.y_plane.len() < f.y_stride as usize * f.height as usize
                || f.uv_plane.len() < f.uv_stride as usize * (f.height / 2) as usize
            {
                return None;
            }
            let (matrix, full) = match frame {
                MvDecodedPixels::ProfiledNv12(_, profile) => (profile.matrix, profile.full_range),
                _ => (f.color_space, false),
            };
            let (kr, kb) = match matrix {
                SurfaceColorSpace::Bt601 => (0.299, 0.114),
                _ => (0.2126, 0.0722),
            };
            image::RgbaImage::from_fn(f.width, f.height, |x, y| {
                let i = y as usize * f.y_stride as usize + x as usize;
                let j = (y / 2) as usize * f.uv_stride as usize + (x & !1) as usize;
                let l = f.y_plane[i] as f32;
                let l = if full { l } else { (l - 16.) * (255. / 219.) };
                let scale = if full { 1. } else { 255. / 224. };
                let b = l + 2. * (1. - kb) * (f.uv_plane[j] as f32 - 128.) * scale;
                let r = l + 2. * (1. - kr) * (f.uv_plane[j + 1] as f32 - 128.) * scale;
                let g = (l - kr * r - kb * b) / (1. - kr - kb);
                image::Rgba([b.round() as u8, g.round() as u8, r.round() as u8, 255])
            })
        }
    };
    let pixels = if max_height > 0 && max_height < pixels.height() {
        let width = (pixels.width() as f32 * max_height as f32 / pixels.height() as f32)
            .round()
            .max(1.) as u32;
        image::imageops::thumbnail(&pixels, width, max_height)
    } else {
        pixels
    };
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

impl MvVideoSurface {
    /// Gives the uploaded picture back when the surface leaves the interface for good.
    pub fn release(&self, cx: &mut gpui::App) {
        if let Some((_, _, image)) = self.texture.lock().take() {
            cx.drop_image(image, None);
        }
    }
    fn draw(
        &self,
        w: &mut Window,
        bounds: Bounds<Pixels>,
        corners: Corners<Pixels>,
        mode: MvDisplayMode,
        alpha: f32,
        layout: Option<WallpaperPresentation>,
    ) {
        let Some(frame) = self.frame.lock().clone() else {
            return;
        };
        let (width, height, opacity, uv, span) = match &frame {
            MvDecodedPixels::Rgba(f) => (f.width, f.height, f.opacity, f.uv_origin, f.uv_size),
            MvDecodedPixels::Nv12(f) | MvDecodedPixels::ProfiledNv12(f, _) => {
                (f.width, f.height, f.opacity, f.uv_origin, f.uv_size)
            }
        };
        if width == 0
            || height == 0
            || span.iter().any(|s| !s.is_finite() || *s <= 0.)
            || bounds.is_empty()
        {
            return;
        }
        let video = [
            (width as f32 * span[0]).max(1.),
            (height as f32 * span[1]).max(1.),
        ];
        let placement = presentation_layout(
            [bounds.size.width.as_f32(), bounds.size.height.as_f32()],
            video,
            mode,
            layout,
        );
        let raster = placement.raster[1] as u32;
        let mut texture = self.texture.lock();
        if texture
            .as_ref()
            .is_none_or(|(prev, height, _)| raster != *height || !frame.same_upload(prev))
        {
            let Some(image) = convert(&frame, raster) else {
                return;
            };
            if let Some((_, _, previous)) = texture.replace((frame, raster, image)) {
                let _ = w.drop_image(previous);
            }
        }
        let image = texture.as_ref().unwrap().2.clone();
        drop(texture);
        let rect = |[x, y, width, height]: [f32; 4]| {
            Bounds::new(
                bounds.origin + point(bounds.size.width * x, bounds.size.height * y),
                size(bounds.size.width * width, bounds.size.height * height),
            )
        };
        let area = rect(placement.video_box);
        let visible = bounds
            .intersect(&area)
            .intersect(&rect(placement.object_box));
        let dims = size(area.size.width / span[0], area.size.height / span[1]);
        let full = Bounds::new(
            area.origin - point(dims.width * uv[0], dims.height * uv[1]),
            dims,
        );
        w.with_element_opacity(Some((alpha * opacity).clamp(0., 1.)), |w| {
            let bar = |w: &mut Window, clip: Bounds<Pixels>| {
                if !clip.is_empty() {
                    w.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |w| {
                        w.paint_quad(gpui::fill(bounds, gpui::black()).corner_radii(corners));
                    });
                }
            };
            if visible.is_empty() {
                bar(w, bounds);
                return;
            }
            if visible != bounds {
                bar(
                    w,
                    Bounds::from_corners(bounds.origin, point(bounds.right(), visible.top())),
                );
                bar(
                    w,
                    Bounds::from_corners(
                        point(bounds.left(), visible.bottom()),
                        bounds.bottom_right(),
                    ),
                );
                bar(
                    w,
                    Bounds::from_corners(
                        point(bounds.left(), visible.top()),
                        point(visible.left(), visible.bottom()),
                    ),
                );
                bar(
                    w,
                    Bounds::from_corners(
                        point(visible.right(), visible.top()),
                        point(bounds.right(), visible.bottom()),
                    ),
                );
            }
            if let Err(error) = w.paint_cropped_image(bounds, full, visible, corners, image) {
                tracing::warn!(%error, "video frame upload failed");
            }
        });
    }
}

impl CustomGpuSurface for PlayerVideoPlane {
    fn paint_gpui(&self, w: &mut Window, bounds: Bounds<Pixels>, corners: Corners<Pixels>) {
        self.source
            .draw(w, bounds, corners, self.mode, self.alpha, None);
    }
}

impl CustomGpuSurface for MvVideoSurface {
    fn paint_gpui(&self, w: &mut Window, bounds: Bounds<Pixels>, corners: Corners<Pixels>) {
        let mode = *self.mode.lock();
        let layout = *self.wallpaper.lock();
        if self.frame.lock().is_none() {
            return;
        }
        self.draw(w, bounds, corners, mode, mode.video_opacity(), layout);
        let [r, g, b, a] = layout
            .map(|p| [0., 0., 0., p.darkening.clamp(0., 0.8)])
            .unwrap_or_else(|| mode.scrim_rgba(*self.dark_text_tone.lock()));
        if a > 0. {
            w.paint_quad(gpui::fill(bounds, gpui::Rgba { r, g, b, a }).corner_radii(corners));
        }
    }
}
