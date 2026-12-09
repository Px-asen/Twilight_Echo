#![cfg(feature = "visual-tests")]
use gpui::{
    AppContext, Bounds, Context, Pixels, Render, TestAppContext, Window, div, prelude::*, px,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
};
use twilight_theme::native_style::{Element, NativeStylesheet};
use twilight_ui::native_style_scope::{StyleContext, scope};
type Observed = Rc<RefCell<BTreeMap<&'static str, Bounds<Pixels>>>>;
struct View {
    width: f32,
    observed: Observed,
    strut_descent: Rc<Cell<f32>>,
}
impl Render for View {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let line = window.text_system().shape_line(
            " ".into(),
            px(14.),
            &[window.text_style().to_run(1)],
            None,
        );
        let ascent = line.ascent;
        let descent = line.descent;
        self.strut_descent
            .set((px(20.) - ascent - (px(20.) - ascent - descent) / 2.).as_f32());
        let mut root = div()
            .w(px(self.width))
            .text_size(px(14.))
            .line_height(px(20.));
        for name in ["box", "flex", "grid", "block"] {
            let observed = self.observed.clone();
            let mut item = div();
            if matches!(name, "flex" | "grid") {
                item = item
                    .child(div().w(px(30.)).h(px(30.)))
                    .child(div().w(px(30.)).h(px(30.)));
            }
            root = root.child(scope(item, Element::new("span", &[name])).observe_bounds(
                move |b, _, _| {
                    observed.borrow_mut().insert(name, b);
                },
            ));
        }
        let observed = self.observed.clone();
        div().child(scope(root,Element::new("main",&["root"]))
            .document(StyleContext::document(Arc::new(NativeStylesheet::parse(".box{display:inline-block;width:70px;height:20px}.flex{display:inline-flex}.grid{display:inline-grid;grid-template-columns:30px 30px;column-gap:20px}.block{display:block;height:15px}").unwrap()),Default::default(),&Default::default()))
            .observe_bounds(move|b,_,_|{observed.borrow_mut().insert("root",b);}))
    }
}
#[gpui::test]
fn inline_boxes_use_content_width_baselines_and_wrap_without_changing_inner_layout(
    cx: &mut TestAppContext,
) {
    let observed = Observed::default();
    let strut_descent = Rc::new(Cell::new(0.));
    let h = cx.add_window(|_, _| View {
        width: 140.,
        observed: observed.clone(),
        strut_descent: strut_descent.clone(),
    });
    for (width, rows) in [(140., 2.), (220., 1.)] {
        h.update(cx, |v, _, c| {
            v.width = width;
            c.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
            .unwrap();
        let o = observed.borrow();
        let line_height = 30. + strut_descent.get();
        assert_eq!(o["box"].size.width, px(70.));
        assert_eq!(o["box"].origin.y, px(10.));
        assert_eq!(o["flex"].size.width, px(60.));
        assert_eq!(o["flex"].origin.x, px(70.));
        assert_eq!(o["grid"].size.width, px(80.));
        assert_px(
            o["grid"].origin.y,
            px(if rows == 2. { line_height } else { 0. }),
        );
        assert_px(o["block"].origin.y, px(rows * line_height));
        assert_px(o["root"].size.height, px(rows * line_height + 15.));
    }
}

struct TextView {
    layouts: Rc<RefCell<Vec<gpui::TextLayout>>>,
    clicked: Rc<RefCell<usize>>,
    blank_lines: bool,
}
impl Render for TextView {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text_style = w.text_style();
        let width = w
            .text_system()
            .shape_line("aa bb".into(), px(14.), &[text_style.to_run(5)], None)
            .width
            + px(0.1);
        let first = gpui::StyledText::new("aa ");
        let second = gpui::StyledText::new(if self.blank_lines {
            "b\n\nc"
        } else {
            "bb cc dd"
        });
        *self.layouts.borrow_mut() = vec![first.layout().clone(), second.layout().clone()];
        let clicked = self.clicked.clone();
        let row = div()
            .w(width)
            .text_size(px(14.))
            .line_height(px(20.))
            .child(scope(div().child(first), Element::new("span", &["inline"])))
            .child(scope(
                div()
                    .id("second")
                    .bg(gpui::rgb(0x21b862))
                    .on_mouse_down(gpui::MouseButton::Left, move |_, _, _| {
                        *clicked.borrow_mut() += 1
                    })
                    .child(second),
                Element::new("span", &["inline"]),
            ));
        div().child(
            scope(row, Element::new("div", &["row"])).document(StyleContext::document(
                Arc::new(
                    NativeStylesheet::parse(if self.blank_lines {
                        ".inline{display:inline}.row{white-space:pre-wrap}"
                    } else {
                        ".inline{display:inline;width:999px;height:999px}.row{white-space:normal}"
                    })
                    .unwrap(),
                ),
                Default::default(),
                &Default::default(),
            )),
        )
    }
}
#[gpui::test]
fn adjacent_inline_text_continues_the_line_and_hits_wrapped_fragments(cx: &mut TestAppContext) {
    let layouts = Rc::new(RefCell::new(Vec::new()));
    let clicked = Rc::new(RefCell::new(0));
    let h = cx.add_window(|_, _| TextView {
        layouts: layouts.clone(),
        clicked: clicked.clone(),
        blank_lines: false,
    });
    cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
        .unwrap();
    let texts = layouts.borrow().clone();
    let aa = texts[0].position_for_index(0).unwrap();
    let bb = texts[1].position_for_index(0).unwrap();
    let cc = texts[1].position_for_index(3).unwrap();
    assert_eq!(aa.y, bb.y);
    assert!(bb.x > aa.x);
    assert!(cc.y > bb.y);
    assert!(cc.x < bb.x);
    for index in [0, 1, 3, 4, 6, 7] {
        let p = texts[1].position_for_index(index).unwrap() + gpui::point(px(0.1), px(2.));
        assert_eq!(
            texts[1].index_for_position(p),
            Ok(index),
            "source byte {index}"
        );
    }
    cx.update_window(h.into(), |_, w, c| {
        assert_eq!(
            w.test_solid_quad_count(gpui::rgb(0x21b862).into()),
            2,
            "each visual line paints a distinct background"
        );
        let send = |w: &mut Window, c: &mut gpui::App, p| {
            w.dispatch_event(
                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: p,
                    ..Default::default()
                }),
                c,
            );
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    position: p,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
        };
        send(w, c, aa + gpui::point(px(1.), px(2.)));
        assert_eq!(
            *clicked.borrow(),
            0,
            "gap in fragment union is not clickable"
        );
        send(w, c, cc + gpui::point(px(1.), px(2.)));
        assert_eq!(*clicked.borrow(), 1);
    })
    .unwrap();
}

