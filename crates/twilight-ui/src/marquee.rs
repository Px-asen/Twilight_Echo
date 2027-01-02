//! Painting for one line of text that is wider than its box and moves past it. Callers own the
//! timing; this draws a single frame of it.

use gpui::{
    Bounds, ContentMask, GlyphOpacityRamp, GlyphPaintEffect, Hsla, LineLayout, Pixels, Window, point, px, size,
};
use std::sync::Arc;

/// Blank space between the end of the line and its next copy.
pub const GAP: f32 = 48.;
/// Widest fade at the left edge; the right edge always fades over `FADE_RIGHT`.
pub const FADE_LEFT: f32 = 16.;
pub const FADE_RIGHT: f32 = 18.;

pub struct Strip {
    pub line: Arc<LineLayout>,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub ink: Hsla,
    /// Where the first copy starts, relative to the box; zero or negative.
    pub x: f32,
    /// Width of the fade at the left edge.
    pub left: f32,
    /// The line does not fit: draw the following copy and the edge fades.
    pub over: bool,
}

impl Strip {
    pub fn paint(&self, b: Bounds<Pixels>, w: &mut Window) {
        if b.size.width <= px(0.) {
            return;
        }
        let em = self.font_size;
        let width = b.size.width.as_f32();
        let right = if self.over { FADE_RIGHT.min(width) } else { 0. };
        let left = self.left.min(width - right);
        let right_start = width - right;
        let baseline = b.top() + (self.line_height + self.line.ascent - self.line.descent) * 0.5;
        // Clip only at the boundary between the two ramps: the middle and either edge share
        // atlas glyphs, including color emoji.
        for (x0, x1, ramp) in [
            (0., left, Some((0., left, 0., 1.))),
            (left, right_start, None),
            (right_start, width, Some((right_start, width, 1., 0.))),
        ] {
            if x1 <= x0 {
                continue;
            }
            let mask = Bounds::new(point(b.left() + px(x0), b.top()), size(px(x1 - x0), b.size.height));
            let fx = GlyphPaintEffect {
                zoom: 1.,
                ramp: ramp.map(|(start, end, start_alpha, end_alpha)| GlyphOpacityRamp {
                    start: b.left() + px(start),
                    end: b.left() + px(end),
                    start_alpha,
                    end_alpha,
                }),
            };
            w.with_content_mask(Some(ContentMask { bounds: mask }), |w| {
                for i in 0..if self.over { 2 } else { 1 } {
                    let base = b.left() + px(self.x + (self.line.width.as_f32() + GAP) * i as f32);
                    if base >= mask.right() || base + self.line.width < mask.left() {
                        continue;
                    }
                    for run in &self.line.runs {
                        for glyph in &run.glyphs {
                            let p = point(base, baseline) + glyph.position;
                            if p.x + em * 2. < mask.left() || p.x - em > mask.right() {
                                continue;
                            }
                            if glyph.is_emoji {
                                let _ = w.paint_emoji_with_effect(p, run.font_id, glyph.id, em, fx);
                            } else {
                                let _ = w.paint_glyph_with_effect(p, run.font_id, glyph.id, em, self.ink, fx);
                            }
                        }
                    }
                }
            });
        }
    }
}
