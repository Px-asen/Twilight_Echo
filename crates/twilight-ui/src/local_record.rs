//! Default local home: an actual album sleeve over a separately moving record.
use gpui::{prelude::*, *};
use image::{Frame, GrayImage, Luma, RgbaImage};
use std::{future::Future, pin::Pin, sync::Arc, time::Instant};

#[derive(Clone, Hash, PartialEq, Eq)]
struct SleeveKey {
    art: Option<String>,
    dark: bool,
    size: u32,
    dpi: u16,
    line: [u8; 4],
    soft: [u8; 4],
    card_width: u16,
    card_height: u16,
}
enum Sleeve {}
type PixelsResult = Result<Arc<RenderImage>, String>;
fn tone(c: Hsla) -> [u8; 4] {
    let c = c.to_rgb();
    [c.b, c.g, c.r, c.a].map(|v| (v * 255.).round() as u8)
}
fn distance(x: f32, y: f32, half: f32, r: f32) -> f32 {
    let a = x.abs() - half + r;
    let b = y.abs() - half + r;
    a.max(0.).hypot(b.max(0.)) + a.max(b).min(0.) - r
}
fn coverage(d: f32) -> f32 {
    (0.5 - d).clamp(0., 1.)
}
fn over(base: [u8; 4], upper: [u8; 4], coverage: f32) -> [u8; 4] {
    let a = coverage * upper[3] as f32 / 255.;
    let b = (1. - a) * base[3] as f32 / 255.;
    let total = a + b;
    if total <= 0. {
        return [0; 4];
    }
    let mut out = [0; 4];
    for i in 0..3 {
        out[i] = ((upper[i] as f32 * a + base[i] as f32 * b) / total).round() as u8;
    }
    out[3] = (total * 255.).round() as u8;
    out
}
impl Asset for Sleeve {
    type Source = SleeveKey;
    type Output = Result<PrintedArt, String>;
    fn load(k: SleeveKey, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let svg = cx.svg_renderer();
        let locale = crate::ActiveLocaleState::current(cx);
        let fallback = if k.dark {
            include_bytes!("../../../src/renderer/src/assets/images/default-track-cover-dark.webp")
                .as_slice()
        } else {
            include_bytes!("../../../src/renderer/src/assets/images/default-track-cover-light.webp")
                .as_slice()
        };
        let image: Option<Pin<Box<dyn Future<Output = PixelsResult> + Send>>> =
            k.art.as_deref().and_then(|url| {
                if url.starts_with("data:") {
                    let url = url.to_owned();
                    let renderer = svg.clone();
                    return Some(Box::pin(async move {
                        let (format, bytes) = crate::decode_data_uri_asset(&url).ok_or_else(|| {
                            crate::l(locale, "无效的封面数据", "Invalid cover data")
                        })?;
                        Image::from_bytes(format, bytes)
                            .to_image_data(renderer)
                            .map_err(|e| e.to_string())
                    })
                        as Pin<Box<dyn Future<Output = PixelsResult> + Send>>);
                }
                match crate::resolve_image_source(url) {
                    ImageSource::Resource(r) => {
                        let f = ImageAssetLoader::load(r, cx);
                        Some(Box::pin(async move { f.await.map_err(|e| e.to_string()) }) as _)
                    }
                    ImageSource::Image(i) => {
                        let s = svg.clone();
                        Some(
                            Box::pin(async move { i.to_image_data(s).map_err(|e| e.to_string()) })
                                as _,
                        )
                    }
                    ImageSource::Render(i) => Some(Box::pin(async move { Ok(i) }) as _),
                    _ => None,
                }
            });
        async move {
            let input = match image {
                Some(f) => f.await.ok(),
                None => None,
            };
            let input = match input {
                Some(i) => i,
                None => Image::from_bytes(ImageFormat::Webp, fallback.to_vec())
                    .to_image_data(svg)
                    .map_err(|e| e.to_string())?,
            };
            let dim = input.size(0);
            let w = dim.width.0 as u32;
            let h = dim.height.0 as u32;
            let raw = input.as_bytes(0).ok_or_else(|| {
                crate::l(locale, "封面没有图像帧", "Cover has no image frame")
            })?;
            let raw = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, raw)
                .ok_or_else(|| crate::l(locale, "封面尺寸无效", "Invalid cover dimensions"))?;
            let s = k.size;
            let dpi = k.dpi as f32 / 100.;
            let pad = (48. * dpi).ceil() as u32;
            let extent = s + 2 * pad;
            let half = s as f32 / 2.;
            let radius = 8. * dpi;
            let (sn, cs) = (-8_f32.to_radians()).sin_cos();
            let uv = |x: u32, y: u32| {
                let x = x as f32 + 0.5 - pad as f32 - half;
                let y = y as f32 + 0.5 - pad as f32 - half;
                (cs * x + sn * y, -sn * x + cs * y)
            };
            let mask = GrayImage::from_fn(extent, extent, |x, y| {
                let (u, v) = uv(x, y);
                Luma([(255. * coverage(distance(u, v - 14. * dpi, half, radius))) as u8])
            });
            let shadow = image::imageops::fast_blur(&mask, 17.5 * dpi);
            let crop = w.min(h);
            let cropped =
                image::imageops::crop_imm(&raw, (w - crop) / 2, (h - crop) / 2, crop, crop);
            let tex =
                image::imageops::resize(&*cropped, s, s, image::imageops::FilterType::Triangle);
            let out = RgbaImage::from_fn(extent, extent, |x, y| {
                let (u, v) = uv(x, y);
                let d = distance(u, v, half, radius);
                let mut base = if k.dark {
                    [0, 0, 0, (shadow.get_pixel(x, y)[0] as f32 * 0.44) as u8]
                } else {
                    [42, 23, 15, (shadow.get_pixel(x, y)[0] as f32 * 0.16) as u8]
                };
                if d < 0.5 {
                    let at = |v: f32| ((half + v) / s as f32).clamp(0., 1.);
                    let mut print = over(
                        k.soft,
                        image::imageops::sample_bilinear(&tex, at(u), at(v))
                            .unwrap()
                            .0,
                        1.,
                    );
                    print = over(print, k.line, coverage(-d - dpi));
                    base = over(base, print, coverage(d));
                }
                image::Rgba(base)
            });
            let width = k.card_width.max(1) as f32;
            let height = k.card_height.max(1) as f32;
            // The full cover tints the card (not just the square album crop). CSS expands
            // the cover to 136%, blurs by 64 display px and fades it in toward the right.
            let factor = 136. / width;
            let lw = (width * factor).round() as u32;
            let lh = (height * factor).round().max(1.) as u32;
            let ew = (lw as f32 * 1.36).ceil() as u32;
            let eh = (lh as f32 * 1.36).ceil() as u32;
            let zoom = (ew as f32 / w as f32).max(eh as f32 / h as f32);
            let sample = RgbaImage::from_fn(ew, eh, |x, y| {
                let x = ((x as f32 + 0.5 - ew as f32 / 2.) / zoom + w as f32 / 2.)
                    .clamp(0., w as f32 - 1.) as u32;
                let y = ((y as f32 + 0.5 - eh as f32 / 2.) / zoom + h as f32 / 2.)
                    .clamp(0., h as f32 - 1.) as u32;
                *raw.get_pixel(x, y)
            });
            let blur = image::imageops::fast_blur(&sample, (64. * factor).max(0.3));
            let (dx, dy) = (100_f32.to_radians().sin(), -100_f32.to_radians().cos());
            let span = dx * lw as f32 + dy * lh as f32;
            let wash = RgbaImage::from_fn(lw, lh, |x, y| {
                let mut pix = blur.get_pixel(x + (ew - lw) / 2, y + (eh - lh) / 2).0;
                let luma = pix[0] as f32 * 0.0722 + pix[1] as f32 * 0.7152 + pix[2] as f32 * 0.2126;
                for val in &mut pix[..3] {
                    *val = ((luma + (*val as f32 - luma) * if k.dark { 1.30 } else { 1.35 })
                        * if k.dark { 0.6 } else { 1. })
                    .round()
                    .clamp(0., 255.) as u8;
                }
                let mask = (((dx * (x as f32 + 0.5) + dy * (y as f32 + 0.5)) / span - 0.36) / 0.50)
                    .clamp(0., 1.);
                pix[3] = (pix[3] as f32 * 0.32 * mask).round() as u8;
                image::Rgba(pix)
            });
            Ok(PrintedArt {
                current: true,
                jacket: Arc::new(RenderImage::new(vec![Frame::new(out)])),
                wash: Arc::new(RenderImage::new(vec![Frame::new(wash)])),
            })
        }
    }
}