#[gpui::test]
fn inline_preserved_blank_lines_keep_their_line_height(cx: &mut TestAppContext) {
    let layouts = Rc::new(RefCell::new(Vec::new()));
    cx.add_window(|_, _| TextView {
        layouts: layouts.clone(),
        clicked: Default::default(),
        blank_lines: true,
    });
    let texts = layouts.borrow();
    let b = texts[1].position_for_index(0).unwrap();
    let c = texts[1].position_for_index(3).unwrap();
    assert_eq!(c.y - b.y, px(40.));
    assert_eq!(
        texts[1].index_for_position(c + gpui::point(px(0.1), px(2.))),
        Ok(3)
    );
}

#[path = "support/inline_layout_fixture.rs"]
mod inline_layout_fixture;
use inline_layout_fixture::MixedBoxView;

fn assert_px(actual: Pixels, expected: Pixels) {
    assert!(
        (actual - expected).abs() < px(0.001),
        "expected {expected:?}, got {actual:?}"
    );
}

#[gpui::test]
fn mixed_inline_boxes_keep_margins_and_block_spacing(cx: &mut TestAppContext) {
    let observed = Observed::default();
    let h = cx.add_window(|_, _| MixedBoxView {
        observed: observed.clone(),
        width: 400.,
        margins: false,
        sizing: false,
        shifted: false,
        with_text: true,
        fixed_children: false,
    });
    let baseline = observed.borrow().clone();
    h.update(cx, |v, _, c| {
        v.margins = true;
        c.notify();
    })
    .unwrap();
    cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
        .unwrap();
    let rects = observed.borrow();
    assert_px(rects["first"].left() - baseline["first"].left(), px(10.));
    assert_px(rects["second"].left() - baseline["second"].left(), px(30.));
    assert_px(rects["first"].top() - rects["row"].top(), px(5.));
    assert_px(rects["block"].left() - rects["row"].left(), px(15.));
    assert_px(rects["block"].size.width, px(371.));
    assert_px(rects["block"].top() - baseline["block"].top(), px(21.));
    assert_px(
        rects["row"].size.height - baseline["row"].size.height,
        px(21.),
    );
}

