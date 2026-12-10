//! CSS layout declarations use Taffy's own value parsers and layout algorithms.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use taffy::style::{
    GridAutoTracks, GridTemplateArea, GridTemplateAreas, GridTemplateComponent, GridTemplateTracks,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CssLayout {
    pub properties: BTreeMap<String, String>,
    pub font_px: f32,
    pub viewport: [f32; 2],
}

impl CssLayout {
    pub(crate) fn apply(&self, s: &mut taffy::Style, rem: f32, scale: f32) {
        for (property, raw) in &self.properties {
            let track_list = matches!(property.as_str(),
                "grid-template-columns" | "grid-template-rows" | "grid-auto-columns" | "grid-auto-rows");
            let value = lengths(raw, self.font_px, rem, self.viewport, scale, track_list);
            macro_rules! assign {
                ($field:expr) => {
                    if let Ok(v) = value.parse() {
                        $field = v;
                    }
                };
            }
            macro_rules! align {
                ($field:expr) => {
                    if value == "normal" || value == "auto" {
                        $field = None;
                    } else if let Ok(v) = value.parse() {
                        $field = Some(v);
                    }
                };
            }
            match property.as_str() {
                "position" => {
                    s.position = match value.as_str() {
                        "static" => taffy::Position::Static,
                        "absolute" => taffy::Position::Absolute,
                        "fixed" => taffy::Position::Fixed,
                        _ => taffy::Position::Relative,
                    };
                }
                "top" | "right" | "bottom" | "left" => {
                    let v = if value == "0" {
                        Some(taffy::LengthPercentageAuto::length(0.))
                    } else {
                        value.parse().ok()
                    };
                    if let Some(v) = v {
                        match property.as_str() {
                            "top" => s.inset.top = v,
                            "right" => s.inset.right = v,
                            "bottom" => s.inset.bottom = v,
                            _ => s.inset.left = v,
                        }
                    }
                }
                "display" => {
                    s.display = match value.as_str() {
                        "inline-flex" => taffy::Display::Flex,
                        "inline-grid" => taffy::Display::Grid,
                        "inline" | "inline-block" => taffy::Display::Block,
                        _ => s.display,
                    };
                    if matches!(
                        value.as_str(),
                        "inline-block" | "inline-flex" | "inline-grid"
                    ) && s.size.width.is_auto()
                    {
                        s.size.width = taffy::Dimension::fit_content();
                    }
                }
                "width" => assign!(s.size.width),
                "height" => assign!(s.size.height),
                "min-width" => assign!(s.min_size.width),
                "min-height" => assign!(s.min_size.height),
                "max-width" => {
                    if value == "none" {
                        s.max_size.width = taffy::LengthPercentageAuto::auto();
                    } else {
                        assign!(s.max_size.width);
                    }
                }
                "max-height" => {
                    if value == "none" {
                        s.max_size.height = taffy::LengthPercentageAuto::auto();
                    } else {
                        assign!(s.max_size.height);
                    }
                }
                "flex-basis" => assign!(s.flex_basis),
                "direction" => assign!(s.direction),
                "justify-items" => assign!(s.justify_items),
                "justify-self" => align!(s.justify_self),
                "align-items" => assign!(s.align_items),
                "align-self" => align!(s.align_self),
                "justify-content" => assign!(s.justify_content),
                "align-content" => assign!(s.align_content),
                "grid-auto-flow" => assign!(s.grid_auto_flow),
                "grid-template-columns" | "grid-template-rows" => {
                    let parsed = if value == "none" {
                        Some(GridTemplateTracks::default())
                    } else {
                        value
                            .parse::<GridTemplateTracks<_, GridTemplateComponent<_>>>()
                            .ok()
                    };
                    if let Some(parsed) = parsed {
                        if property == "grid-template-columns" {
                            s.grid_template_columns = parsed.tracks;
                            s.grid_template_column_names = parsed.line_names;
                        } else {
                            s.grid_template_rows = parsed.tracks;
                            s.grid_template_row_names = parsed.line_names;
                        }
                    }
                }
                "grid-auto-columns" | "grid-auto-rows" => {
                    if let Ok(parsed) = value.parse::<GridAutoTracks>() {
                        if property == "grid-auto-columns" {
                            s.grid_auto_columns = parsed.0;
                        } else {
                            s.grid_auto_rows = parsed.0;
                        }
                    }
                }
                "grid-template-areas" => {
                    if value == "none" {
                        s.grid_template_areas = None;
                    } else if let Some(areas) = areas(&value) {
                        s.grid_template_areas = Some(areas);
                    }
                }
                "grid-column-start" => assign!(s.grid_column.start),
                "grid-column-end" => assign!(s.grid_column.end),
                "grid-row-start" => assign!(s.grid_row.start),
                "grid-row-end" => assign!(s.grid_row.end),
                _ => {}
            }
        }
    }
}

