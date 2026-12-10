#![cfg(feature = "visual-tests")]
use gpui::{AppContext, Context, Render, TestAppContext, Window, div, prelude::*, px, rgb};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use twilight_theme::native_style::{Element, NativeStylesheet};
use twilight_ui::native_style_scope::{StyleContext, scope};
type Events = Rc<RefCell<Vec<&'static str>>>;
struct View {
    css: &'static str,
    nested: bool,
    deferred: bool,
    events: Events,
}
fn leaf(name: &'static str, color: u32, events: Events) -> gpui::AnyElement {
    scope(
        div()
            .id(name)
            .absolute()
            .top_0()
            .left_0()
            .size(px(80.))
            .bg(rgb(color))
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, c| {
                events.borrow_mut().push(name);
                c.stop_propagation();
            }),
        Element::new("div", &[name]),
    )
    .into_any_element()
}
impl Render for View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let first = leaf("first", 0xaa2222, self.events.clone());
        let first = if self.nested {
            scope(
                div().size(px(100.)).child(first),
                Element::new("div", &["group"]),
            )
            .into_any_element()
        } else {
            first
        };
        let sheet = Arc::new(NativeStylesheet::parse(self.css).unwrap());
        let document = StyleContext::document(sheet, Default::default(), &Default::default());
        if self.css.contains("isolation") {
            assert_eq!(
                document
                    .compute(Element::new("div", &["group"]))
                    .patch
                    .isolation,
                Some(true)
            );
        }
        let second = leaf("second", 0x22aa22, self.events.clone());
        let second = if self.deferred {
            gpui::deferred(second).into_any_element()
        } else {
            second
        };
        scope(
            div()
                .relative()
                .size(px(120.))
                .bg(rgb(0x2222aa))
                .child(first)
                .child(second),
            Element::new("main", &["root"]),
        )
        .document(document)
    }
}
#[gpui::test]
fn stacking_order_and_pointer_target_follow_contexts_and_reset(cx: &mut TestAppContext) {
    let events = Events::default();
    let h = cx.add_window(|_, _| View {
        css: ".first{z-index:5}.second{z-index:1}",
        nested: false,
        deferred: false,
        events: events.clone(),
    });
    for (css, nested, top) in [
        (".first{z-index:5}.second{z-index:1}", false, "first"),
        (".first{z-index:-1}.second{z-index:-2}", false, "first"),
        (
            ".first{z-index:5}.second{z-index:1}.group{isolation:isolate}",
            true,
            "second",
        ),
        (".first{z-index:5}.second{z-index:1}", true, "first"),
        (
            ".first{z-index:5}.second{z-index:1}.group{opacity:.5}",
            true,
            "second",
        ),
        (".first{z-index:auto}.second{z-index:auto}", false, "second"),
        ("", false, "second"),
    ] {
        h.update(cx, |v, _, c| {
            v.css = css;
            v.nested = nested;
            c.notify();
        })
        .unwrap();
        cx.run_until_parked();
        for _ in 0..2 {
            cx.update_window(h.into(), |_, w, c| {
                w.draw(c).clear(c);
                // Alpha modulation changes the first quad's color in the opacity case.
                if !css.contains("opacity") {
                    let red = w.test_solid_quad_order(rgb(0xaa2222).into()).unwrap();
                    let green = w.test_solid_quad_order(rgb(0x22aa22).into()).unwrap();
                    let blue = w.test_solid_quad_order(rgb(0x2222aa).into()).unwrap();
                    assert!(
                        blue < red && blue < green,
                        "context background must precede negative descendants: {css}"
                    );
                    assert_eq!(red > green, top == "first", "{css}");
                }
                events.borrow_mut().clear();
                let position = gpui::point(px(20.), px(20.));
                w.dispatch_event(
                    gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    c,
                );
                w.dispatch_event(
                    gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                        position,
                        button: gpui::MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    c,
                );
                assert_eq!(&*events.borrow(), &[top], "{css}");
            })
            .unwrap();
        }
    }
    h.update(cx, |v, _, c| {
        v.css = ".first{z-index:100}.second{z-index:-100}";
        v.deferred = true;
        c.notify();
    })
    .unwrap();
    cx.update_window(h.into(), |_, w, c| {
        w.draw(c).clear(c);
        assert!(
            w.test_solid_quad_order(rgb(0x22aa22).into())
                > w.test_solid_quad_order(rgb(0xaa2222).into()),
            "native deferred overlays retain top-layer order"
        );
        events.borrow_mut().clear();
        let position = gpui::point(px(20.), px(20.));
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position,
                ..Default::default()
            }),
            c,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                button: gpui::MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            c,
        );
        assert_eq!(&*events.borrow(), &["second"]);
    })
    .unwrap();
}