#[gpui::test]
fn mixed_inline_percentages_and_shrink_to_fit_use_the_content_box(cx: &mut TestAppContext) {
    let observed = Observed::default();
    let h = cx.add_window(|_, _| MixedBoxView {
        observed: observed.clone(),
        width: 200.,
        margins: false,
        sizing: true,
        shifted: false,
        with_text: true,
        fixed_children: false,
    });
    for width in [200., 120., 200.] {
        h.update(cx, |v, _, c| {
            v.width = width;
            c.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
            .unwrap();
        let rects = observed.borrow();
        assert_eq!(
            rects["first"].size.width,
            px((width - 20.) / 2.),
            "percentage width at {width}"
        );
        assert_eq!(
            rects["second"].size.width,
            px(width - 20.),
            "shrink-to-fit at {width}"
        );
        assert!(rects["second"].right() <= rects["row"].right() - px(10.));
        assert_px(rects["block"].top(), rects["second"].bottom());
    }
    h.update(cx, |v, _, c| {
        v.fixed_children = true;
        c.notify();
    })
    .unwrap();
    cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
        .unwrap();
    assert_px(observed.borrow()["second"].size.width, px(240.));
}

struct FlexTextBaselineView {
    with_reference: bool,
    nested_inline_block: bool,
    display: &'static str,
    overflow: &'static str,
    padded_with_empty_tail: bool,
    observed: Observed,
    layouts: Rc<RefCell<Vec<gpui::TextLayout>>>,
}
impl Render for FlexTextBaselineView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let reference = gpui::StyledText::new("Ref");
        let text = gpui::StyledText::new("one\ntwo");
        *self.layouts.borrow_mut() = vec![reference.layout().clone(), text.layout().clone()];
        let mut row = div().w(px(300.)).text_size(px(14.)).line_height(px(20.));
        if self.with_reference {
            row = row.child(scope(
                div().child(reference),
                Element::new("span", &["reference"]),
            ));
        }
        let mut content = div().child(text);
        if self.padded_with_empty_tail {
            content = content.child(div().h(px(6.)));
        }
        let content = if self.nested_inline_block {
            scope(content, Element::new("span", &["blocked"])).into_any_element()
        } else {
            content.into_any_element()
        };
        let observed = self.observed.clone();
        row = row.child(
            scope(div().child(content), Element::new("span", &["atomic"])).observe_bounds(
                move |bounds, _, _| {
                    observed.borrow_mut().insert("atomic", bounds);
                },
            ),
        );
        let observed = self.observed.clone();
        row = row.child(
            scope(div(), Element::new("div", &["after"])).observe_bounds(move |bounds, _, _| {
                observed.borrow_mut().insert("after", bounds);
            }),
        );
        let observed = self.observed.clone();
        let css = format!(
            ".row{{white-space:pre-line}}.reference{{display:inline}}.atomic{{display:{};overflow:{};{}}}.blocked{{display:inline-block}}.after{{display:block;height:10px}}",
            self.display,
            self.overflow,
            if self.padded_with_empty_tail {
                "padding:3px 0 7px;margin-bottom:5px"
            } else {
                ""
            },
        );
        div().child(
            scope(row, Element::new("div", &["row"]))
                .document(StyleContext::document(
                    Arc::new(NativeStylesheet::parse(&css).unwrap()),
                    Default::default(),
                    &Default::default(),
                ))
                .observe_bounds(move |bounds, _, _| {
                    observed.borrow_mut().insert("row", bounds);
                }),
        )
    }
}

