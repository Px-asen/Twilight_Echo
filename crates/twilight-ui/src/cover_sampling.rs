//! Cache a properly filtered thumbnail before GPU minification of a library cover.
use gpui::{App, Asset, Global, ImageId, RenderImage, Window};
use image::{
    Frame, RgbaImage,
    imageops::{FilterType, resize},
};
use std::{
    collections::VecDeque,
    hash::{Hash, Hasher},
    sync::Arc,
    time::{Duration, Instant},
};

/// CSS image rasterization snaps both edges. A transformed image is rasterized
/// in its own local layer, whose size is rounded before the transform is applied.
pub fn cover_raster_bounds(bounds: gpui::Bounds<gpui::Pixels>, scale: f32, transformed: bool) -> gpui::Bounds<gpui::Pixels> {
    let origin = bounds.origin.map(|v| gpui::px((v.as_f32() * scale).round() / scale));
    let size = if transformed {
        bounds.size.map(|v| gpui::px((v.as_f32() * scale).round().max(1.) / scale))
    } else {
        let end = bounds.bottom_right().map(|v| gpui::px((v.as_f32() * scale).round() / scale));
        gpui::size((end.x-origin.x).max(gpui::px(1./scale)), (end.y-origin.y).max(gpui::px(1./scale)))
    };
    gpui::Bounds::new(origin, size)
}

/// Non-DX11 and headless windows retain the existing image path. The explicit
/// opt-out also allows the legacy renderer to be inspected during a regression.
pub fn cover_mipmap_enabled(w: &Window) -> bool {
    cfg!(target_os = "windows") && projected_cover_enabled(w)
}

/// The Vulkan and Metal renderers can project a cached image without a DX11 mip chain.
pub fn projected_cover_enabled(w: &Window) -> bool {
    (cfg!(unix) || w.gpu_specs().is_some())
        && std::env::var_os("TWILIGHT_GPUI_LEGACY_COVER_SAMPLING").is_none()
}

