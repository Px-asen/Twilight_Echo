//! Cached native glyph coverage for desktop lyric stroke, shadow and vertical mixed text.
//! Clock ticks only change the caller's clip; the glyph surfaces survive karaoke frames.
use gpui::{
    App, Font, Hsla, ImageSource, RenderGlyphParams, RenderImage, Window, div, img, point,
    prelude::*, px,
};
use image::{Frame, GrayImage, Rgba, RgbaImage, imageops};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, PartialEq)]
pub struct Style {
    pub font: Font,
    pub size: f32,
    pub height: f32,
    pub vertical: bool,
    pub color: Hsla,
    pub end_color: Option<Hsla>,
    pub outline: f32,
    pub shadow: f32,
    /// CSS text-shadow blur radius in logical pixels.
    pub shadow_blur: f32,
    pub scale: f32,
    /// Start of this run within the scaled content box and that box's visible extent.
    pub fade: Option<(f32, f32)>,
}
#[derive(Clone)]
pub struct Bitmap {
    texture: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
    pad: f32,
    image_width: f32,
    image_height: f32,
}
impl Bitmap {
    /// Paint over the base run without changing its advance or clipping perpendicular ink.
    pub fn highlight(&self, progress: f32, vertical: bool) -> impl IntoElement {
        let texture = self.texture.clone();
        let pad = self.pad;
        let advance = if vertical { self.height } else { self.width };
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let length = if vertical { bounds.size.height } else { bounds.size.width };
                highlight_bands(progress, pad, advance, length.as_f32(), |start, end, alpha| {
                    let mut band = bounds;
                    if vertical {
                        band.origin.y += px(start);
                        band.size.height = px(end - start);
                    } else {
                        band.origin.x += px(start);
                        band.size.width = px(end - start);
                    }
                    window.with_element_opacity(Some(alpha), |window| {
                        let _ = window.paint_image(band, bounds, Default::default(), texture.clone(), 0, false);
                    });
                });
            },
        )
        .absolute()
        .left(px(-pad))
        .top(px(-pad))
        .w(px(self.image_width))
        .h(px(self.image_height))
    }

    pub fn element(&self) -> gpui::Div {
        div()
            .relative()
            .w(px(self.width))
            .h(px(self.height))
            .flex_shrink_0()
            .child(
                img(ImageSource::Render(self.texture.clone()))
                    .absolute()
                    .left(px(-self.pad))
                    .top(px(-self.pad))
                    .w(px(self.image_width))
                    .h(px(self.image_height)),
            )
    }
}

// Only the moving edge needs extra draws. Keep strips disjoint so coverage never stacks.
fn highlight_bands(
    progress: f32,
    pad: f32,
    advance: f32,
    length: f32,
    mut paint: impl FnMut(f32, f32, f32),
) {
    if progress <= 0. {
        return;
    }
    if progress >= 1. {
        paint(0., length, 1.);
        return;
    }
    let edge = pad + advance * progress;
    let step = 1_f32.min(advance * progress * 0.5).min(advance * (1. - progress) * 0.5);
    let mut start = edge - 2. * step;
    paint(0., start, 1.);
    for alpha in [0.8, 0.6, 0.4, 0.2] {
        paint(start, start + step, alpha);
        start += step;
    }
}
struct Entry {
    text: String,
    style: Style,
    bitmap: Bitmap,
    used: bool,
}
#[derive(Default)]
pub struct Cache {
    entries: Vec<Entry>,
}
impl Cache {
    pub fn begin(&mut self) {
        for item in &mut self.entries {
            item.used = false;
        }
    }
    pub fn finish(&mut self, cx: &mut App) {
        self.entries.retain(|entry| {
            if !entry.used {
                cx.drop_image(entry.bitmap.texture.clone(), None);
            }
            entry.used
        });
    }
    pub fn get(&mut self, text: &str, style: Style, window: &Window) -> Bitmap {
        if let Some(item) = self
            .entries
            .iter_mut()
            .find(|item| item.text == text && item.style == style)
        {
            item.used = true;
            return item.bitmap.clone();
        }
        let bitmap = raster(text, &style, window);
        self.entries.push(Entry {
            text: text.into(),
            style,
            bitmap: bitmap.clone(),
            used: true,
        });
        bitmap
    }
}

