//! Single-line native text with the Island's CSS tracking and grapheme-safe ellipsis.
use gpui::{prelude::*, *};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

fn shape(text: &str, size: f32, tracking: f32, window: &Window) -> LineLayout {
    let mut run = window.text_style().to_run(text.len());
    // CSS tracking disables optional ligatures; required script shaping remains intact.
    let mut features = run.font.features.tag_value_list().to_vec();
    features.extend([("liga".into(), 0), ("clig".into(), 0)]);
    run.font.features = FontFeatures(Arc::new(features));
    let line = window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], None);
    let clusters: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    let mut visual: Vec<_> = clusters
        .iter()
        .enumerate()
        .map(|(cluster, &i)| (cluster, line.x_for_index(i)))
        .collect();
    visual.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut ranks = vec![0; clusters.len()];
    for (rank, (cluster, _)) in visual.into_iter().enumerate() {
        ranks[cluster] = rank;
    }
    let mut runs = line.runs.clone();
    for (index, position) in runs.iter_mut().flat_map(|run| run.glyphs.indexed_positions_mut()) {
        let cluster = clusters
            .partition_point(|&start| start <= index)
            .saturating_sub(1);
        position.x += px(tracking * ranks[cluster] as f32);
    }
    LineLayout {
        font_size: line.font_size,
        width: (line.width + px(tracking * clusters.len() as f32)).max(px(0.)),
        ascent: line.ascent,
        descent: line.descent,
        runs,
        len: text.len(),
    }
}

pub(super) fn label(
    id: &'static str,
    text: String,
    size: f32,
    height: f32,
    weight: FontWeight,
    tracking_em: f32,
    color: Hsla,
) -> impl IntoElement {
    let audit_alias = match id {
        "island-title" => Some("island-player-title"),
        "island-artist" => Some("island-player-artist"),
        "island-lyric" => Some("island-player-lyric"),
        "island-status" => Some("island-player-status"),
        "island-secondary" => Some("island-player-status"),
        _ => None,
    };
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text.clone())
        .w_full()
        .h(px(height))
        .overflow_hidden()
        .text_color(color)
        .font_weight(weight)
        .child(
            canvas(
                move |bounds, window, _| {
                    let tracking = size * tracking_em;
                    let full = shape(&text, size, tracking, window);
                    if full.width <= bounds.size.width {
                        return full;
                    }
                    let ends: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
                    let (mut low, mut high) = (0, ends.len());
                    let mut best = shape("…", size, tracking, window);
                    while low < high {
                        let mid = (low + high) / 2;
                        let candidate =
                            shape(&format!("{}…", &text[..ends[mid]]), size, tracking, window);
                        if candidate.width <= bounds.size.width {
                            best = candidate;
                            low = mid + 1;
                        } else {
                            high = mid;
                        }
                    }
                    best
                },
                move |bounds, line, window, cx| {
                    twilight_ui::audit::record(id.to_owned(), vec![bounds], cx);
                    if let Some(alias) = audit_alias {
                        twilight_ui::audit::record(alias.to_owned(), vec![bounds], cx);
                    }
                    let decorations = [DecorationRun {
                        len: line.len as u32,
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }];
                    if let Err(error) = line.paint(
                        bounds.origin,
                        px(height),
                        TextAlign::Left,
                        None,
                        &decorations,
                        window,
                        cx,
                    ) {
                        tracing::warn!(%error, "island text paint failed");
                    }
                },
            )
            .size_full(),
        )
}