/// Keeps canvas-painted cover animation on the same clock as GPUI image elements.
#[derive(Default)]
pub struct CoverAnimation {
    image: Option<ImageId>,
    frame: usize,
    last_frame: Option<Instant>,
}
impl CoverAnimation {
    pub fn frame(&mut self, image: &RenderImage, w: &mut Window, cx: &App) -> usize {
        let active = w.is_window_active() && !cx.reduce_motion();
        let frame = self.advance(image, Instant::now(), active);
        if active && image.frame_count() > 1 {
            w.request_animation_frame();
        }
        frame
    }
    fn advance(&mut self, image: &RenderImage, now: Instant, active: bool) -> usize {
        if self.image != Some(image.id) {
            self.image = Some(image.id);
            self.frame = 0;
            self.last_frame = None;
        }
        if active && image.frame_count() > 1 {
            if let Some(last) = self.last_frame {
                let duration = Duration::from(image.delay(self.frame));
                let elapsed = now.saturating_duration_since(last);
                if elapsed >= duration {
                    self.frame = (self.frame + 1) % image.frame_count();
                    self.last_frame = Some(now - (elapsed - duration));
                }
            } else {
                self.last_frame = Some(now);
            }
        } else {
            self.last_frame = None;
        }
        self.frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_raster_keeps_independent_edges_and_local_transform_size() {
        use gpui::{Bounds, point, px, size};
        let bounds=Bounds::new(point(px(449.375),px(136.296875)),size(px(174.40625),px(174.40625)));
        assert_eq!(cover_raster_bounds(bounds,1.,false),Bounds::new(point(px(449.),px(136.)),size(px(175.),px(175.))));
        assert_eq!(cover_raster_bounds(bounds,1.,true),Bounds::new(point(px(449.),px(136.)),size(px(174.),px(174.))));
        let half=Bounds::new(point(px(191.5),px(136.390625)),size(px(143.5),px(143.5)));
        assert_eq!(cover_raster_bounds(half,1.,false),Bounds::new(point(px(192.),px(136.)),size(px(143.),px(144.))));
        let hidpi=cover_raster_bounds(bounds,2.,false);
        assert_eq!(hidpi.origin,point(px(449.5),px(136.5)));
        assert_eq!(hidpi.size,size(px(174.5),px(174.)));
    }
    #[test]
    fn album_average_tint_ignores_transparent_color_and_preserves_bgra_order() {
        let mut image = RgbaImage::from_pixel(32, 32, image::Rgba([0, 255, 0, 0]));
        image.put_pixel(0, 0, image::Rgba([0, 0, 255, 128]));
        assert_eq!(normalized_average_accent(&image), Some(0xc02a2a));
        assert_eq!(normalized_average_accent(&RgbaImage::from_pixel(32, 32, image::Rgba([255, 0, 0, 255]))), Some(0x2a2ac0));
        assert_eq!(normalized_average_accent(&RgbaImage::new(32, 32)), None);
    }
    #[test]
    fn canvas_animation_respects_delays_pause_and_image_replacement() {
        let frame = || {
            Frame::from_parts(
                RgbaImage::new(2, 2),
                0,
                0,
                image::Delay::from_numer_denom_ms(100, 1),
            )
        };
        let animated = RenderImage::new(vec![frame(), frame()]);
        let still = RenderImage::new(vec![frame()]);
        let mut clock = CoverAnimation::default();
        let now = Instant::now();
        assert_eq!(clock.advance(&animated, now, true), 0);
        assert_eq!(
            clock.advance(&animated, now + Duration::from_millis(90), true),
            0
        );
        assert_eq!(
            clock.advance(&animated, now + Duration::from_millis(110), true),
            1
        );
        assert_eq!(
            clock.advance(&animated, now + Duration::from_secs(2), false),
            1
        );
        assert_eq!(
            clock.advance(&animated, now + Duration::from_secs(3), true),
            1
        );
        assert_eq!(
            clock.advance(&animated, now + Duration::from_millis(3100), true),
            0
        );
        assert_eq!(
            clock.advance(&animated, now + Duration::from_millis(3200), true),
            1
        );
        assert_eq!(
            clock.advance(&still, now + Duration::from_millis(3201), true),
            0
        );
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    data: Arc<RenderImage>,
    side: u32,
}
impl Hash for Key {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.data.id.hash(h);
        self.side.hash(h);
    }
}
struct Filtered;
impl Asset for Filtered {
    type Source = Key;
    type Output = Arc<RenderImage>;
    fn load(
        key: Key,
        _: &mut App,
    ) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        async move {
            let d = key.data.size(0);
            let Some(mut raw) = key.data.as_bytes(0).and_then(|bytes| {
                RgbaImage::from_raw(d.width.0 as u32, d.height.0 as u32, bytes.to_vec())
            }) else {
                return key.data;
            };
            // Match cover-fit: preserve aspect and sufficient pixels for its shortest dimension.
            let scale = key.side as f64 / f64::from(raw.width().min(raw.height()).max(1));
            let width = (raw.width() as f64 * scale).round().max(1.) as u32;
            let height = (raw.height() as f64 * scale).round().max(1.) as u32;
            let transparent = raw.pixels().any(|p| p.0[3] != 255);
            if transparent {
                for p in raw.pixels_mut() {
                    let a = u16::from(p.0[3]);
                    for c in &mut p.0[..3] {
                        *c = ((u16::from(*c) * a + 127) / 255) as u8;
                    }
                }
            }
            let mut sampled = resize(&raw, width, height, FilterType::Triangle);
            if transparent {
                for p in sampled.pixels_mut() {
                    let a = u16::from(p.0[3]);
                    if a > 0 {
                        for c in &mut p.0[..3] {
                            *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
                        }
                    }
                }
            }
            Arc::new(RenderImage::new(vec![Frame::new(sampled)]))
        }
    }
}
#[derive(Default)]
struct RecentKeys(VecDeque<Key>);
impl Global for RecentKeys {}

/// Keep the original while an off-thread thumbnail is pending. Animated images retain frames.
pub fn cover_sample(
    data: Arc<RenderImage>,
    side: f32,
    w: &mut Window,
    cx: &mut App,
) -> Arc<RenderImage> {
    let pixels = (side * w.scale_factor()).ceil().max(1.) as u32;
    let dimensions = data.size(0);
    if data.frame_count() != 1 || dimensions.width.0.min(dimensions.height.0) as u32 <= pixels {
        return data;
    }
    let key = Key {
        data: data.clone(),
        side: pixels,
    };
    cx.default_global::<RecentKeys>();
    let keys = &mut cx.global_mut::<RecentKeys>().0;
    if let Some(i) = keys.iter().position(|k| k == &key) {
        keys.remove(i);
    }
    keys.push_back(key.clone());
    let old = if keys.len() > 32 {
        keys.pop_front()
    } else {
        None
    };
    if let Some(old) = old {
        cx.remove_asset::<Filtered>(&old);
    }
    w.use_asset::<Filtered>(&key, cx).unwrap_or(data)
}

