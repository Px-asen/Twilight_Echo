//! CSS mask coverage sampled at device-pixel centers, using the native glyph atlas.
use gpui::{
    Bounds, ContentMask, GlyphOpacityRamp, GlyphPaintEffect, Hsla, LineLayout, Pixels, Point,
    Window, point, px, size,
};

#[derive(Clone, Copy, Debug)]
struct Band {
    top: f32,
    bottom: f32,
    alpha: f32,
}

fn bands(top: f32, height: f32, edge: f32, scale: f32) -> Vec<Band> {
    let edge = edge.min(height * 0.5).max(0.);
    let first = (top * scale).floor() as i32;
    let last = ((top + height) * scale).ceil() as i32;
    let mut result: Vec<Band> = Vec::new();
    for row in first..last {
        let center = (row as f32 + 0.5) / scale;
        let distance = (center - top).min(top + height - center);
        let alpha = if edge > 0. {
            (distance / edge).clamp(0., 1.)
        } else {
            if distance >= 0. { 1. } else { 0. }
        };
        if alpha == 0. {
            continue;
        }
        let bottom = (row + 1) as f32 / scale;
        if let Some(previous) = result.last_mut()
            && previous.alpha == alpha
        {
            previous.bottom = bottom;
        } else {
            result.push(Band {
                top: row as f32 / scale,
                bottom,
                alpha,
            });
        }
    }
    result
}

/// `mask` is the un-clipped slot: its fade does not change while a viewport
/// height animates. The caller applies the separate current viewport clip.
pub(super) fn faded_line(
    line: &LineLayout,
    origin: Point<Pixels>,
    line_height: f32,
    mask: Bounds<Pixels>,
    edge: f32,
    ink: Hsla,
    opacity: f32,
    window: &mut Window,
) {
    let rows = bands(
        mask.top().as_f32(),
        mask.size.height.as_f32(),
        edge,
        window.scale_factor(),
    );
    let baseline = origin + point(px(0.), (px(line_height) + line.ascent - line.descent) * 0.5);
    window.paint_layer(|window| {
        for band in rows {
            let clip = Bounds::new(
                point(mask.left(), px(band.top)),
                size(mask.size.width, px(band.bottom - band.top)),
            );
            let alpha = band.alpha * opacity;
            let effect = GlyphPaintEffect {
                zoom: 1.,
                // A constant ramp also multiplies the colored emoji atlas,
                // unlike changing the monochrome glyph's decoration color.
                ramp: (alpha < 1.).then_some(GlyphOpacityRamp {
                    start: px(0.),
                    end: px(1.),
                    start_alpha: alpha,
                    end_alpha: alpha,
                }),
            };
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                for run in &line.runs {
                    for glyph in &run.glyphs {
                        let at = baseline + glyph.position;
                        if glyph.is_emoji {
                            let _ = window.paint_emoji_with_effect(
                                at,
                                run.font_id,
                                glyph.id,
                                line.font_size,
                                effect,
                            );
                        } else {
                            let _ = window.paint_glyph_with_effect(
                                at,
                                run.font_id,
                                glyph.id,
                                line.font_size,
                                ink,
                                effect,
                            );
                        }
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::bands;
    #[test]
    fn css_fade_is_symmetric_at_fractional_device_pixel_edges() {
        let b = bands(100.25, 20.5, 0.8, 1.);
        assert!((b.first().unwrap().alpha - 0.3125).abs() < 0.00001);
        assert!((b.last().unwrap().alpha - 0.3125).abs() < 0.00001);
        assert_eq!(b.iter().filter(|b| b.alpha == 1.).count(), 1);
        assert!(b.windows(2).all(|pair| pair[0].bottom == pair[1].top));
        let high = bands(100.25, 20.5, 0.8, 2.);
        assert!(high.iter().any(|b| (b.alpha - 0.625).abs() < 0.00001));
        assert!(high.iter().all(|b| b.alpha > 0. && b.alpha <= 1.));
    }
}
