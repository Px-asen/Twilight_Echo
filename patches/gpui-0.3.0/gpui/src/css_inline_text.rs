//! Shaped text fragments shared by inline layout, painting and byte-index hits.
use crate::{Pixels, Point, ShapedLine, SharedString, TextRun, TextStyle, Window, px};
use std::{cell::RefCell, ops::Range, rc::Rc};

#[derive(Clone)]
pub(crate) struct TextAtom {
    pub line: ShapedLine,
    pub range: Range<usize>,
    pub whitespace: bool,
    pub newline: bool,
}
#[derive(Clone)]
pub(crate) struct PlacedAtom {
    pub atom: usize,
    pub origin: Point<Pixels>,
}
pub(crate) struct InlineText {
    pub atoms: Vec<TextAtom>,
    pub height: Pixels,
    pub collapses: bool,
    pub nowrap: bool,
    pub placed: RefCell<Option<Vec<PlacedAtom>>>,
}
impl InlineText {
    pub fn shape(
        text: &SharedString,
        runs: &[TextRun],
        style: &TextStyle,
        height: Pixels,
        window: &Window,
    ) -> Rc<Self> {
        let mut breaks = crate::LineWrapper::break_indices(text).collect::<Vec<_>>();
        // Separate collapsible spaces from words so line-edge whitespace does
        // not consume width or force the next word onto another line.
        for (i, c) in text.char_indices() {
            if matches!(c, ' ' | '\n' | '\t') {
                breaks.extend([i, i + c.len_utf8()]);
            }
        }
        if style.css_text.as_ref().is_some_and(|s| {
            s.word_break.as_deref() == Some("break-all")
                || s.overflow_wrap.as_deref() == Some("anywhere")
        }) {
            use unicode_segmentation::UnicodeSegmentation;
            breaks.extend(text.grapheme_indices(true).map(|(i, _)| i));
        }
        breaks.extend([0, text.len()]);
        breaks.sort_unstable();
        breaks.dedup();
        let font = style.font_size.to_pixels(window.rem_size());
        let mut atoms = Vec::new();
        for pair in breaks.windows(2) {
            let range = pair[0]..pair[1];
            let part = &text[range.clone()];
            let mut offset = 0;
            let mut sliced = Vec::new();
            for run in runs {
                let end = offset + run.len;
                let len = end.min(range.end).saturating_sub(offset.max(range.start));
                if len > 0 {
                    let mut r = run.clone();
                    r.len = len;
                    sliced.push(r);
                }
                offset = end;
            }
            let newline = part == "\n";
            let line = if newline {
                ShapedLine::default()
            } else {
                window
                    .text_system()
                    .shape_line(part.to_owned().into(), font, &sliced, None)
            };
            atoms.push(TextAtom {
                line,
                range,
                whitespace: part.chars().all(|c| matches!(c, ' ' | '\t')),
                newline,
            });
        }
        let mode = style
            .css_text
            .as_ref()
            .and_then(|s| s.white_space.as_deref())
            .unwrap_or("normal");
        Rc::new(Self {
            atoms,
            height: height.max(px(1.)),
            collapses: matches!(mode, "normal" | "nowrap" | "pre-line"),
            nowrap: matches!(mode, "nowrap" | "pre"),
            placed: RefCell::new(None),
        })
    }
}
