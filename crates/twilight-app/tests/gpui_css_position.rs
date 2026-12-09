#![cfg(feature = "visual-tests")]
use gpui::{
    Bounds, Context, Pixels, Render, TestAppContext, Window, div, prelude::*, px,
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};
use twilight_theme::native_style::{Element, NativeStylesheet};
use twilight_ui::native_style_scope::{StyleContext, scope};
type Rects = Rc<RefCell<BTreeMap<&'static str, Bounds<Pixels>>>>;
struct View {
    rects: Rects,
}
impl Render for View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut inner = div().w(px(100.)).h(px(100.)).ml(px(40.));
        for name in ["absolute", "fixed", "relative"] {
            let rects = self.rects.clone();
            inner = inner.child(
                scope(div().size(px(20.)), Element::new("div", &[name])).observe_bounds(
                    move |b, _, _| {
                        rects.borrow_mut().insert(name, b);
                    },
                ),
            );
        }
        let inner = scope(inner, Element::new("div", &["static"]));
        div().child(scope(div().relative().w(px(200.)).h(px(200.)).mt(px(10.)).ml(px(10.)).child(inner),Element::new("main",&["root"]))
            .document(StyleContext::document(Arc::new(NativeStylesheet::parse(".static{position:static}.absolute{position:absolute;left:20px;top:30px}.fixed{position:fixed;left:5px;top:7px}.relative{position:relative;left:3px;top:4px}").unwrap()),Default::default(),&Default::default())))
    }
}
#[gpui::test]
fn css_positions_resolve_against_the_correct_containing_block(cx: &mut TestAppContext) {
    let rects = Rects::default();
    cx.add_window(|_, _| View {
        rects: rects.clone(),
    });
    let r = rects.borrow();
    assert_eq!(r["absolute"].origin, gpui::point(px(30.), px(40.)));
    assert_eq!(r["fixed"].origin, gpui::point(px(5.), px(7.)));
    assert_eq!(r["relative"].origin, gpui::point(px(53.), px(14.)));
}
