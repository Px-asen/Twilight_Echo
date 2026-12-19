//! Bounded raster cache for CSS gradient tiles. GPUI's asset executor builds a BGRA
//! texture; clipping, tiling and layer order stay in the normal painter.
use super::{StyleMetrics, fix_positions, gradient_angle, radial_geometry, resolve};
use gpui::{
    App, Asset, DevicePixels, Global, Pixels, RenderImage, Size, SvgRenderer, SvgSize, Window,
};
use image::{Frame, RgbaImage};
use std::{collections::VecDeque, future::Future, sync::Arc};
use twilight_gpu_fx::color::{linear_channel_to_srgb, oklab_to_linear_rgb, srgb_to_oklab};
use twilight_theme::native_style::{
    AngularStop, BackgroundImage, Color, GradientInterpolation, GradientPosition, Length,
};
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Shape {
    Conic,
    Linear(u32),
    Radial(u32, u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    size: [u32; 2],
    // Pixel coordinates relative to the tile, not its every-frame screen location.
    center: [u32; 2],
    from: u32,
    stops: Vec<(u32, [u8; 4])>,
    hints: Vec<Option<u32>>,
    repeating: bool,
    perceptual: bool,
    shape: Shape,
    explicit: Option<(GradientInterpolation, Vec<String>, [u8; 4])>,
}

const MAX_TILE_TEXELS: f32 = 4_194_304.;
const CACHE_TEXELS: usize = 8_388_608;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum RasterSource {
    Computed(Key),
    Svg { size: [u32; 2], svg: Arc<str> },
}
impl RasterSource {
    fn texels(&self) -> usize {
        let [w, h] = match self {
            Self::Computed(key) => key.size,
            Self::Svg { size, .. } => *size,
        };
        w as usize * h as usize
    }
}

#[derive(Default)]
struct Keys {
    entries: VecDeque<RasterSource>,
    // The most recently touched suffix belongs to the current draw. Evicting a
    // pending layer here would restart its load on every frame of a large theme.
    active: usize,
}
impl Global for Keys {}
impl Keys {
    fn touch(&mut self, key: &RasterSource) {
        let first_active = self.entries.len() - self.active;
        if let Some(i) = self.entries.iter().rposition(|k| k == key) {
            if i >= first_active {
                return;
            }
            self.entries.remove(i);
        }
        self.entries.push_back(key.clone());
        self.active += 1;
    }

    fn trim(&mut self) -> Vec<RasterSource> {
        let active = std::mem::take(&mut self.active);
        let mut total: usize = self.entries.iter().map(RasterSource::texels).sum();
        let mut stale = Vec::new();
        while self.entries.len() > active && (total > CACHE_TEXELS || self.entries.len() > 32) {
            let old = self.entries.pop_front().unwrap();
            total -= old.texels();
            stale.push(old);
        }
        stale
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn texture(
    tile: Size<Pixels>,
    center: [GradientPosition; 2],
    from: f32,
    stops: &[AngularStop],
    repeating: bool,
    perceptual: bool,
    metrics: StyleMetrics,
    w: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let css = [tile.width.as_f32(), tile.height.as_f32()];
    if stops.len() < 2 || css.iter().any(|&n| !n.is_finite() || n <= 0.) {
        return None;
    }
    let size = tex_size(css, w.scale_factor());
    let center = std::array::from_fn(|i| {
        let v = resolve(center[i].value, css[i], metrics) / css[i];
        ((if center[i].from_end { 1. - v } else { v }) * size[i] as f32).to_bits()
    });
    let ink = metrics.current_color.to_rgb();
    let current = [ink.r, ink.g, ink.b, ink.a].map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
    let positions = fix_positions(stops.iter().map(|s| s.turns).collect());
    let key = Key {
        size,
        center,
        from: from.rem_euclid(1.).to_bits(),
        shape: Shape::Conic,
        explicit: None,
        hints: Vec::new(),
        repeating,
        perceptual,
        stops: stops
            .iter()
            .zip(positions)
            .map(|(s, t)| {
                (
                    t.to_bits(),
                    match s.color {
                        Color::Current => current,
                        Color::Rgba(c) => c,
                    },
                )
            })
            .collect(),
    };
    cached(RasterSource::Computed(key), w, cx)
}

pub(super) fn svg_texture(
    tile: Size<Pixels>,
    svg: String,
    w: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let size = tex_size(
        [tile.width.as_f32(), tile.height.as_f32()],
        w.scale_factor(),
    );
    cached(
        RasterSource::Svg {
            size,
            svg: svg.into(),
        },
        w,
        cx,
    )
}

fn cached(key: RasterSource, w: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    let keys = cx.default_global::<Keys>();
    let first = keys.active == 0;
    keys.touch(&key);
    if first {
        cx.defer(|cx| {
            for old in cx.global_mut::<Keys>().trim() {
                if let Some(Some(image)) = cx.fetch_asset::<GradientRaster>(&old) {
                    cx.drop_image(image, None);
                }
                cx.remove_asset::<GradientRaster>(&old);
            }
        });
    }
    w.use_asset::<GradientRaster>(&key, cx).flatten()
}

fn tex_size(css: [f32; 2], dpi: f32) -> [u32; 2] {
    let scale = dpi
        .min((MAX_TILE_TEXELS / (css[0] * css[1])).sqrt())
        .min(4096. / css[0].max(css[1]));
    css.map(|v| (v * scale).round().max(1.) as u32)
}

pub(super) fn explicit_texture(
    tile: Size<Pixels>,
    shape: &BackgroundImage,
    method: GradientInterpolation,
    colors: &[String],
    hints: &[Option<Length>],
    repeating: bool,
    metrics: StyleMetrics,
    w: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let css = [tile.width.as_f32(), tile.height.as_f32()];
    if css.iter().any(|&v| !v.is_finite() || v <= 0.) {
        return None;
    }
    let size = tex_size(css, w.scale_factor());
    let scale = [size[0] as f32 / css[0], size[1] as f32 / css[1]];
    let (origin, geometry, from, positions, line) = match shape {
        BackgroundImage::Conic {
            center,
            from_turns,
            stops,
            ..
        } => {
            let origin = std::array::from_fn(|i| {
                let x = resolve(center[i].value, css[i], metrics);
                (if center[i].from_end { css[i] - x } else { x }) * scale[i]
            });
            (
                origin,
                Shape::Conic,
                *from_turns,
                stops.iter().map(|s| s.turns).collect(),
                1.,
            )
        }
        BackgroundImage::Linear { direction, stops } => {
            let rad = gradient_angle(*direction, css[0], css[1]).to_radians();
            let length = css[0] * rad.sin().abs() + css[1] * rad.cos().abs();
            (
                [0., 0.],
                Shape::Linear(rad.to_bits()),
                0.,
                stops
                    .iter()
                    .map(|s| {
                        s.position.map(|p| {
                            resolve(p, length.max(f32::EPSILON), metrics) / length.max(f32::EPSILON)
                        })
                    })
                    .collect(),
                length.max(f32::EPSILON),
            )
        }
        BackgroundImage::Radial {
            circle,
            size: kind,
            center,
            stops,
            ..
        } => {
            let (x, y, rx, ry) = radial_geometry(*circle, *kind, *center, css[0], css[1], metrics);
            (
                [x * scale[0], y * scale[1]],
                Shape::Radial((rx * scale[0]).to_bits(), (ry * scale[1]).to_bits()),
                0.,
                stops
                    .iter()
                    .map(|s| s.position.map(|p| resolve(p, rx, metrics) / rx))
                    .collect(),
                rx,
            )
        }
        _ => return None,
    };
    let (positions, hints) = fix_hinted_positions(
        positions,
        hints
            .iter()
            .map(|h| h.map(|p| resolve(p, line, metrics) / line))
            .collect(),
    );
    let c = metrics.current_color.to_rgb();
    let current = [c.r, c.g, c.b, c.a].map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
    if colors.len() != positions.len() || colors.len() < 2 {
        return None;
    }
    let key = Key {
        size,
        center: origin.map(f32::to_bits),
        from: from.rem_euclid(1.).to_bits(),
        shape: geometry,
        stops: positions
            .into_iter()
            .map(|v| (v.to_bits(), [0; 4]))
            .collect(),
        repeating,
        perceptual: false,
        explicit: Some((method, colors.to_vec(), current)),
        hints: hints.into_iter().map(|h| h.map(f32::to_bits)).collect(),
    };
    cached(RasterSource::Computed(key), w, cx)
}
fn fix_hinted_positions(
    stops: Vec<Option<f32>>,
    hints: Vec<Option<f32>>,
) -> (Vec<f32>, Vec<Option<f32>>) {
    let mut combined = Vec::new();
    let mut color_indices = Vec::new();
    let mut hint_indices = Vec::new();
    for (i, p) in stops.into_iter().enumerate() {
        color_indices.push(combined.len());
        combined.push(p);
        if let Some(Some(h)) = hints.get(i) {
            hint_indices.push(Some(combined.len()));
            combined.push(Some(*h));
        } else {
            hint_indices.push(None);
        }
    }
    let fixed = fix_positions(combined);
    (
        color_indices.iter().map(|&i| fixed[i]).collect(),
        hint_indices.iter().map(|i| i.map(|i| fixed[i])).collect(),
    )
}
// CSS Images defines P^log_H(.5). Chromium renders that curve through nine
// inserted stops; keep the same approximation as the original desktop renderer.
fn hint_weight(p: f32, hint: Option<f32>, a: f32, b: f32) -> f32 {
    let Some(h) = hint else {
        return p;
    };
    if b <= a {
        return p;
    }
    let h = ((h - a) / (b - a)).clamp(0., 1.);
    if h <= 0. {
        return if p <= 0. { 0. } else { 1. };
    }
    if h >= 1. {
        return if p >= 1. { 1. } else { 0. };
    }
    if (h - 0.5).abs() <= f32::EPSILON {
        return p;
    }
    let mut knots = [0.; 11];
    knots[10] = 1.;
    if h > 0.5 {
        for i in 0..7 {
            knots[i + 1] = h * (7 + i) as f32 / 13.;
        }
        knots[8] = h + (1. - h) / 3.;
        knots[9] = h + (1. - h) * 2. / 3.;
    } else {
        knots[1] = h / 3.;
        knots[2] = h * 2. / 3.;
        for i in 0..7 {
            knots[i + 3] = h + (1. - h) * i as f32 / 13.;
        }
    }
    let p = p.clamp(0., 1.);
    let right = knots.partition_point(|&k| k <= p).clamp(1, 10);
    let (left, right) = (knots[right - 1], knots[right]);
    let exponent = 0.5f32.ln() / h.ln();
    let fraction = (p - left) / (right - left);
    left.powf(exponent) * (1. - fraction) + right.powf(exponent) * fraction
}
struct GradientRaster;
impl Asset for GradientRaster {
    type Source = RasterSource;
    type Output = Option<Arc<RenderImage>>;
    fn load(
        source: RasterSource,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            match source {
                RasterSource::Computed(k) => {
                    Some(Arc::new(RenderImage::new(vec![Frame::new(raster(&k))])))
                }
                RasterSource::Svg { size, svg } => render_svg(&renderer, &svg, size)
                    .inspect_err(|err| tracing::warn!("CSS gradient: {err}"))
                    .ok(),
            }
        }
    }
}

pub(super) fn render_svg(
    renderer: &SvgRenderer,
    svg: &str,
    [w, h]: [u32; 2],
) -> anyhow::Result<Arc<RenderImage>> {
    // The tile already includes display scaling. The generic SVG decoder would
    // supersample it again and retain four times the budgeted pixel count.
    let size = Size::new(DevicePixels(w as i32), DevicePixels(h as i32));
    let tree = renderer.parse_svg(svg.as_bytes())?;
    Ok(renderer.render_parsed(&tree, SvgSize::ExactSize(size))?)
}
fn premul(c: [u8; 4], perceptual: bool) -> [f32; 4] {
    let [r, g, b, alpha] = c.map(|n| n as f32 / 255.);
    let [x, y, z] = if perceptual {
        srgb_to_oklab(r.into(), g.into(), b.into()).map(|n| n as f32)
    } else {
        [r, g, b]
    };
    [x * alpha, y * alpha, z * alpha, alpha]
}
fn pixel(v: [f32; 4], perceptual: bool) -> image::Rgba<u8> {
    let [x, y, z, a] = v;
    if a <= 0. {
        return image::Rgba([0; 4]);
    }
    let [r, g, b] = if perceptual {
        oklab_to_linear_rgb((x / a).into(), (y / a).into(), (z / a).into())
            .map(|n| linear_channel_to_srgb(n) as f32)
    } else {
        [x / a, y / a, z / a]
    };
    image::Rgba([b, g, r, a].map(|n| (n.clamp(0., 1.) * 255.).round() as u8))
}
fn raster(k: &Key) -> RgbaImage {
    let stops: Vec<_> = k
        .stops
        .iter()
        .map(|&(p, c)| (f32::from_bits(p), premul(c, k.perceptual)))
        .collect();
    let lo = stops[0].0;
    let hi = stops.last().unwrap().0;
    let period = hi - lo;
    let ramps = k
        .explicit
        .as_ref()
        .and_then(|(m, c, ink)| m.tables(c, *ink));
    if k.repeating && period == 0. {
        if let Some(ramps) = &ramps {
            let mut sum = [0f64; 4];
            for pair in ramps {
                for color in pair {
                    let [r, g, b, a] = color.map(|v| f64::from(v) / 255.);
                    for (i, v) in [r * a, g * a, b * a, a].into_iter().enumerate() {
                        sum[i] += v
                    }
                }
            }
            let a = sum[3];
            let count = ramps.iter().map(Vec::len).sum::<usize>() as f64;
            let val = if a > 0. {
                [sum[2] / a, sum[1] / a, sum[0] / a, a / count]
            } else {
                [0.; 4]
            };
            return RgbaImage::from_pixel(
                k.size[0],
                k.size[1],
                image::Rgba(val.map(|v| (v * 255.).round() as u8)),
            );
        }
        // A collapsed repeating gradient uses the mean of its equal-width intervals.
        let mut mean = [0.; 4];
        let intervals = (stops.len() - 1) as f32;
        for pair in stops.windows(2) {
            for (i, v) in mean.iter_mut().enumerate() {
                *v += (pair[0].1[i] + pair[1].1[i]) / (2. * intervals);
            }
        }
        return RgbaImage::from_pixel(k.size[0], k.size[1], pixel(mean, k.perceptual));
    }
    let [cx, cy] = k.center.map(f32::from_bits);
    let from = f32::from_bits(k.from);
    let linear = if let Shape::Linear(bits) = k.shape {
        let a = f32::from_bits(bits);
        let (dx, dy) = (a.sin(), -a.cos());
        let length = (dx.abs() * k.size[0] as f32 + dy.abs() * k.size[1] as f32).max(f32::EPSILON);
        [dx / length, dy / length]
    } else {
        [0.; 2]
    };
    RgbaImage::from_fn(k.size[0], k.size[1], |x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let t = match k.shape {
            Shape::Conic => {
                (((x - cx).atan2(cy - y)) / std::f32::consts::TAU - from).rem_euclid(1.)
            }
            Shape::Linear(_) => {
                0.5 + (x - k.size[0] as f32 * 0.5) * linear[0]
                    + (y - k.size[1] as f32 * 0.5) * linear[1]
            }
            Shape::Radial(rx, ry) => {
                ((x - cx) / f32::from_bits(rx)).hypot((y - cy) / f32::from_bits(ry))
            }
        };
        let t = if k.repeating {
            lo + (t - lo).rem_euclid(period)
        } else {
            t
        };
        let i = stops.partition_point(|&(p, _)| p <= t);
        if let Some(ramps) = &ramps {
            let (p, t) = if i == 0 {
                (0, 0.)
            } else if i == stops.len() {
                (i - 2, 1.)
            } else {
                (i - 1, (t - stops[i - 1].0) / (stops[i].0 - stops[i - 1].0))
            };
            let t = hint_weight(
                t,
                k.hints.get(p).copied().flatten().map(f32::from_bits),
                stops[p].0,
                stops[p + 1].0,
            );
            let table = &ramps[p];
            let [r, g, b, a] = table[(t.clamp(0., 1.) * (table.len() - 1) as f32).round() as usize];
            return image::Rgba([b, g, r, a]);
        }
        let value = if i == 0 {
            stops[0].1
        } else if i == stops.len() {
            stops[i - 1].1
        } else {
            let (a, c) = stops[i - 1];
            let (b, d) = stops[i];
            let f = (t - a) / (b - a);
            std::array::from_fn(|i| c[i] + (d[i] - c[i]) * f)
        };
        pixel(value, k.perceptual)
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_resize_evicts_old_svg_tiles_by_pixel_cost() {
        let mut keys = Keys::default();
        let mut evicted = 0;
        for width in 960..1200 {
            let css = [width as f32, 320.];
            let tile = RasterSource::Svg {
                size: tex_size(css, 1.75),
                svg: format!("<svg width='{width}' height='320'/>").into(),
            };
            keys.touch(&tile);
            keys.touch(&tile);
            evicted += keys.trim().len();
            assert_eq!(keys.entries.back(), Some(&tile));
            assert!(keys.entries.iter().map(RasterSource::texels).sum::<usize>() <= CACHE_TEXELS);
        }
        assert!(keys.entries.len() < 32);
        assert_eq!(evicted + keys.entries.len(), 240);
    }

    #[test]
    fn visible_layers_survive_until_an_inactive_tile_can_be_evicted() {
        let mut keys = Keys::default();
        let layer = |id: &str| RasterSource::Svg {
            size: [2048, 2048],
            svg: id.into(),
        };
        for _ in 0..2 {
            for id in ["base", "tint", "accent"] {
                keys.touch(&layer(id));
            }
            assert!(keys.trim().is_empty());
        }
        keys.touch(&layer("accent"));
        keys.touch(&layer("base"));
        assert_eq!(keys.trim(), [layer("tint")]);
    }

    #[test]
    fn gradient_raster_matches_the_budgeted_device_pixels() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="350" height="70"><rect width="100%" height="100%" fill="red"/></svg>"#;
        let size = tex_size([200., 40.], 1.75);
        let img = render_svg(&renderer, svg, size).unwrap();
        assert_eq!(img.as_bytes(0).unwrap().len(), 350 * 70 * 4);
    }

    fn pie(repeating: bool, to: f32) -> Key {
        Key {
            size: [9, 9],
            center: [4.5f32.to_bits(); 2],
            from: 0f32.to_bits(),
            repeating,
            perceptual: false,
            shape: Shape::Conic,
            explicit: None,
            hints: Vec::new(),
            stops: vec![
                (0f32.to_bits(), [255, 0, 0, 255]),
                (to.to_bits(), [0, 0, 255, 0]),
            ],
        }
    }
    #[test]
    fn css_clockwise_rotation_repetition_alpha_and_collapsed_period() {
        let k = pie(false, 1.);
        let bmp = raster(&k);
        for ((x, y), alpha) in [((4, 0), 255), ((8, 4), 191), ((4, 8), 128), ((0, 4), 64)] {
            assert_eq!(bmp.get_pixel(x, y).0, [0, 0, 255, alpha]);
        }
        let mut k = pie(true, 0.5);
        k.from = 0.25f32.to_bits();
        let bmp = raster(&k);
        assert_eq!(bmp.get_pixel(8, 4), bmp.get_pixel(0, 4));
        assert_eq!(bmp.get_pixel(8, 4).0, [0, 0, 255, 255]);
        assert_eq!(bmp.get_pixel(4, 0).0, [0, 0, 255, 128]);
        assert_eq!(raster(&pie(true, 0.)).get_pixel(3, 6).0, [0, 0, 255, 128]);
    }
    #[test]
    fn explicit_gradient_textures_use_their_own_coordinates_and_repeat_period() {
        use twilight_theme::native_style::{GradientColorSpace, GradientHue};
        let mut k = pie(false, 1.);
        k.explicit = Some((
            GradientInterpolation {
                space: GradientColorSpace::Linear,
                hue: GradientHue::Shorter,
            },
            vec!["red".into(), "blue".into()],
            [0; 4],
        ));
        k.shape = Shape::Linear(std::f32::consts::FRAC_PI_2.to_bits());
        let bmp = raster(&k);
        assert_eq!(bmp.get_pixel(4, 2).0, [188, 0, 188, 255]);
        assert_eq!(bmp.get_pixel(2, 0), bmp.get_pixel(2, 8));
        assert!(bmp.get_pixel(0, 2).0[2] > bmp.get_pixel(8, 2).0[2]);
        k.shape = Shape::Radial(4f32.to_bits(), 2f32.to_bits());
        let bmp = raster(&k);
        assert_eq!(bmp.get_pixel(4, 4).0, [0, 0, 255, 255]);
        assert_eq!(bmp.get_pixel(6, 4), bmp.get_pixel(4, 5));
        assert_eq!(bmp.get_pixel(8, 4).0, [255, 0, 0, 255]);
        k.shape = Shape::Conic;
        k.repeating = true;
        k.stops[1].0 = 0.5f32.to_bits();
        let bmp = raster(&k);
        assert_eq!(bmp.get_pixel(4, 0), bmp.get_pixel(4, 8));
        assert_eq!(bmp.get_pixel(0, 4).0, [188, 0, 188, 255]);
    }
    #[test]
    fn explicit_gradient_hint_uses_halfway_color_and_preserves_repetition() {
        use twilight_theme::native_style::{GradientColorSpace, GradientHue};
        let mut k = pie(false, 1.);
        k.explicit = Some((
            GradientInterpolation {
                space: GradientColorSpace::Srgb,
                hue: GradientHue::Shorter,
            },
            vec!["red".into(), "blue".into()],
            [0; 4],
        ));
        k.hints = vec![Some(0.25f32.to_bits())];
        let bmp = raster(&k);
        assert_eq!(bmp.get_pixel(8, 4).0, [128, 0, 128, 255]);
        assert_eq!(bmp.get_pixel(4, 8).0, [180, 0, 75, 255]);
        k.repeating = true;
        k.stops[1].0 = 0.5f32.to_bits();
        k.hints[0] = Some(0.125f32.to_bits());
        let bmp = raster(&k);
        assert_eq!(bmp.get_pixel(8, 0).0, [128, 0, 128, 255]);
        assert_eq!(bmp.get_pixel(8, 0), bmp.get_pixel(0, 8));
        assert_eq!(hint_weight(0.25, Some(0.), 0., 1.), 1.);
        assert_eq!(hint_weight(0.75, Some(1.), 0., 1.), 0.);
        assert!((hint_weight(0.01, Some(0.24), 0., 1.) - 0.03665585).abs() < 0.000001);
        assert!((hint_weight(0.9, Some(0.72), 0., 1.) - 0.80133223).abs() < 0.000001);
        let (stops, hints) =
            fix_hinted_positions(vec![None, None, Some(0.7)], vec![Some(0.8), None]);
        assert_eq!(stops, vec![0., 0.8, 0.8]);
        assert_eq!(hints[0], Some(0.8));
    }
}