/// Preserve quoted area names and named grid lines while resolving dimension tokens.
fn lengths(input: &str, font: f32, rem: f32, viewport: [f32; 2], scale: f32, track_list: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == b'\'' || ch == b'"' || ch == b'[' {
            let end = if ch == b'[' { b']' } else { ch };
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                let done = bytes[i] == end;
                i += 1;
                if done {
                    break;
                }
            }
            out.push_str(&input[start..i]);
            continue;
        }
        let boundary = i == 0
            || !((bytes[i - 1] as char).is_ascii_alphanumeric()
                || matches!(bytes[i - 1], b'_' | b'-'));
        if boundary && (ch.is_ascii_digit() || ch == b'.' || ch == b'-' || ch == b'+') {
            let start = i;
            let mut end = i;
            if matches!(bytes[end], b'+' | b'-') {
                end += 1;
            }
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                end += 1;
            }
            if end > start
                && let Ok(number) = input[start..end].parse::<f32>()
            {
                let unit_start = end;
                while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                    end += 1;
                }
                let factor = match &input[unit_start..end] {
                    // CSS permits a unitless zero length in grid tracks. Taffy
                    // requires a dimension token or it rejects the whole list.
                    "" if track_list && number == 0. && bytes.get(end) != Some(&b'%') => Some(1.),
                    "px" => Some(1.),
                    "em" => Some(font),
                    "rem" => Some(rem),
                    "vw" => Some(viewport[0] / 100.),
                    "vh" => Some(viewport[1] / 100.),
                    _ => None,
                };
                if let Some(factor) = factor {
                    out.push_str(&format!("{}px", number * factor * scale));
                    i = end;
                    continue;
                }
            }
        }
        let c = input[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn areas(input: &str) -> Option<GridTemplateAreas<String>> {
    let mut rows = Vec::<Vec<String>>::new();
    let mut rest = input.trim();
    while !rest.is_empty() {
        let quote = rest.chars().next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let end = rest[1..].find(quote)? + 1;
        rows.push(rest[1..end].split_whitespace().map(str::to_owned).collect());
        rest = rest[end + 1..].trim();
    }
    let columns = rows.first()?.len();
    if columns == 0
        || rows.iter().any(|r| r.len() != columns)
        || rows.len() > u16::MAX as usize
        || columns > u16::MAX as usize
    {
        return None;
    }
    let mut bounds = BTreeMap::<String, [usize; 4]>::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, name) in row.iter().enumerate() {
            if name.chars().all(|c| c == '.') {
                continue;
            }
            let b = bounds.entry(name.clone()).or_insert([r, r + 1, c, c + 1]);
            b[1] = r + 1;
            b[2] = b[2].min(c);
            b[3] = b[3].max(c + 1);
        }
    }
    let mut areas = Vec::new();
    for (name, [rs, re, cs, ce]) in bounds {
        if rows[rs..re]
            .iter()
            .any(|row| row[cs..ce].iter().any(|v| v != &name))
        {
            return None;
        }
        areas.push(GridTemplateArea {
            name,
            row_start: (rs + 1) as u16,
            row_end: (re + 1) as u16,
            column_start: (cs + 1) as u16,
            column_end: (ce + 1) as u16,
        });
    }
    Some(GridTemplateAreas {
        areas,
        row_count: rows.len() as u16,
        column_count: columns as u16,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn named_grid_tracks_areas_and_intrinsic_dimensions_reach_taffy() {
        let mut s = taffy::Style::default();
        let css = CssLayout {
            font_px: 14.,
            viewport: [1000., 800.],
            properties: [
                (
                    "grid-template-columns",
                    "[left] 10rem repeat(2, minmax(2em, 1fr)) [right]",
                ),
                (
                    "grid-template-areas",
                    "\"title title title\" \"nav body body\"",
                ),
                ("grid-row-start", "body"),
                ("grid-column-end", "span 2"),
                ("width", "min-content"),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
        };
        css.apply(&mut s, 16., 1.5);
        assert_eq!(s.grid_template_columns.len(), 2);
        assert_eq!(s.grid_template_column_names[0], vec!["left"]);
        assert_eq!(s.grid_template_areas.unwrap().areas.len(), 3);
        assert_eq!(s.grid_column.end, taffy::GridPlacement::Span(2));
        assert_eq!(s.size.width, taffy::Dimension::min_content());
        assert_eq!(
            lengths("2em 1fr \"12px\" [a2px]", 14., 16., [100., 100.], 2., true),
            "56px 1fr \"12px\" [a2px]"
        );
        assert!(areas("\"a a\" \"a b\"").is_none());
    }

    #[test]
    fn zero_minimum_preserves_fixed_and_fractional_grid_tracks() {
        let mut style = taffy::Style::default();
        let css = CssLayout {
            properties: [("grid-template-columns".into(),
                "56px minmax(0, 1.6fr) minmax(0%, 1fr) 72px".into())].into(),
            ..Default::default()
        };
        css.apply(&mut style, 16., 1.5);
        assert_eq!(style.grid_template_columns.len(), 4);
    }
}
