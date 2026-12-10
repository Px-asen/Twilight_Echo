//! Native shaping for Rhine's separate main/translation title measurements.
use super::title_model::{Glyph, Kind, Layout, split};
use gpui::{FontWeight, LineLayout, Window, px};
use std::collections::{HashMap, VecDeque};
use unicode_segmentation::UnicodeSegmentation;

pub(super) const DEMIBOLD: &str = "Twilight Rhine Demibold";

#[derive(Clone, Debug, PartialEq)]
struct Key {
    title: String,
    width: f32,
    available: f32,
    base: f32,
    minimum: f32,
}
#[derive(Default)]
pub(super) struct Cache {
    entries: VecDeque<(Key, Layout)>,
}
impl Cache {
    pub fn get(
        &mut self,
        title: &str,
        width: f32,
        available: f32,
        base: f32,
        minimum: f32,
        window: &Window,
    ) -> Layout {
        let key = Key {
            title: title.into(),
            width,
            available,
            base,
            minimum,
        };
        if let Some((_, layout)) = self.entries.iter().find(|(old, _)| old == &key) {
            return layout.clone();
        }
        let layout = fit(title, width, available, base, minimum, window);
        self.entries.push_back((key, layout.clone()));
        if self.entries.len() > 96 {
            self.entries.pop_front();
        }
        layout
    }
}

fn whitespace(text: &str) -> String {
    let mut output = String::new();
    let mut pending = false;
    for c in text.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c') {
            pending = !output.is_empty();
        } else {
            if pending {
                output.push(' ');
            }
            output.push(c);
            pending = false;
        }
    }
    output
}

pub(super) fn text_height(
    text: &str,
    width: f32,
    size: f32,
    line_height: f32,
    window: &Window,
) -> f32 {
    lines(text, width, |t| {
        shape(t, size, 0., FontWeight::SEMIBOLD, window)
            .width
            .as_f32()
    })
    .len() as f32
        * line_height
}

pub(super) fn shape(
    text: &str,
    size: f32,
    tracking: f32,
    weight: FontWeight,
    window: &Window,
) -> LineLayout {
    let mut run = window.text_style().to_run(text.len());
    run.font = gpui::font(if weight == FontWeight::SEMIBOLD {
        DEMIBOLD
    } else {
        "MiSans"
    });
    run.font.weight = weight;
    let native = window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], None);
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
            position.x += px(tracking * ordinal as f32);
        }
    }
    LineLayout {
        font_size: native.font_size,
        width: (native.width + px(tracking * clusters.len() as f32)).max(px(0.)),
        ascent: native.ascent,
        descent: native.descent,
        runs,
        len: native.len,
    }
}