#[derive(Clone, Hash, Eq, PartialEq)]
struct GrooveKey {
    diameter: u32,
    dpi: u16,
    ink: [u8; 4],
    card: [u8; 4],
    line: [u8; 4],
}
enum Grooves {}
impl Asset for Grooves {
    type Source = GrooveKey;
    type Output = Arc<RenderImage>;
    fn load(k: GrooveKey, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            let dia = k.diameter;
            let dpi = k.dpi as f32 / 100.;
            let half = dia as f32 / 2.;
            let second = over(k.ink, k.card, 0.14);
            let img = RgbaImage::from_fn(dia, dia, |x, y| {
                let radius = (x as f32 + 0.5 - half).hypot(y as f32 + 0.5 - half);
                let phase = (radius / dpi) % 4.;
                let mut c = over(k.ink, second, (phase - 2.).clamp(0., 1.));
                c = over(c, k.line, coverage(half - radius - dpi));
                c[3] = (c[3] as f32 * coverage(radius - half)) as u8;
                image::Rgba(c)
            });
            Arc::new(RenderImage::new(vec![Frame::new(img)]))
        }
    }
}

#[derive(Clone)]
pub struct PrintedArt {
    current: bool,
    jacket: Arc<RenderImage>,
    wash: Arc<RenderImage>,
}
impl PrintedArt {
    pub fn backdrop(&self) -> impl IntoElement {
        img(self.wash.clone())
            .rounded(px(23.))
            .absolute()
            .inset_0()
            .size_full()
            .object_fit(ObjectFit::Fill)
    }
}
#[derive(Default)]
struct ImageKeys {
    sleeves: std::collections::VecDeque<SleeveKey>,
    records: std::collections::VecDeque<GrooveKey>,
}
impl Global for ImageKeys {}
fn touch<K: Clone + PartialEq>(q: &mut std::collections::VecDeque<K>, key: &K) -> Option<K> {
    if q.back() == Some(key) {
        return None;
    }
    if let Some(i) = q.iter().position(|k| k == key) {
        q.remove(i);
    }
    q.push_back(key.clone());
    if q.len() > 5 { q.pop_front() } else { None }
}
pub fn artwork(
    art: Option<String>,
    dark: bool,
    side: f32,
    card_width: f32,
    card_height: f32,
    line: Hsla,
    soft: Hsla,
    w: &mut Window,
    cx: &mut App,
) -> Option<PrintedArt> {
    cx.default_global::<ImageKeys>();
    let dpi = w.scale_factor();
    let key = SleeveKey {
        art,
        dark,
        size: (side * dpi).round().max(1.) as u32,
        dpi: (dpi * 100.).round() as u16,
        line: tone(line),
        soft: tone(soft),
        card_width: card_width.round() as u16,
        card_height: card_height.round() as u16,
    };
    if let Some(printed) = use_print(&key, w, cx) {
        return Some(printed);
    }
    // On resize, keep the same recording visible while its exact-size print is prepared.
    // On a different recording, use the theme's actual stock jacket, never the previous album.
    let candidates: Vec<_> = cx
        .global::<ImageKeys>()
        .sleeves
        .iter()
        .rev()
        .filter(|p| p.dark == key.dark && (p.art == key.art || p.art.is_none()) && **p != key)
        .cloned()
        .collect();
    for own in [true, false] {
        for old in candidates.iter().filter(|p| (p.art == key.art) == own) {
            if let Some(Ok(mut print)) = w.get_asset::<Sleeve>(old, cx) {
                print.current = own;
                return Some(print);
            }
        }
    }
    if key.art.is_some() {
        let stock = SleeveKey { art: None, ..key };
        return use_print(&stock, w, cx).map(|mut p| {
            p.current = false;
            p
        });
    }
    None
}
fn use_print(key: &SleeveKey, w: &mut Window, cx: &mut App) -> Option<PrintedArt> {
    if let Some(old) = cx.update_global::<ImageKeys, _>(|s, _| touch(&mut s.sleeves, key)) {
        if let Some(Ok(art)) = w.get_asset::<Sleeve>(&old, cx) {
            cx.drop_image(art.jacket, Some(w));
            cx.drop_image(art.wash, Some(w));
        }
        cx.remove_asset::<Sleeve>(&old);
    }
    w.use_asset::<Sleeve>(key, cx).and_then(Result::ok)
}