#[gpui::test]
fn multiline_inline_flex_aligns_its_first_text_baseline_in_both_inline_paths(
    cx: &mut TestAppContext,
) {
    for with_reference in [false, true] {
        let observed = Observed::default();
        let layouts = Rc::new(RefCell::new(Vec::new()));
        cx.add_window(|_, _| FlexTextBaselineView {
            with_reference,
            nested_inline_block: false,
            display: "inline-flex",
            overflow: "visible",
            padded_with_empty_tail: false,
            observed: observed.clone(),
            layouts: layouts.clone(),
        });
        let rects = observed.borrow();
        assert_px(rects["atomic"].size.height, px(40.));
        assert_px(rects["atomic"].top(), rects["row"].top());
        assert_px(rects["after"].top(), rects["atomic"].bottom());
        assert_px(rects["row"].size.height, px(50.));
        let text = layouts.borrow();
        let first_line = text[1].position_for_index(0).unwrap();
        let second_line = text[1].position_for_index(4).unwrap();
        assert_px(second_line.y - first_line.y, px(20.));
        if with_reference {
            assert_px(first_line.y, text[0].position_for_index(0).unwrap().y);
        }
    }
}

#[gpui::test]
fn inline_block_flex_items_use_their_first_baseline_after_blockification(cx: &mut TestAppContext) {
    let layouts = Rc::new(RefCell::new(Vec::new()));
    cx.add_window(|_, _| FlexTextBaselineView {
        with_reference: true,
        nested_inline_block: true,
        display: "inline-flex",
        overflow: "visible",
        padded_with_empty_tail: false,
        observed: Observed::default(),
        layouts: layouts.clone(),
    });
    let text = layouts.borrow();
    assert_px(
        text[0].position_for_index(0).unwrap().y,
        text[1].position_for_index(0).unwrap().y,
    );
}

#[gpui::test]
fn inline_block_uses_last_text_baseline_or_its_overflow_margin_edge(cx: &mut TestAppContext) {
    for overflow in ["visible", "hidden"] {
        let layouts = Rc::new(RefCell::new(Vec::new()));
        let observed = Observed::default();
        cx.add_window(|_, _| FlexTextBaselineView {
            with_reference: true,
            nested_inline_block: false,
            display: "inline-block",
            overflow,
            padded_with_empty_tail: true,
            observed: observed.clone(),
            layouts: layouts.clone(),
        });
        let text = layouts.borrow();
        let reference = text[0].position_for_index(0).unwrap();
        if overflow == "visible" {
            // Padding and an empty trailing block must not replace the last
            // in-flow text line as the baseline source.
            assert_px(reference.y, text[1].position_for_index(4).unwrap().y);
        } else {
            let lines = text[0].line_layouts();
            let line = &lines[0].unwrapped_layout;
            let baseline = line.ascent + (text[0].line_height() - line.ascent - line.descent) / 2.;
            let expected_top = observed.borrow()["atomic"].bottom() + px(5.) - baseline;
            assert_px(
                reference.y + baseline,
                observed.borrow()["atomic"].bottom() + px(5.),
            );
            // Hit testing must include the fractional strip at the top of the
            // text, not begin at the next snapped device-pixel boundary.
            assert_eq!(
                text[0].index_for_position(gpui::point(reference.x, expected_top + px(0.01))),
                Ok(0),
            );
        }
    }
}

#[gpui::test]
fn relative_inline_offsets_move_boxes_and_text_without_reflowing_siblings(cx: &mut TestAppContext) {
    for with_text in [false, true] {
        let observed = Observed::default();
        let h = cx.add_window(|_, _| MixedBoxView {
            observed: observed.clone(),
            width: 400.,
            margins: false,
            sizing: false,
            shifted: false,
            with_text,
            fixed_children: false,
        });
        let baseline = observed.borrow().clone();
        h.update(cx, |v, _, c| {
            v.shifted = true;
            c.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
            .unwrap();
        {
            let rects = observed.borrow();
            assert_px(rects["first"].left() - baseline["first"].left(), px(11.));
            assert_px(rects["first"].top() - baseline["first"].top(), px(7.));
            assert_eq!(rects["second"], baseline["second"]);
            assert_eq!(rects["block"], baseline["block"]);
            assert_eq!(rects["row"], baseline["row"]);
            if with_text {
                assert_px(rects["text"].left() - baseline["text"].left(), px(5.));
                assert_px(rects["text"].top() - baseline["text"].top(), px(3.));
            }
        }
        h.update(cx, |v, _, c| {
            v.shifted = false;
            c.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, c| w.draw(c).clear(c))
            .unwrap();
        assert_eq!(
            *observed.borrow(),
            baseline,
            "removing CSS restores the original layout"
        );
    }
}
