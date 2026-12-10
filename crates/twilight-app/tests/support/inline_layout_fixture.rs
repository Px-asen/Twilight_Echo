use gpui::{Bounds, Context, Pixels, Render, Window, div, prelude::*, px};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};
use twilight_theme::native_style::{Element, NativeStylesheet};
use twilight_ui::native_style_scope::{StyleContext, scope};
pub type Observed = Rc<RefCell<BTreeMap<&'static str, Bounds<Pixels>>>>;
pub struct MixedBoxView {
    pub observed: Observed,
    pub width: f32,
    pub margins: bool,
    pub sizing: bool,
    pub shifted: bool,
    pub with_text: bool,
    pub fixed_children: bool,
}
impl Render for MixedBoxView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut row = div()
            .w(px(self.width))
            .bg(gpui::rgb(0xe7edf3))
            .text_color(gpui::rgb(0x162435))
            .font_family("Inter")
            .text_size(px(14.))
            .line_height(px(20.));
        if self.with_text {
            let observed = self.observed.clone();
            row = row.child(
                scope(div().child("A"), Element::new("span", &["text"])).observe_bounds(
                    move |bounds, _, _| {
                        observed.borrow_mut().insert("text", bounds);
                    },
                ),
            );
        }
        for name in ["first", "second", "block"] {
            let observed = self.observed.clone();
            let mut child = div().bg(gpui::rgb(match name {
                "first" => 0x388d68,
                "second" => 0x447db2,
                _ => 0xc07854,
            }));
            if self.sizing && name == "second" {
                for _ in 0..2 {
                    child = child.child(if self.fixed_children {
                        div().w(px(120.)).min_w(px(0.)).h(px(20.))
                    } else {
                        div()
                            .min_w(px(0.))
                            .child("aa bb cc dd ee ff gg hh ii jj kk ll")
                    });
                }
            }
            row = row.child(scope(child, Element::new("span", &[name])).observe_bounds(
                move |bounds, _, _| {
                    observed.borrow_mut().insert(name, bounds);
                },
            ));
        }
        let mut css = String::from(
            ".text{display:inline}.first,.second{display:inline-block;width:30px;height:20px}.block{display:block;height:10px}",
        );
        if self.margins {
            css.push_str(".first{margin:5px 20px 7px 10px}.block{margin:9px 14px 12px 15px}");
        }
        if self.sizing {
            css.push_str(".row{padding:10px;box-sizing:border-box}.first{width:50%}.second{display:inline-flex;width:auto;height:auto}");
        }
        if self.shifted {
            css.push_str(".first{position:relative;left:11px;top:7px}.text{position:relative;left:5px;top:3px}");
        }
        let observed = self.observed.clone();
        div().size_full().bg(gpui::rgb(0xffffff)).p(px(20.)).child(
            div().w(px(400.)).child(
                scope(row, Element::new("main", &["row"]))
                    .document(StyleContext::document(
                        Arc::new(NativeStylesheet::parse(&css).unwrap()),
                        Default::default(),
                        &Default::default(),
                    ))
                    .observe_bounds(move |bounds, _, _| {
                        observed.borrow_mut().insert("row", bounds);
                    }),
            ),
        )
    }
}