#[derive(Debug, PartialEq)]
struct VerticalRun {
    text: String,
    sideways: bool,
}
fn vertical_runs(text: &str) -> Vec<VerticalRun> {
    let mut runs: Vec<VerticalRun> = Vec::new();
    for cluster in text.graphemes(true) {
        let sideways = cluster.chars().next().is_some_and(|c| {
            matches!(
                unicode_vo::char_orientation(c),
                unicode_vo::Orientation::Rotated | unicode_vo::Orientation::TransformedOrRotated
            )
        });
        // Keep Latin/Arabic runs shaped together, including their combining marks and spaces.
        if sideways
            && let Some(last) = runs.last_mut()
            && last.sideways
        {
            last.text.push_str(cluster);
        } else {
            runs.push(VerticalRun {
                text: cluster.into(),
                sideways,
            });
        }
    }
    runs
}
fn shape(text: &str, font: &Font, size: f32, w: &Window) -> gpui::ShapedLine {
    let mut run = w.text_style().to_run(text.len());
    run.font = font.clone();
    w.text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], None)
}
pub fn extent(text: &str, font: &Font, size: f32, vertical: bool, w: &Window) -> f32 {
    if !vertical {
        return shape(text, font, size, w).width.as_f32();
    }
    vertical_runs(text)
        .iter()
        .map(|run| {
            if run.sideways {
                shape(&run.text, font, size, w).width.as_f32()
            } else {
                size
            }
        })
        .sum()
}
fn blend_coverage(mask: &mut GrayImage, x: i32, y: i32, coverage: u8) {
    if x < 0 || y < 0 || x >= mask.width() as i32 || y >= mask.height() as i32 {
        return;
    }
    let dst = &mut mask.get_pixel_mut(x as u32, y as u32).0[0];
    *dst = (*dst).max(coverage);
}
fn stamp(
    mask: &mut GrayImage,
    colored: &mut RgbaImage,
    line: &gpui::ShapedLine,
    origin: (f32, f32),
    size: f32,
    scale: f32,
    rotate: bool,
    w: &Window,
) {
    for run in &line.runs {
        for glyph in &run.glyphs {
            let params = RenderGlyphParams {
                font_id: run.font_id,
                glyph_id: glyph.id,
                font_size: px(size),
                subpixel_variant: point(0, 0),
                scale_factor: scale,
                is_emoji: glyph.is_emoji,
                subpixel_rendering: false,
                dilation: 0,
            };
            let bounds = match w.text_system().raster_bounds(&params) {
                Ok(bounds) => bounds,
                Err(error) => {
                    tracing::warn!(%error,"desktop lyric glyph bounds failed");
                    continue;
                }
            };
            if bounds.size.width.0 <= 0 || bounds.size.height.0 <= 0 {
                continue;
            }
            let (dimensions, data) = match w.text_system().rasterize_glyph(&params) {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    tracing::warn!(%error,"desktop lyric glyph raster failed");
                    continue;
                }
            };
            debug_assert_eq!(
                data.len(),
                (dimensions.width.0 * dimensions.height.0) as usize
                    * if glyph.is_emoji { 4 } else { 1 }
            );
            let base_x = (glyph.position.x.as_f32() * scale).round() as i32 + bounds.origin.x.0;
            let base_y = (glyph.position.y.as_f32() * scale).round() as i32 + bounds.origin.y.0;
            for y in 0..dimensions.height.0 {
                for x in 0..dimensions.width.0 {
                    let index = (y * dimensions.width.0 + x) as usize;
                    let a = data[if glyph.is_emoji { index * 4 + 3 } else { index }];
                    let gx = (base_x + x) as f32;
                    let gy = (base_y + y) as f32;
                    let (xx, yy) = if rotate {
                        (origin.0 * scale - gy - 1., origin.1 * scale + gx)
                    } else {
                        (origin.0 * scale + gx, origin.1 * scale + gy)
                    };
                    blend_coverage(mask, xx.round() as i32, yy.round() as i32, a);
                    let (xx, yy) = (xx.round() as i32, yy.round() as i32);
                    if glyph.is_emoji
                        && xx >= 0
                        && yy >= 0
                        && xx < colored.width() as i32
                        && yy < colored.height() as i32
                    {
                        colored.put_pixel(
                            xx as u32,
                            yy as u32,
                            Rgba(data[index * 4..index * 4 + 4].try_into().unwrap()),
                        );
                    }
                }
            }
        }
    }
}
fn sample(mask: &GrayImage, x: f32, y: f32) -> f32 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let get = |x: i32, y: i32| {
        if x >= 0 && y >= 0 && x < mask.width() as i32 && y < mask.height() as i32 {
            mask.get_pixel(x as u32, y as u32)[0] as f32 / 255.
        } else {
            0.
        }
    };
    let tx = x - x.floor();
    let ty = y - y.floor();
    (get(x0, y0) * (1. - tx) + get(x0 + 1, y0) * tx) * (1. - ty)
        + (get(x0, y0 + 1) * (1. - tx) + get(x0 + 1, y0 + 1) * tx) * ty
}
fn fade_alpha(coordinate: f32, extent: f32) -> f32 {
    if extent <= 0. {
        return 0.;
    }
    let edge = extent * 0.04;
    (coordinate / edge)
        .min((extent - coordinate) / edge)
        .clamp(0., 1.)
}
fn raster(text: &str, s: &Style, w: &Window) -> Bitmap {
    let advance = extent(text, &s.font, s.size, s.vertical, w);
    let (width, height) = if s.vertical {
        (s.height, advance)
    } else {
        (advance, s.height)
    };
    let scale = s.scale.max(0.25);
    let pad = ((s.shadow_blur.max(10.) * 1.5 + 1.) * scale).ceil() / scale;
    let iw = ((width + 2. * pad) * scale).ceil().max(1.) as u32;
    let ih = ((height + 2. * pad) * scale).ceil().max(1.) as u32;
    let mut mask = GrayImage::new(iw, ih);
    let mut colored = RgbaImage::new(iw, ih);
    if s.vertical {
        let mut at = pad;
        for run in vertical_runs(text) {
            let mut font = s.font.clone();
            if !run.sideways {
                let mut features = font.features.tag_value_list().to_vec();
                features.extend([("vert".into(), 1), ("vrt2".into(), 1)]);
                font.features = gpui::FontFeatures(Arc::new(features));
            }
            let line = shape(&run.text, &font, s.size, w);
            if run.sideways {
                let baseline = (s.height + line.ascent.as_f32() - line.descent.as_f32()) / 2.;
                stamp(
                    &mut mask,
                    &mut colored,
                    &line,
                    (pad + s.height - baseline, at),
                    s.size,
                    scale,
                    true,
                    w,
                );
                at += line.width.as_f32();
            } else {
                let baseline = (s.size + line.ascent.as_f32() - line.descent.as_f32()) / 2.;
                stamp(
                    &mut mask,
                    &mut colored,
                    &line,
                    (pad + (s.height - line.width.as_f32()) / 2., at + baseline),
                    s.size,
                    scale,
                    false,
                    w,
                );
                at += s.size;
            }
        }
    } else {
        let line = shape(text, &s.font, s.size, w);
        let baseline = (s.height + line.ascent.as_f32() - line.descent.as_f32()) / 2.;
        stamp(
            &mut mask,
            &mut colored,
            &line,
            (pad, pad + baseline),
            s.size,
            scale,
            false,
            w,
        );
    }
    // CSS text-shadow 0 2px 10px uses sigma=blur-radius/2. Composite once, not once per outline stamp.
    let shadow = if s.shadow > 0. {
        Some(imageops::blur(&mask, s.shadow_blur * 0.5 * scale))
    } else {
        None
    };
    let color: gpui::Rgba = s.color.into();
    let end: gpui::Rgba = s.end_color.unwrap_or(s.color).into();
    let mut out = RgbaImage::new(iw, ih);
    for (x, y, pixel) in out.enumerate_pixels_mut() {
        let fill = mask.get_pixel(x, y)[0] as f32 / 255.;
        let mut dilated = fill;
        let mut eroded = fill;
        if s.outline > 0. {
            let radius = s.outline * 0.5 * scale;
            for i in 0..16 {
                let angle = i as f32 * std::f32::consts::TAU / 16.;
                let coverage = sample(
                    &mask,
                    x as f32 + angle.cos() * radius,
                    y as f32 + angle.sin() * radius,
                );
                dilated = dilated.max(coverage);
                eroded = eroded.min(coverage);
            }
        }
        // A stroke is a boundary ring. Interior coverage must not receive eight opaque black fills.
        let ring = (dilated - eroded).max(0.) * 0.72;
        let shade = shadow.as_ref().map_or(0., |sh| {
            sample(sh, x as f32, y as f32 - 2. * scale) * s.shadow
        });
        let under = ring + shade * (1. - ring);
        let xx = x as f32 / scale - pad;
        let yy = y as f32 / scale - pad;
        let mix = if s.end_color.is_some() {
            ((xx * 0.94 + yy * 0.342) / (width * 0.94 + height * 0.342).max(1.)).clamp(0., 1.)
        } else {
            0.
        };
        let emoji = colored.get_pixel(x, y);
        let is_emoji = emoji[3] > 0;
        let a = fill * if is_emoji { 1.0 } else { color.a };
        let alpha = a + under * (1. - a);
        let fade = s.fade.map_or(1., |(offset, extent)| {
            fade_alpha(offset + if s.vertical { yy } else { xx }, extent)
        });
        let color_coverage = if s.end_color.is_some() && !is_emoji {
            a * (1. - under)
        } else {
            a
        };
        let channel = |start: f32, end: f32| {
            if alpha > 0. {
                ((start + (end - start) * mix) * color_coverage / alpha * 255.).round() as u8
            } else {
                0
            }
        };
        *pixel = Rgba([
            if is_emoji {
                channel(emoji[0] as f32 / 255., emoji[0] as f32 / 255.)
            } else {
                channel(color.b, end.b)
            },
            if is_emoji {
                channel(emoji[1] as f32 / 255., emoji[1] as f32 / 255.)
            } else {
                channel(color.g, end.g)
            },
            if is_emoji {
                channel(emoji[2] as f32 / 255., emoji[2] as f32 / 255.)
            } else {
                channel(color.r, end.r)
            },
            (alpha * fade * 255.).round() as u8,
        ]);
    }
    Bitmap {
        texture: Arc::new(RenderImage::new(vec![Frame::new(out)])),
        width,
        height,
        pad,
        image_width: iw as f32 / scale,
        image_height: ih as f32 / scale,
    }
}

