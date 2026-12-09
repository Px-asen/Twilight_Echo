//! Rhine's production B typography cover, drawn from GPUI's native MiSans
//! glyphs. Missing artwork remains a readable album rather than transparent ink.
use super::CoverBitmap;
use gpui::{RenderGlyphParams, Window, point, px};
use image::{Rgba, RgbaImage};
use std::sync::Arc;

pub fn generated_album_cover(id: &str, title: &str, artist: &str, window: &Window) -> CoverBitmap {
    let hash = id.chars().fold(2166136261u32, |hash, c| {
        (hash ^ (c as u32)).wrapping_mul(16777619)
    });
    let color = [
        [0x25, 0x2c, 0x2f, 255],
        [0x29, 0x2f, 0x2c, 255],
        [0x29, 0x2c, 0x33, 255],
    ][hash as usize % 3];
    let mut image = RgbaImage::from_pixel(800, 800, Rgba(color));
    let title = if title.trim().is_empty() {
        "未命名专辑"
    } else {
        title.trim()
    };
    let artist = if artist.trim().is_empty() {
        "未知艺术家"
    } else {
        artist.trim()
    };
    let mut size = 182.;
    let (lines, size) = loop {
        let lines = wrap(title, size, 708., true, window);
        let height = lines.len() as f32 * size * 1.015;
        if (height <= 550.
            && lines
                .iter()
                .all(|line| width(line, size, true, window) <= 708.))
            || size <= 12.
        {
            break (lines, size);
        }
        size -= 2.;
    };
    let ink = [0xe9, 0xee, 0xf2];
    for (i, line) in lines.iter().enumerate() {
        draw(
            &mut image,
            line,
            size,
            true,
            46.,
            46. + size * 0.9 + i as f32 * size * 1.015,
            ink,
            window,
        );
    }
    for x in 46..754 {
        image.put_pixel(x, 669, Rgba([0x5e, 0x6e, 0x70, 255]));
    }
    let mut footer = 22.;
    while footer > 12. && width(artist, footer, false, window) > 616. {
        footer -= 1.;
    }
    draw(&mut image, artist, footer, false, 46., 713., ink, window);
    CoverBitmap {
        revision: 0x1000_0000_0000_0000u64 | hash as u64,
        pixels: Arc::new(image),
    }
}
fn width(text: &str, size: f32, bold: bool, window: &Window) -> f32 {
    shape(text, size, bold, window).width.as_f32()
}
fn shape(text: &str, size: f32, bold: bool, window: &Window) -> gpui::ShapedLine {
    let mut run = window.text_style().to_run(text.len());
    run.font = gpui::font("MiSans");
    run.font.weight = if bold {
        gpui::FontWeight::BOLD
    } else {
        gpui::FontWeight::NORMAL
    };
    window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], None)
}
fn wrap(text: &str, size: f32, max: f32, bold: bool, window: &Window) -> Vec<String> {
    let mut tokens = Vec::<String>::new();
    let mut current = String::new();
    for c in text.chars() {
        let cjk = matches!(c as u32,0x2e80..=0x9fff|0xac00..=0xd7af);
        if cjk || c.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            tokens.push(c.to_string());
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    for token in tokens {
        let next = format!("{line}{token}");
        if !line.is_empty() && width(next.trim(), size, bold, window) > max {
            lines.push(line.trim().to_owned());
            line = String::new();
        }
        line.push_str(&token);
    }
    if !line.trim().is_empty() {
        lines.push(line.trim().to_owned());
    }
    lines
}
fn draw(
    image: &mut RgbaImage,
    text: &str,
    size: f32,
    bold: bool,
    x: f32,
    baseline: f32,
    color: [u8; 3],
    window: &Window,
) {
    let line = shape(text, size, bold, window);
    for run in &line.runs {
        for glyph in &run.glyphs {
            let params = RenderGlyphParams {
                font_id: run.font_id,
                glyph_id: glyph.id,
                font_size: px(size),
                subpixel_variant: point(0, 0),
                scale_factor: 1.,
                is_emoji: glyph.is_emoji,
                subpixel_rendering: false,
                dilation: 0,
            };
            let Ok(bounds) = window.text_system().raster_bounds(&params) else {
                continue;
            };
            let Ok((dimensions, pixels)) = window.text_system().rasterize_glyph(&params) else {
                continue;
            };
            for yy in 0..dimensions.height.0 {
                for xx in 0..dimensions.width.0 {
                    let dx = x.round() as i32
                        + glyph.position.x.as_f32().round() as i32
                        + bounds.origin.x.0
                        + xx;
                    let dy = baseline.round() as i32
                        + glyph.position.y.as_f32().round() as i32
                        + bounds.origin.y.0
                        + yy;
                    if !(0..800).contains(&dx) || !(0..800).contains(&dy) {
                        continue;
                    }
                    let index = (yy * dimensions.width.0 + xx) as usize;
                    let alpha =
                        pixels[if glyph.is_emoji { index * 4 + 3 } else { index }] as f32 / 255.;
                    let pixel = image.get_pixel_mut(dx as u32, dy as u32);
                    for c in 0..3 {
                        pixel[c] = (pixel[c] as f32 * (1. - alpha) + color[c] as f32 * alpha)
                            .round() as u8;
                    }
                }
            }
        }
    }
}
