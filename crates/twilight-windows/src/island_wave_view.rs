//! Dynamic Island wave rendering: the Apple-like wave follower, a blurred
//! per-column cover palette, and composition of the six capsule bars.

use super::{DynamicIslandWindow, VISUALIZER_BAR_COUNT};
use crate::apple_wave::{AppleWaveVisualizer, island_capsule_metrics};
use gpui::prelude::*;
use gpui::{Hsla, div, linear_color_stop, linear_gradient, px};
use twilight_ui::hsla_from_rgb_u8;

/// Low-resolution cover grid sampled behind the visualizer bars. Each bar takes
/// its top and bottom colors from the matching horizontal slice of the blurred
/// cover, so adjacent bars follow the artwork's local pixels instead of one
/// dominant hue.
const COVER_PALETTE_GRID: u32 = 12;
const COVER_PALETTE_TOP_V: f32 = 0.16;
const COVER_PALETTE_BOTTOM_V: f32 = 0.84;
const COVER_PALETTE_TOP_HIGHLIGHT: f32 = 0.05;

type WaveBarColors = [[Hsla; 2]; VISUALIZER_BAR_COUNT];

#[derive(Default)]
pub(super) struct IslandWaveView {
    wave: AppleWaveVisualizer,
    palette_cover: Option<String>,
    palette: Option<WaveBarColors>,
    pending_cover: Option<gpui::ImageSource>,
    palette_task: Option<gpui::Task<()>>,
}

impl IslandWaveView {
    pub(super) fn set_band_energies(&mut self, energies: &[f32]) -> bool {
        self.wave.set_band_energies(energies)
    }

    pub(super) fn tick(&mut self, dt_sec: f32, playing: bool) -> bool {
        self.wave.tick(dt_sec, playing)
    }

    /// Dropping the previous task cancels delivery of its palette after a track change.
    pub(super) fn sync_cover(&mut self, cover: Option<&str>) {
        let next_cover = cover.map(str::trim).filter(|cover| !cover.is_empty());
        if next_cover == self.palette_cover.as_deref() {
            return;
        }
        self.palette_task = None;
        self.palette = None;
        self.pending_cover = next_cover.map(twilight_ui::resolve_image_source);
        self.palette_cover = next_cover.map(str::to_owned);
    }

    pub(super) fn load_palette(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<DynamicIslandWindow>,
    ) {
        let Some(source) = &self.pending_cover else { return };
        // Share GPUI's asynchronous image loader with the artwork. It notifies
        // this view when a pending image becomes available.
        let Some(image) = source.use_data(None, window, cx) else { return };
        self.pending_cover = None;
        let Ok(image) = image else { return };
        let sample = cx.background_executor().spawn(async move {
            let size = image.size(0);
            let bgra = image::RgbaImage::from_raw(
                size.width.0 as u32,
                size.height.0 as u32,
                image.as_bytes(0)?.to_vec(),
            )?;
            cover_wave_palette_from_image(&bgra)
        });
        self.palette_task = Some(cx.spawn(async move |this, cx| {
            let palette = sample.await;
            let _ = this.update(cx, |this, cx| {
                this.wave_view.palette = palette;
                cx.notify();
            });
        }));
    }

    /// Composes the six capsule bars at their current spring positions.
    pub(super) fn render_bars(
        &self,
        width: f32,
        height: f32,
        fallback: Hsla,
        bottom_alpha: f32,
    ) -> gpui::Div {
        let positions = self.wave.positions();
        let metrics = island_capsule_metrics(width, height);
        let mut row = div().relative().w(px(width)).h(px(height));
        for (index, value) in positions.iter().enumerate() {
            let frame = metrics.frame(index, *value);
            let [cover_top, cover_bottom] = self
                .palette
                .as_ref()
                .and_then(|palette| palette.get(index).copied())
                .unwrap_or([fallback, fallback]);
            let top_color = cover_top.blend(Hsla::white().opacity(COVER_PALETTE_TOP_HIGHLIGHT));
            let bottom_color = cover_bottom.opacity(bottom_alpha);
            row = row.child(
                div()
                    .absolute()
                    .left(px(frame.x as f32))
                    .top(px(frame.y as f32))
                    .w(px(frame.width as f32))
                    .h(px(frame.height as f32))
                    .rounded(px(frame.corner_radius as f32))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(top_color, 0.0),
                        linear_color_stop(bottom_color, 1.0),
                    )),
            );
        }
        row
    }
}

fn cover_palette_hsla(rgb: [u8; 3]) -> Hsla {
    let base = hsla_from_rgb_u8(rgb[0], rgb[1], rgb[2], 1.0);
    Hsla {
        l: base.l.clamp(0.46, 0.78),
        ..base
    }
}

