//! CSS text geometry and pixel clipping use the real layout and index mapping.
#![cfg(feature = "visual-tests")]
use gpui::{
    AppContext, Context, IntoElement, ParentElement, Render, Styled, StyledText, TestAppContext,
    TextLayout, Window, div, px,
};
use gpui::{Bounds, Entity, EntityInputHandler, TextAlign, point};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use twilight_theme::native_style::{Element, NativeStylesheet};
use twilight_ui::native_style_scope::{StyleContext, scope};
use twilight_ui::settings_text_input::{InlineInputOptions, SettingsTextInput};

#[test]
fn css_transformation_keeps_original_utf8_indices_and_styled_runs() {
    let source = "  straße\t中文\nx  ";
    let css = gpui::CssTextStyle {
        white_space: Some("normal".into()),
        transform: Some("uppercase".into()),
        ..Default::default()
    };
    let run = gpui::TextRun {
        len: source.len(),
        ..Default::default()
    };
    let prepared = css.prepare(source, &[run]);
    assert_eq!(prepared.text.as_ref(), "STRASSE 中文 X");
    assert_eq!(
        prepared.runs.iter().map(|r| r.len).sum::<usize>(),
        prepared.text.len()
    );
    let source_s = source.find('ß').unwrap();
    let rendered_s = prepared.text.find("SS").unwrap();
    assert_eq!(prepared.source_index(rendered_s), source_s);
    assert_eq!(prepared.source_index(rendered_s + 1), source_s);
    assert_eq!(prepared.rendered_index(source_s + 2), rendered_s + 2);
    assert_eq!(prepared.source_len(), source.len());
}

fn spaced_glyph_layout(text: &str) -> Arc<gpui::LineLayout> {
    let glyphs = text
        .char_indices()
        .enumerate()
        .map(|(column, (index, _))| gpui::ShapedGlyph {
            id: gpui::GlyphId(0),
            position: point(px(column as f32 * 10.), px(0.)),
            index,
            is_emoji: false,
        })
        .collect();
    Arc::new(gpui::LineLayout {
        font_size: px(14.),
        width: px(text.chars().count() as f32 * 10.),
        ascent: px(12.),
        descent: px(4.),
        len: text.len(),
        runs: vec![gpui::ShapedRun {
            font_id: gpui::FontId(0),
            glyphs,
        }],
    })
}

#[test]
fn css_wrapping_ignores_only_collapsible_line_end_spaces() {
    // Each glyph advances 10px: "aa bb" fits exactly at 50px, while its
    // following space does not. Test the boundary independently of font metrics.
    let text = "aa bb cc";
    let line = spaced_glyph_layout(text);
    for (mode, width, expected) in [
        ("normal", 49., vec![3, 6]),
        ("normal", 50., vec![6]),
        ("normal", 59., vec![6]),
        ("normal", 80., vec![]),
        ("pre-line", 50., vec![6]),
        ("pre-wrap", 50., vec![3]),
        ("break-spaces", 50., vec![3]),
    ] {
        let css = gpui::CssTextStyle {
            white_space: Some(mode.into()),
            ..Default::default()
        };
        let wrapped = line.wrap_css(text, px(width), None, &css);
        let indices = wrapped
            .wrap_boundaries
            .iter()
            .map(|b| line.runs[b.run_ix].glyphs[b.glyph_ix].index)
            .collect::<Vec<_>>();
        assert_eq!(indices, expected, "{mode} at {width}px");
    }

    let css = gpui::CssTextStyle {
        white_space: Some("normal".into()),
        ..Default::default()
    };
    let text = "aa éé zz";
    let line = spaced_glyph_layout(text);
    let wrapped = line.wrap_css(text, px(50.), None, &css);
    assert_eq!(wrapped.wrap_boundaries.len(), 1);
    let boundary = wrapped.wrap_boundaries[0];
    assert_eq!(
        line.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index,
        8
    );
    for (x, y, source_index) in [(31., 2., 3), (41., 2., 5), (1., 22., 8), (11., 22., 9)] {
        assert_eq!(
            wrapped.index_for_position(point(px(x), px(y)), px(20.)),
            Ok(source_index)
        );
    }
    assert!(
        line.wrap_css(text, px(50.), Some(1), &css)
            .wrap_boundaries
            .is_empty()
    );
}