struct RecordMotion {
    id: String,
    live: bool,
    start: Instant,
    slide_at: Instant,
    from: f32,
    to: f32,
}
impl Default for RecordMotion {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            id: String::new(),
            live: false,
            start: now,
            slide_at: now,
            from: 0.,
            to: 0.,
        }
    }
}
impl RecordMotion {
    fn at(&mut self, id: &str, live: bool, target: f32, reduced: bool) -> (f32, f32, bool) {
        let now = Instant::now();
        if self.id != id {
            self.id = id.into();
            self.from = target;
            self.to = target;
            self.slide_at = now;
            self.start = now;
        }
        if self.live != live {
            self.live = live;
            self.start = now;
        }
        let t = (now.duration_since(self.slide_at).as_secs_f32() / 0.5).min(1.);
        let offset = self.from + (self.to - self.from) * (1. - (1. - t).powi(5));
        if self.to != target {
            self.from = offset;
            self.to = target;
            self.slide_at = now;
        }
        if reduced {
            self.from = target;
            self.to = target;
        }
        (
            if live {
                std::f32::consts::TAU * (now.duration_since(self.start).as_secs_f32() % 8.) / 8.
            } else {
                0.
            },
            if reduced { target } else { offset },
            !reduced && (target - offset).abs() > 0.03,
        )
    }
}
#[derive(IntoElement)]
pub struct LocalRecordArt {
    pub side: f32,
    pub track_id: String,
    pub hover: Entity<bool>,
    pub art: Option<PrintedArt>,
    pub motion: bool,
    pub dark: bool,
    pub live: bool,
    pub ink: Hsla,
    pub card: Hsla,
    pub line: Hsla,
    pub accent: Hsla,
}
impl RenderOnce for LocalRecordArt {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let s = self.side;
        let dpi = w.scale_factor();
        let d = (dpi * 100.).round() as u16;
        let diameter = s * 1.06;
        let painted_current = self.art.as_ref().is_some_and(|p| p.current);
        let jacket = self.art.map(|art| art.jacket);
        let key = GrooveKey {
            diameter: (diameter * dpi).round().max(1.) as u32,
            dpi: d,
            card: tone(self.card),
            ink: tone(self.ink),
            line: tone(self.line),
        };
        cx.default_global::<ImageKeys>();
        if let Some(old) = cx.update_global::<ImageKeys, _>(|s, _| touch(&mut s.records, &key)) {
            if let Some(image) = w.get_asset::<Grooves>(&old, cx) {
                cx.drop_image(image, Some(w));
            }
            cx.remove_asset::<Grooves>(&old);
        }
        let disc = w.use_asset::<Grooves>(&key, cx);
        let reduced = !self.motion || cx.reduce_motion();
        let live = self.live && !reduced;
        let clock = w.use_keyed_state("local-record-motion", cx, |_, _| RecordMotion::default());
        let hover = *self.hover.read(cx);
        let target = if hover {
            0.09 * s
        } else if self.live {
            0.05 * s
        } else {
            0.
        };
        let (phase, offset, slide) = clock.update(cx, |state, _| {
            state.at(&self.track_id, live, target, reduced)
        });
        if live || slide {
            w.request_animation_frame();
        }
        let label = canvas(
            |b, _, _| b,
            move |b, _, w, _| {
                let angle = 40_f32.to_radians() + phase;
                let r = b.size.width.as_f32() / 2.;
                let center = b.center();
                w.paint_quad(quad(
                    b,
                    px(r),
                    self.accent,
                    px(0.),
                    transparent_black(),
                    Default::default(),
                ));
                let mut vertices = vec![center];
                for i in 0..=48 {
                    let ang = angle + std::f32::consts::PI * (1. + i as f32 / 48.);
                    vertices.push(point(
                        center.x + px(r * ang.sin()),
                        center.y - px(r * ang.cos()),
                    ));
                }
                let mut path = PathBuilder::fill();
                path.add_polygon(&vertices, true);
                if let Ok(p) = path.build() {
                    w.paint_path(p, self.accent.blend(self.card.opacity(0.38)));
                }
                let h = r * 0.095;
                w.paint_quad(quad(
                    Bounds::new(
                        point(center.x - px(h), center.y - px(h)),
                        size(px(2. * h), px(2. * h)),
                    ),
                    px(h),
                    self.card,
                    px(0.),
                    transparent_black(),
                    Default::default(),
                ));
            },
        )
        .absolute()
        .left(px(diameter * 0.33))
        .top(px(diameter * 0.33))
        .size(px(diameter * 0.34));
        let disk = div()
            .absolute()
            .left(px(1.5 * s - diameter + offset))
            .top(px((1.16 * s - diameter) / 2.))
            .size(px(diameter))
            .rounded_full()
            .shadow(vec![BoxShadow {
                color: if self.dark {
                    black().opacity(0.3)
                } else {
                    rgb(0x0f172a).opacity(0.09).into()
                },
                offset: point(
                    px(12. * (phase.cos() - phase.sin())),
                    px(12. * (phase.sin() + phase.cos())),
                ),
                blur_radius: px(26.),
                spread_radius: px(0.),
                inset: false,
            }])
            .when_some(disc, |v, img_| v.child(img(img_).size_full()))
            .child(label);
        div()
            .on_children_prepainted(move |bounds, _, cx| {
                if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                    crate::audit::record("home-record-layers".into(), bounds, cx);
                    cx.update_global::<crate::audit::NativeUiAudit, _>(|a, _| {
                        a.elements.insert(
                            "home-record-motion".into(),
                            vec![
                                [s, offset, phase, if live { 1. } else { 0. }],
                                [if painted_current { 1. } else { 0. }, 0., 0., 0.],
                            ],
                        );
                    });
                }
            })
            .relative()
            .flex_none()
            .w(px(s * 1.5))
            .h(px(s * 1.16))
            .when(jacket.is_some(), |d| d.child(disk))
            .when_some(jacket, |v, art| {
                v.child(
                    img(art)
                        .absolute()
                        .left(px(-48.))
                        .top(px(s * 0.08 - 48.))
                        .size(px(s + 96.)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{SleeveKey, touch};
    use std::collections::VecDeque;
    #[test]
    fn cover_size_and_tone_are_distinct_and_recent_prints_survive_eviction() {
        let original = SleeveKey {
            art: Some("file:///a.png".into()),
            dark: false,
            size: 220,
            dpi: 100,
            line: [1; 4],
            soft: [2; 4],
            card_width: 1160,
            card_height: 344,
        };
        let compact = SleeveKey {
            size: 136,
            ..original.clone()
        };
        let dark = SleeveKey {
            dark: true,
            ..original.clone()
        };
        let b = SleeveKey {
            art: Some("file:///b.png".into()),
            ..original.clone()
        };
        let c = SleeveKey {
            art: Some("file:///c.png".into()),
            ..original.clone()
        };
        let d = SleeveKey {
            art: Some("file:///d.png".into()),
            ..original.clone()
        };
        let mut keys = VecDeque::new();
        for key in [&original, &compact, &dark, &b, &c, &original] {
            assert!(touch(&mut keys, key).is_none());
        }
        assert!(touch(&mut keys, &d).as_ref() == Some(&compact));
        assert_eq!(keys.len(), 5);
        assert!(keys.contains(&original) && keys.contains(&dark));
    }
}
