//! Authored CSS text presentation retains mappings to the original UTF-8 source.
use crate::{
    Bounds, Hsla, Pixels, Point, SharedString, TextAlign, TextRun, Window, WrappedLineLayout, fill,
    point, px, size,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CssTextStyle {
    pub white_space: Option<String>,
    pub transform: Option<String>,
    pub word_break: Option<String>,
    pub overflow_wrap: Option<String>,
    pub tab_size: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CssTextDecoration {
    pub lines: Vec<String>,
    pub style: String,
    pub color: Hsla,
    pub thickness: Pixels,
    pub offset: Pixels,
}
impl CssTextDecoration {
    pub fn paint_line(
        &self,
        origin: Point<Pixels>,
        width: Pixels,
        height: Pixels,
        ascent: Pixels,
        descent: Pixels,
        window: &mut Window,
    ) {
        let thickness = self.thickness.max(px(0.));
        if thickness == px(0.) || width <= px(0.) {
            return;
        }
        let top = origin.y + (height - ascent - descent) / 2.;
        let baseline = top + ascent;
        for line in &self.lines {
            let y = match line.as_str() {
                "underline" => baseline + descent / 2. + self.offset,
                "overline" => top,
                "line-through" => baseline - ascent * 0.35,
                _ => continue,
            };
            if self.style == "wavy" {
                window.paint_underline(
                    point(origin.x, y),
                    width,
                    &crate::UnderlineStyle {
                        thickness,
                        color: Some(self.color),
                        wavy: true,
                    },
                );
                continue;
            }
            let mut stroke = |y| {
                let segment = match self.style.as_str() {
                    "dotted" => thickness,
                    "dashed" => thickness * 3.,
                    _ => width,
                };
                let gap = if matches!(self.style.as_str(), "dotted" | "dashed") {
                    thickness * 2.
                } else {
                    px(0.)
                };
                let mut x = px(0.);
                while x < width {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(origin.x + x, y),
                            size(segment.min(width - x), thickness),
                        ),
                        self.color,
                    ));
                    x += segment + gap;
                }
            };
            stroke(y);
            if self.style == "double" {
                stroke(y + thickness * 2.);
            }
        }
    }
    pub fn paint_wrapped(
        &self,
        layout: &WrappedLineLayout,
        origin: Point<Pixels>,
        width: Pixels,
        height: Pixels,
        align: TextAlign,
        window: &mut Window,
    ) {
        let mut start = px(0.);
        for row in 0..=layout.wrap_boundaries.len() {
            let end = layout
                .wrap_boundaries
                .get(row)
                .map_or(layout.unwrapped_layout.width, |b| {
                    layout.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix]
                        .position
                        .x
                });
            self.paint_line(
                origin + point(layout.alignment_offset(row, width, align), height * row),
                (end - start).abs(),
                height,
                layout.ascent(),
                layout.descent(),
                window,
            );
            start = end;
        }
    }
}

#[derive(Clone, Debug)]
pub struct PreparedCssText {
    pub text: SharedString,
    pub runs: Vec<TextRun>,
    source_offsets: Vec<usize>,
    rendered_offsets: Vec<usize>,
}
impl PreparedCssText {
    pub fn source_index(&self, index: usize) -> usize {
        self.source_offsets[index.min(self.source_offsets.len() - 1)]
    }
    pub fn rendered_index(&self, index: usize) -> usize {
        self.rendered_offsets[index.min(self.rendered_offsets.len() - 1)]
    }
    pub fn source_len(&self) -> usize {
        self.rendered_offsets.len() - 1
    }
}
impl CssTextStyle {
    pub fn wraps(&self) -> bool {
        !matches!(self.white_space.as_deref(), Some("nowrap" | "pre"))
    }
    pub fn prepare(&self, source: &str, runs: &[TextRun]) -> PreparedCssText {
        self.prepare_flow(source, runs, false)
    }
    pub(crate) fn prepare_inline(&self, source: &str, runs: &[TextRun]) -> PreparedCssText {
        self.prepare_flow(source, runs, true)
    }
    fn prepare_flow(&self, source: &str, runs: &[TextRun], inline: bool) -> PreparedCssText {
        let mode = self.white_space.as_deref().unwrap_or("pre-wrap");
        let collapse = matches!(mode, "normal" | "nowrap" | "pre-line");
        let preserve_lines = !matches!(mode, "normal" | "nowrap");
        let mut output = String::new();
        let mut origins = Vec::new();
        let mut positions = vec![0; source.len() + 1];
        let mut pending = None;
        let mut column = 0;
        let mut word_start = true;
        let mut previous_cr = false;
        let emit = |text: &str,
                    index: usize,
                    end: usize,
                    output: &mut String,
                    origins: &mut Vec<usize>,
                    positions: &mut Vec<usize>| {
            for p in &mut positions[index..end] {
                *p = output.len();
            }
            output.push_str(text);
            origins.extend(std::iter::repeat_n(index, text.len()));
            positions[end] = output.len();
        };
        for (index, ch) in source.char_indices() {
            let end = index + ch.len_utf8();
            positions[index..=end].fill(output.len());
            if previous_cr && ch == '\n' {
                previous_cr = false;
                continue;
            }
            previous_cr = ch == '\r';
            let ch = if ch == '\r' { '\n' } else { ch };
            if preserve_lines && ch == '\n' {
                pending = None;
                emit("\n", index, end, &mut output, &mut origins, &mut positions);
                column = 0;
                word_start = true;
                continue;
            }
            if collapse && matches!(ch, ' ' | '\t' | '\n' | '\x0c') {
                pending.get_or_insert((index, end));
                word_start = true;
                continue;
            }
            if let Some((start, end)) = pending.take()
                && (inline || !output.is_empty())
                && !output.ends_with('\n')
            {
                emit(" ", start, end, &mut output, &mut origins, &mut positions);
                column += 1;
            }
            let text = if ch == '\t' {
                let stop = self.tab_size.unwrap_or(8);
                if stop == 0 {
                    String::new()
                } else {
                    " ".repeat(stop - column % stop)
                }
            } else {
                match self.transform.as_deref() {
                    Some("uppercase") => ch.to_uppercase().collect(),
                    Some("lowercase") => ch.to_lowercase().collect(),
                    Some("capitalize") if word_start && ch.is_alphabetic() => {
                        ch.to_uppercase().collect()
                    }
                    _ => ch.to_string(),
                }
            };
            emit(&text, index, end, &mut output, &mut origins, &mut positions);
            column += text.chars().count();
            if ch.is_alphanumeric() {
                word_start = false;
            } else if ch.is_whitespace() {
                word_start = true;
            }
        }
        if inline && let Some((start, end)) = pending.take() {
            emit(" ", start, end, &mut output, &mut origins, &mut positions);
        }
        positions[source.len()] = output.len();
        let mut out_runs = Vec::<TextRun>::new();
        let mut run_start = 0;
        let mut run_index = 0;
        for source_index in &origins {
            while run_index + 1 < runs.len() && run_start + runs[run_index].len <= *source_index {
                run_start += runs[run_index].len;
                run_index += 1;
            }
            let Some(run) = runs.get(run_index) else {
                continue;
            };
            let mut sample = run.clone();
            sample.len = 1;
            if let Some(last) = out_runs.last_mut() {
                let len = last.len;
                last.len = 1;
                if *last == sample {
                    last.len = len + 1;
                    continue;
                }
                last.len = len;
            }
            out_runs.push(sample);
        }
        origins.push(source.len());
        PreparedCssText {
            text: output.into(),
            runs: out_runs,
            source_offsets: origins,
            rendered_offsets: positions,
        }
    }
}