#[gpui::test]
fn css_fitting_word_survives_trailing_space_and_keeps_source_hits(cx: &mut TestAppContext) {
    let layout = Rc::new(RefCell::new(TextLayout::default()));
    let source = "aa   éé zz";
    let h = cx.add_window(|_, _| TextView {
        css: ".leaf{white-space:normal}".into(),
        text: source,
        layout: layout.clone(),
    });
    let width = {
        let l = layout.borrow();
        let lines = l.line_layouts();
        let line = &lines[0].unwrapped_layout;
        let width = line.x_for_index(7) + px(0.1);
        assert!(
            width < line.x_for_index(8),
            "fixture must overflow only at the space"
        );
        width
    };
    for mode in ["normal", "pre-line"] {
        h.update(cx, |v, _, c| {
            v.css = format!(".leaf{{width:{}px;white-space:{mode}}}", width.as_f32());
            c.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
            .unwrap();
        let l = layout.borrow();
        assert_eq!(l.text(), "aa éé zz");
        assert_eq!(l.len(), source.len());
        let first = l.position_for_index(0).unwrap();
        let last_fitting = l.position_for_index(7).unwrap();
        let next_word = l.position_for_index(11).unwrap();
        assert_eq!(last_fitting.y, first.y, "{mode}: fitting word moved early");
        assert!(
            next_word.y > last_fitting.y,
            "{mode}: following word must wrap"
        );
        for index in [0, 1, 5, 7, 11] {
            let p = l.position_for_index(index).unwrap() + point(px(0.1), px(2.));
            assert_eq!(
                l.index_for_position(p),
                Ok(index),
                "{mode}: source byte {index}"
            );
        }
    }
    for mode in ["pre", "pre-wrap", "break-spaces"] {
        h.update(cx, |v, _, c| {
            v.css = format!(".leaf{{width:{}px;white-space:{mode}}}", width.as_f32());
            c.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
            .unwrap();
        let l = layout.borrow();
        assert_eq!(l.text(), source, "{mode}: preserved spaces changed");
        if mode == "pre" {
            assert!(l.line_layouts()[0].wrap_boundaries.is_empty());
        }
    }
}

#[gpui::test]
fn css_whitespace_transform_and_word_break_reach_text_layout(cx: &mut TestAppContext) {
    let layout = Rc::new(RefCell::new(TextLayout::default()));
    let h = cx.add_window(|_, _| TextView {
        css: ".leaf{white-space:pre-line;text-transform:uppercase}".into(),
        text: "  straße   中文\nx  ",
        layout: layout.clone(),
    });
    assert_eq!(layout.borrow().text(), "STRASSE 中文\nX");
    for (mode, should_wrap) in [("normal", false), ("break-all", true)] {
        h.update(cx, |v, _, c| {
            v.text = "abcdefghijklmnop";
            v.css = format!(".leaf{{width:20px;white-space:normal;word-break:{mode}}}");
            c.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
            .unwrap();
        assert_eq!(
            !layout.borrow().line_layouts()[0].wrap_boundaries.is_empty(),
            should_wrap,
            "{mode}"
        );
    }
    h.update(cx, |v, _, c| {
        v.css.clear();
        v.text = "a   b";
        c.notify();
    })
    .unwrap();
    cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
        .unwrap();
    assert_eq!(
        layout.borrow().text(),
        "a   b",
        "native whitespace contract survives CSS removal"
    );
}

struct TextView {
    css: String,
    text: &'static str,
    layout: Rc<RefCell<TextLayout>>,
}
impl Render for TextView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = StyledText::new(self.text);
        *self.layout.borrow_mut() = text.layout().clone();
        let doc = StyleContext::document(
            Arc::new(NativeStylesheet::parse(&self.css).unwrap()),
            Default::default(),
            &Default::default(),
        );
        scope(
            div()
                .w(px(100.))
                .text_size(px(14.))
                .line_height(px(20.))
                .whitespace_nowrap()
                .child(text),
            Element::new("div", &["leaf"]),
        )
        .document(doc)
    }
}

#[gpui::test]
fn aligned_text_hit_testing_round_trips_and_resets(cx: &mut TestAppContext) {
    let layout = Rc::new(RefCell::new(TextLayout::default()));
    let h = cx.add_window(|_, _| TextView {
        css: String::new(),
        text: "ABC",
        layout: layout.clone(),
    });
    for (align, factor) in [
        ("left", 0.),
        ("center", 0.5),
        ("right", 1.),
        ("initial", 0.),
    ] {
        h.update(cx, |v, _, c| {
            v.css = format!(".leaf{{text-align:{align}}}");
            c.notify();
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(h.into(), |_, w, c| {
            w.draw(c).clear(c);
        })
        .unwrap();
        let l = layout.borrow();
        let bounds = l.bounds();
        let width = l.line_layouts()[0].unwrapped_layout.width;
        let x = l.position_for_index(0).unwrap().x;
        assert!(
            (x - bounds.left() - (bounds.size.width - width) * factor).abs() < px(0.01),
            "{align}"
        );
        for index in 0..3 {
            let mut point = l.position_for_index(index).unwrap();
            point.x += px(0.1);
            point.y += px(2.);
            assert_eq!(l.index_for_position(point), Ok(index), "{align}/{index}");
        }
    }
}

#[gpui::test]
fn css_clip_keeps_complete_glyphs_and_clears_prior_ellipsis(cx: &mut TestAppContext) {
    let layout = Rc::new(RefCell::new(TextLayout::default()));
    let h = cx.add_window(|_, _| TextView {
        css: String::new(),
        text: "MMMMMMMMMMMMMMMMMMMM",
        layout: layout.clone(),
    });
    for (overflow, ellipsis) in [
        ("ellipsis", true),
        ("clip", false),
        ("ellipsis", true),
        ("initial", false),
    ] {
        h.update(cx, |v, _, c| {
            v.css = format!(
                ".leaf{{width:40px;overflow:hidden;white-space:nowrap;text-overflow:{overflow}}}"
            );
            c.notify();
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(h.into(), |_, w, c| {
            w.draw(c).clear(c);
        })
        .unwrap();
        let l = layout.borrow();
        assert_eq!(
            l.text().ends_with('…'),
            ellipsis,
            "{overflow}: {}",
            l.text()
        );
        if !ellipsis {
            assert_eq!(l.text(), "MMMMMMMMMMMMMMMMMMMM");
        }
    }
}

struct EditorView {
    editor: Entity<SettingsTextInput>,
    align: TextAlign,
}
impl Render for EditorView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(120.))
            .h(px(180.))
            .text_align(self.align)
            .child(self.editor.clone())
    }
}

struct TransformedEditor {
    editor: Entity<SettingsTextInput>,
}
impl Render for TransformedEditor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut view = div().w(px(200.)).h(px(150.)).child(self.editor.clone());
        view.style().text.css_text = Some(gpui::CssTextStyle {
            transform: Some("uppercase".into()),
            ..Default::default()
        });
        view
    }
}
#[gpui::test]
fn input_case_expansion_keeps_selection_and_ime_in_source_coordinates(cx: &mut TestAppContext) {
    for multiline in [false, true] {
        let source = if multiline {
            "straße\n中文"
        } else {
            "straße 中文"
        };
        let h = cx.add_window(|w, c| TransformedEditor {
            editor: c.new(|c| {
                let mut input = SettingsTextInput::new("case-editor".into(), source.into(), w, c);
                input.configure_inline(
                    source,
                    InlineInputOptions {
                        placeholder: String::new(),
                        masked: false,
                        disabled: false,
                        font_size: 14.,
                    },
                    None,
                    None,
                );
                input.multiline(multiline);
                input
            }),
        });
        h.update(cx, |view, w, c| {
            view.editor.update(c, |e, c| {
                for index in [0, 1, 4, 5, 6, 7, 8] {
                    let b = e
                        .bounds_for_range(index..index, Bounds::default(), w, c)
                        .unwrap();
                    assert_eq!(
                        e.character_index_for_point(b.origin + point(px(0.1), px(2.)), w, c),
                        Some(index),
                        "multiline={multiline}, index={index}"
                    );
                }
                let mut range = None;
                assert_eq!(
                    e.text_for_range(0..9, &mut range, w, c).as_deref(),
                    Some(source)
                );
                e.set_selected_text_range(4..5, w, c);
                assert_eq!(e.selected_text_range(false, w, c).unwrap().range, 4..5);
            })
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, _| w.remove_window())
            .unwrap();
    }
}

#[gpui::test]
fn multiline_alignment_preserves_native_selection_and_composition_geometry(
    cx: &mut TestAppContext,
) {
    let text = "ABC\n汉字 😀\nabcdefgh ijklmnop qrstuv";
    let h = cx.add_window(|w, c| EditorView {
        align: TextAlign::Left,
        editor: c.new(|c| {
            let mut input = SettingsTextInput::new("aligned-editor".into(), text.into(), w, c);
            input.configure_inline(
                text,
                InlineInputOptions {
                    placeholder: String::new(),
                    masked: false,
                    disabled: false,
                    font_size: 14.,
                },
                None,
                None,
            );
            input.multiline(true);
            input.set_row_metrics(Some((22., 14.)));
            input
        }),
    });
    let editor = h.update(cx, |v, _, _| v.editor.clone()).unwrap();
    let mut positions = Vec::new();
    for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
        h.update(cx, |v, _, c| {
            v.align = align;
            c.notify();
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(h.into(), |_, w, c| {
            w.draw(c).clear(c);
        })
        .unwrap();
        let mut row = Vec::new();
        h.update(cx, |_, w, c| {
            editor.update(c, |e, c| {
                // Includes explicit paragraphs, UTF-16 surrogate pairs and wrapped rows.
                for i in [0, 1, 2, 4, 5, 7, 9, 12, 16, 22, 27] {
                    let b = e.bounds_for_range(i..i, Bounds::default(), w, c).unwrap();
                    assert_eq!(
                        e.character_index_for_point(b.origin + point(px(0.1), px(2.)), w, c),
                        Some(i),
                        "{align:?}/{i}"
                    );
                    row.push(b.origin);
                }
                e.set_selected_text_range(1..9, w, c);
                assert_eq!(e.selected_text_range(false, w, c).unwrap().range, 1..9);
            })
        })
        .unwrap();
        positions.push(row);
    }
    for i in 0..positions[0].len() {
        assert_eq!(positions[0][i].y, positions[2][i].y);
        assert!(
            (positions[1][i].x - positions[0][i].x - (positions[2][i].x - positions[0][i].x) / 2.)
                .abs()
                < px(0.01)
        );
    }
    h.update(cx, |_, w, c| {
        editor.update(c, |e, c| {
            e.replace_and_mark_text_in_range(Some(4..6), "中文", Some(2..2), w, c)
        })
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.into(), |_, w, c| {
        w.draw(c).clear(c);
    })
    .unwrap();
    h.update(cx, |_, w, c| {
        editor.update(c, |e, c| {
            assert_eq!(e.marked_text_range(w, c), Some(4..6));
            let marked = e.bounds_for_range(4..6, Bounds::default(), w, c).unwrap();
            let start = e.bounds_for_range(4..4, Bounds::default(), w, c).unwrap();
            let end = e.bounds_for_range(6..6, Bounds::default(), w, c).unwrap();
            assert_eq!(marked.origin, start.origin);
            assert!((marked.size.width - (end.left() - start.left())).abs() < px(0.01));
            e.unmark_text(w, c);
            assert_eq!(e.marked_text_range(w, c), None);
        })
    })
    .unwrap();
}