pub(super) fn lines(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<String> {
    let normalized = whitespace(text);
    let mut rest = normalized.as_str();
    let mut result = Vec::new();
    let segmenter = icu_segmenter::LineSegmenter::new_for_non_complex_scripts(Default::default());
    while !rest.is_empty() {
        if measure(rest) <= width {
            result.push(rest.into());
            break;
        }
        let ends: Vec<_> = rest
            .grapheme_indices(true)
            .map(|(i, g)| i + g.len())
            .collect();
        let mut low = 0;
        let mut high = ends.len();
        while low < high {
            let m = (low + high) / 2;
            if measure(&rest[..ends[m]].trim_end_matches(' ')) <= width {
                low = m + 1;
            } else {
                high = m;
            }
        }
        let fit = low.checked_sub(1).map_or(ends[0], |i| ends[i]);
        let end = segmenter
            .segment_str(rest)
            .filter(|i| *i > 0 && *i <= fit && ends.binary_search(i).is_ok())
            .last()
            .unwrap_or(fit);
        result.push(rest[..end].trim_end_matches(' ').into());
        rest = rest[end..].trim_start_matches(' ');
    }
    result
}
fn ellipsize(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> String {
    let mut clusters: Vec<_> = text.graphemes(true).collect();
    while !clusters.is_empty() && measure(&format!("{}…", clusters.concat())) > width {
        clusters.pop();
    }
    format!("{}…", clusters.concat())
}

struct Measure {
    main: Vec<String>,
    translation: Vec<String>,
    size: f32,
    height: f32,
}
fn measure(title: &str, width: f32, size: f32, window: &Window) -> Measure {
    let parts = split(title);
    let main = lines(parts.main, width, |t| {
        shape(t, size, -0.6, FontWeight::BOLD, window)
            .width
            .as_f32()
    });
    let translated = size * 0.45;
    let translation = lines(parts.translation, width, |t| {
        shape(
            t,
            translated,
            translated * 0.01,
            FontWeight::SEMIBOLD,
            window,
        )
        .width
        .as_f32()
    });
    let height = main.len() as f32 * size * 1.4
        + if translation.is_empty() {
            0.
        } else {
            translated * (0.48 + 1.45 * translation.len() as f32)
        };
    Measure {
        main,
        translation,
        size,
        height,
    }
}
fn fit(
    title: &str,
    width: f32,
    available: f32,
    base: f32,
    minimum: f32,
    window: &Window,
) -> Layout {
    let available = available.max(28.);
    let minimum = minimum.min(base);
    let fits = |m: &Measure| m.height <= available + 1. && m.main.len() <= 2;
    let initial = measure(title, width, base, window);
    if fits(&initial) {
        return to_layout(initial, width, available, false, window);
    }
    for i in 1..=8 {
        let size = base - (base - minimum) * i as f32 / 8.;
        let current = measure(title, width, size, window);
        if fits(&current) {
            // The pinned consumer paints the first fitting coarse probe. Its
            // subsequent fine search reuses those measured child glyphs, so
            // the nominal parent font size differs from the visible size.
            // Keep the visible sizing while measuring the current viewport.
            return to_layout(current, width, available, false, window);
        }
    }
    to_layout(
        measure(title, width, minimum, window),
        width,
        available,
        true,
        window,
    )
}
fn to_layout(
    mut measured: Measure,
    width: f32,
    available: f32,
    clamp: bool,
    window: &Window,
) -> Layout {
    let mut glyphs = Vec::new();
    let mut top = 0.;
    for (kind, rows, size, tracking, weight, line_height) in [
        (
            Kind::Main,
            &mut measured.main,
            measured.size,
            -0.6,
            FontWeight::BOLD,
            measured.size * 1.4,
        ),
        (
            Kind::Translation,
            &mut measured.translation,
            measured.size * 0.45,
            measured.size * 0.0045,
            FontWeight::SEMIBOLD,
            measured.size * 0.45 * 1.45,
        ),
    ] {
        if rows.is_empty() {
            continue;
        }
        if kind == Kind::Translation {
            top += size * 0.48;
        }
        if clamp && rows.len() > 2 {
            rows.truncate(2);
            rows[1] = ellipsize(&rows[1], width, |t| {
                shape(t, size, tracking, weight, window).width.as_f32()
            });
        }
        for (row, text) in rows.iter().enumerate() {
            let native = shape(text, size, tracking, weight, window);
            for (column, (index, cluster)) in text.grapheme_indices(true).enumerate() {
                let x = native.x_for_index(index).as_f32();
                let end = native.x_for_index(index + cluster.len()).as_f32();
                glyphs.push(Glyph {
                    key: format!(
                        "{}:{row}:{column}",
                        if kind == Kind::Main {
                            "main"
                        } else {
                            "translation"
                        }
                    ),
                    text: cluster.into(),
                    kind,
                    x,
                    y: top + row as f32 * line_height,
                    width: (end - x).max(0.),
                    height: line_height,
                    size,
                    tracking,
                });
            }
        }
        top += rows.len() as f32 * line_height;
    }
    Layout {
        size: measured.size,
        height: top.min(available),
        glyphs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ellipsis_preserves_combining_and_joined_emoji_clusters() {
        let width = |s: &str| s.graphemes(true).count() as f32;
        assert_eq!(ellipsize("A\u{301}👩🏽‍🚀👨‍👩‍👧‍👦尾", 3., width), "A\u{301}👩🏽‍🚀…");
        let wrapped = lines("中文 A\u{301} 👩🏽‍🚀", 4., width);
        assert_eq!(
            wrapped,
            // 中, 文, space, A+combining accent occupy exactly four clusters.
            // The following collapsible space is omitted at the line boundary.
            vec!["中文 A\u{301}", "👩🏽‍🚀"]
        );
        assert!(wrapped.iter().all(|line| width(line) <= 4.));
        assert_eq!(
            wrapped
                .iter()
                .flat_map(|line| line.graphemes(true))
                .collect::<Vec<_>>(),
            vec!["中", "文", " ", "A\u{301}", "👩🏽‍🚀"]
        );
    }
}