struct AverageAccent;
impl Asset for AverageAccent {
    type Source = String;
    type Output = Option<u32>;
    fn load(source: String, cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        use gpui::{ImageAssetLoader, ImageSource};
        type Loaded = Result<Arc<RenderImage>, String>;
        let image: std::pin::Pin<Box<dyn std::future::Future<Output = Loaded> + Send>> = match crate::resolve_image_source(&source) {
            ImageSource::Resource(resource) => {
                let pending = ImageAssetLoader::load(resource, cx);
                Box::pin(async move { pending.await.map_err(|e| e.to_string()) })
            }
            ImageSource::Image(image) => {
                let svg = cx.svg_renderer();
                Box::pin(async move { image.to_image_data(svg).map_err(|e| e.to_string()) })
            }
            ImageSource::Render(image) => Box::pin(async move { Ok(image) }),
            _ => Box::pin(async { Err("unsupported cover source".into()) }),
        };
        async move {
            let image = image.await.ok()?;
            let size = image.size(0);
            // RenderImage stores BGRA. Keep its alpha while filtering, then restore RGB order.
            let raw = RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, image.as_bytes(0)?.to_vec())?;
            normalized_average_accent(&raw)
        }
    }
}

fn normalized_average_accent(raw: &RgbaImage) -> Option<u32> {
    let mut premultiplied = raw.clone();
    for pixel in premultiplied.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] { *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8; }
    }
    let sample = resize(&premultiplied, 32, 32, FilterType::Triangle);
    let mut channels = [0_u64; 3];
    let mut alpha = 0_u64;
    for pixel in sample.pixels() {
        alpha += u64::from(pixel[3]);
        for i in 0..3 { channels[i] += u64::from(pixel[i]); }
    }
    if alpha == 0 { return None; }
    let channel = |i| ((channels[i] as f64 * 255. / alpha as f64).round().min(255.) as u32);
    let rgb = (channel(2) << 16) | (channel(1) << 8) | channel(0);
    let mut hsl: gpui::Hsla = gpui::rgb(rgb).into();
    hsl.s = (hsl.s * 0.56 + 0.18).clamp(0.32, 0.64);
    hsl.l = (hsl.l * 0.42 + 0.25).clamp(0.34, 0.52);
    let rgb = hsl.to_rgb();
    let byte = |v: f32| (v * 255.).round() as u32;
    Some((byte(rgb.r) << 16) | (byte(rgb.g) << 8) | byte(rgb.b))
}

#[derive(Default)]
struct RecentPlaybackCovers(VecDeque<String>);
impl Global for RecentPlaybackCovers {}
const MAX_PLAYBACK_COVERS: usize = 8;

/// Marks `source` as the cover of the current track and drops the full-size decode of the
/// ninth most recent one. GPUI keeps every loaded image until it is removed, so without this
/// each played track stays in memory. A view still showing a dropped cover loads it again.
pub fn keep_playback_cover(source: &str, cx: &mut App) {
    if source.is_empty() { return; }
    let recent = &mut cx.default_global::<RecentPlaybackCovers>().0;
    if recent.back().is_some_and(|s| s == source) { return; }
    recent.retain(|s| s != source);
    recent.push_back(source.to_owned());
    let old = if recent.len() > MAX_PLAYBACK_COVERS { recent.pop_front() } else { None };
    if let Some(old) = old { crate::resolve_image_source(&old).remove_asset(cx); }
}

#[derive(Default)]
struct RecentAccents(VecDeque<String>);
impl Global for RecentAccents {}

/// The original album header's alpha-weighted 32px average, with its HSL normalization.
/// Loading and sampling happen through GPUI's asset cache, never during each frame.
pub fn cover_average_accent(source: &str, w: &mut Window, cx: &mut App) -> Option<u32> {
    let key = source.to_owned();
    cx.default_global::<RecentAccents>();
    let keys = &mut cx.global_mut::<RecentAccents>().0;
    if let Some(index) = keys.iter().position(|s| s == source) { keys.remove(index); }
    keys.push_back(key.clone());
    let old = if keys.len() > 32 { keys.pop_front() } else { None };
    if let Some(old) = old { cx.remove_asset::<AverageAccent>(&old); }
    w.use_asset::<AverageAccent>(&key, cx).flatten()
}