fn sample_cover_preview(preview: &image::RgbaImage, u: f32, v: f32) -> [u8; 3] {
    let width = preview.width() as f32;
    let height = preview.height() as f32;
    let fx = (u.clamp(0.0, 1.0) * width - 0.5).clamp(0.0, (width - 1.0).max(0.0));
    let fy = (v.clamp(0.0, 1.0) * height - 0.5).clamp(0.0, (height - 1.0).max(0.0));
    let x0 = fx.floor() as u32;
    let y0 = fy.floor() as u32;
    let x1 = (x0 + 1).min(preview.width().saturating_sub(1));
    let y1 = (y0 + 1).min(preview.height().saturating_sub(1));
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let p00 = preview.get_pixel(x0, y0).0;
    let p10 = preview.get_pixel(x1, y0).0;
    let p01 = preview.get_pixel(x0, y1).0;
    let p11 = preview.get_pixel(x1, y1).0;
    let mut rgb = [0u8; 3];
    for channel in 0..3 {
        let top = p00[channel] as f32 * (1.0 - tx) + p10[channel] as f32 * tx;
        let bottom = p01[channel] as f32 * (1.0 - tx) + p11[channel] as f32 * tx;
        rgb[channel] = (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8;
    }
    rgb
}

/// GPUI stores pixels as BGRA. Convert only the small filtered preview to RGBA.
fn cover_wave_palette_from_image(image: &image::RgbaImage) -> Option<WaveBarColors> {
    let (width, height) = image.dimensions();
    let side = width.min(height);
    if side == 0 {
        return None;
    }
    // Match the square cover crop used by the artwork tile, then downsample to
    // 12x12 so details are blurred into soft color regions.
    let square = image::imageops::crop_imm(
        image,
        (width - side) / 2,
        (height - side) / 2,
        side,
        side,
    )
    .to_image();
    let mut preview = image::imageops::resize(
        &square,
        COVER_PALETTE_GRID,
        COVER_PALETTE_GRID,
        image::imageops::FilterType::Triangle,
    );
    for pixel in preview.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let mut palette = [[Hsla::default(); 2]; VISUALIZER_BAR_COUNT];
    for (index, entry) in palette.iter_mut().enumerate() {
        let u = (index as f32 + 0.5) / VISUALIZER_BAR_COUNT as f32;
        entry[0] = cover_palette_hsla(sample_cover_preview(
            &preview,
            u,
            COVER_PALETTE_TOP_V,
        ));
        entry[1] = cover_palette_hsla(sample_cover_preview(
            &preview,
            u,
            COVER_PALETTE_BOTTOM_V,
        ));
    }
    Some(palette)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_wave_palette_samples_blurred_cover_columns() {
        // Left half red, right half blue: bars must carry the local blurred cover
        // color at their own horizontal position, not one global accent.
        let mut image = image::RgbaImage::new(120, 120);
        for y in 0..120 {
            for x in 0..120 {
                let pixel = if x < 60 {
                    [30, 30, 230, 255]
                } else {
                    [230, 60, 30, 255]
                };
                image.put_pixel(x, y, image::Rgba(pixel));
            }
        }
        let palette = cover_wave_palette_from_image(&image).expect("valid cover palette");
        for bar in palette.iter().take(3) {
            assert!(bar[0].h < 0.04 || bar[0].h > 0.96, "left bars are red: {:?}", bar[0]);
            assert!(bar[1].h < 0.04 || bar[1].h > 0.96, "left bars are red: {:?}", bar[1]);
        }
        for bar in palette.iter().skip(3) {
            assert!((bar[0].h - 0.67).abs() < 0.04, "right bars are blue: {:?}", bar[0]);
            assert!((bar[1].h - 0.67).abs() < 0.04, "right bars are blue: {:?}", bar[1]);
        }
        assert!(palette[0][0].l >= 0.46 && palette[5][0].l <= 0.78);

        // Top half green, bottom half magenta: the vertical gradient follows the
        // cover's vertical layout too.
        let mut split = image::RgbaImage::new(60, 60);
        for y in 0..60 {
            for x in 0..60 {
                let pixel = if y < 30 {
                    [60, 200, 30, 255]
                } else {
                    [180, 40, 200, 255]
                };
                split.put_pixel(x, y, image::Rgba(pixel));
            }
        }
        let split_palette = cover_wave_palette_from_image(&split).expect("valid split cover");
        assert!((split_palette[0][0].h - 0.33).abs() < 0.05);
        assert!((split_palette[0][1].h - 0.86).abs() < 0.06);

        assert!(cover_wave_palette_from_image(&image::RgbaImage::new(0, 0)).is_none());
    }

    #[test]
    fn cover_palette_cache_tracks_only_real_cover_changes() {
        let mut view = IslandWaveView::default();
        view.sync_cover(Some("  "));
        assert!(view.palette_cover.is_none());
        assert!(view.palette.is_none());

        view.sync_cover(Some("file:///definitely/not/a/cover.png"));
        assert_eq!(
            view.palette_cover.as_deref(),
            Some("file:///definitely/not/a/cover.png")
        );
        assert!(view.palette.is_none());

        let cached = view.palette_cover.clone();
        assert!(view.pending_cover.take().is_some());
        view.sync_cover(Some(" file:///definitely/not/a/cover.png "));
        assert_eq!(view.palette_cover, cached);
        assert!(view.pending_cover.is_none());
        view.palette = Some([[Hsla::white(); 2]; VISUALIZER_BAR_COUNT]);
        view.sync_cover(Some("file:///another.png"));
        assert!(view.palette.is_none());
        assert!(view.pending_cover.is_some());

        view.sync_cover(None);
        assert!(view.pending_cover.is_none());
        assert!(view.palette_cover.is_none());
    }
}