/// Two tabular step digits, using the same native glyph rasterizer as the live text.
/// Keep the browser's letter spacing and 155-degree, two-stop alpha ramp in the cached bitmap.
pub fn step_digits(text:&str,font:&Font,em:f32,ink:Hsla,w:&Window)->(Bitmap,Bitmap,f32) {
    let scale=w.scale_factor();
    let line=shape(text,font,em,w);
    let baseline=(em+line.ascent.as_f32()-line.descent.as_f32())/2.;
    let spacing=-0.04*em;
    let digits:Vec<_>=text.chars().map(|v|shape(&v.to_string(),font,em,w)).collect();
    let width=digits.iter().map(|v|v.width.as_f32()+spacing).sum::<f32>().max(1.);
    let (iw,ih)=((width*scale).ceil() as u32,(em*scale).ceil() as u32);
    let mut mask=GrayImage::new(iw,ih);
    let mut emoji=RgbaImage::new(0,0);
    let mut x=0.;
    for digit in &digits {stamp(&mut mask,&mut emoji,digit,(x,baseline),em,scale,false,w);x+=digit.width.as_f32()+spacing;}
    let ink=ink.to_rgb();
    let [b,g,r]=[ink.b,ink.g,ink.r].map(|v|(v*255.).round() as u8);
    let angle=155f32.to_radians(); let dx=angle.sin();let dy=-angle.cos();
    let length=dx.abs()*width+dy.abs()*em;
    let alpha=GrayImage::from_fn(iw,ih,|x,y|{
        let t=(((x as f32+0.5)/scale-width/2.)*dx+((y as f32+0.5)/scale-em/2.)*dy)/length+0.5;
        let opacity=(0.16-0.13*(t/0.82).clamp(0.,1.))*ink.a;
        image::Luma([(mask.get_pixel(x,y)[0] as f32*opacity).round() as u8])
    });
    // Vue transitions only opacity and transform here; its departure blur jumps
    // to a fixed 4 CSS px. Rasterize that mask once rather than blur the window.
    let texture=|alpha:&GrayImage,pad:f32|{
        let pixels=RgbaImage::from_fn(alpha.width(),alpha.height(),|x,y|Rgba([b,g,r,alpha.get_pixel(x,y)[0]]));
        Bitmap{texture:Arc::new(RenderImage::new(vec![Frame::new(pixels)])),width,height:em,pad,
        image_width:alpha.width() as f32/scale,image_height:alpha.height() as f32/scale}
    };
    let pad=(4.*scale*3.).ceil() as u32;
    let mut padded=GrayImage::new(iw+2*pad,ih+2*pad);
    imageops::replace(&mut padded,&alpha,pad as i64,pad as i64);
    (texture(&alpha,0.),texture(&imageops::blur(&padded,4.*scale),pad as f32/scale),baseline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_keeps_padding_at_both_ends_and_feathers_only_the_moving_edge() {
        let bands = |progress| {
            let mut result = Vec::new();
            highlight_bands(progress, 16., 80., 112., |a, b, opacity| {
                result.push((a, b, opacity));
            });
            result
        };
        assert!(bands(0.).is_empty());
        assert_eq!(bands(1.), [(0., 112., 1.)]);
        let half = bands(0.5);
        assert_eq!(half[0], (0., 54., 1.));
        assert_eq!(half.last().unwrap().1, 58.);
        for pair in half.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
            assert!(pair[0].2 > pair[1].2);
        }
    }

    #[test]
    fn mixed_vertical_runs_keep_latin_shaping_and_upright_cjk() {
        assert_eq!(
            vertical_runs("晚风Echo 2026星光"),
            vec![
                VerticalRun {
                    text: "晚".into(),
                    sideways: false
                },
                VerticalRun {
                    text: "风".into(),
                    sideways: false
                },
                VerticalRun {
                    text: "Echo 2026".into(),
                    sideways: true
                },
                VerticalRun {
                    text: "星".into(),
                    sideways: false
                },
                VerticalRun {
                    text: "光".into(),
                    sideways: false
                }
            ]
        );
        assert_eq!(vertical_runs("e\u{301}cho").len(), 1);
    }
    #[test]
    fn clipping_mask_preserves_middle_and_fades_both_four_percent_edges() {
        assert_eq!(fade_alpha(0., 100.), 0.);
        assert_eq!(fade_alpha(2., 100.), 0.5);
        assert_eq!(fade_alpha(4., 100.), 1.);
        assert_eq!(fade_alpha(50., 100.), 1.);
        assert_eq!(fade_alpha(98., 100.), 0.5);
        assert_eq!(fade_alpha(100., 100.), 0.);
    }
}
