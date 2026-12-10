use gpui::{LineLayout, Pixels, px};
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

/// Shift whole shaped clusters. Combining glyphs and fallback runs within the same
/// grapheme share one offset; ligatures keep the original native glyph and advance.
pub fn tracked_layout(
    text: &str,
    native: &LineLayout,
    tracking: Pixels,
) -> (LineLayout, Vec<usize>) {
    let starts: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    let mut clusters = HashMap::new();
    let mut runs = native.runs.clone();
    for run in &mut runs {
        for (index, position) in run.glyphs.indexed_positions_mut() {
            let start = starts[starts
                .partition_point(|i| *i <= index)
                .saturating_sub(1)];
            let next = clusters.len();
            let ordinal = *clusters.entry(start).or_insert(next);
            position.x += tracking * ordinal as f32;
        }
    }
    let mut boundaries: Vec<_> = clusters.keys().copied().collect();
    boundaries.push(text.len());
    boundaries.sort_unstable();
    boundaries.dedup();
    let width = (native.width + tracking * clusters.len() as f32).max(px(0.));
    (
        LineLayout {
            font_size: native.font_size,
            width,
            ascent: native.ascent,
            descent: native.descent,
            runs,
            len: native.len,
        },
        boundaries,
    )
}
