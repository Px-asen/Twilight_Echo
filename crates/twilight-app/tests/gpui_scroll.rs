#![cfg(feature = "visual-tests")]

use gpui::{
    div, point, prelude::*, px, uniform_list, Context, PlatformInput, ScrollDelta, ScrollEvent,
    ScrollHandle, ScrollStrategy, TestAppContext, UniformListScrollHandle, Window,
};
use std::time::Duration;

struct ScrollView(Option<UniformListScrollHandle>, ScrollHandle);

impl Render for ScrollView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if let Some(list) = &self.0 {
            uniform_list("list", 100, |range, _, _| {
                range.map(|_| div().h(px(20.))).collect()
            })
            .track_scroll(list)
            .line_height(px(20.))
            .size(px(200.))
            .into_any_element()
        } else {
            div()
                .id("page")
                .line_height(px(20.))
                .size(px(200.))
                .overflow_y_scroll()
                .track_scroll(&self.1)
                .child(div().h(px(2000.)))
                .into_any_element()
        }
    }
}

#[test]
fn wheel_glides_and_yields_to_direct_input() {
    for virtualized in [false, true] {
        let mut cx = TestAppContext::single();
        let list = virtualized.then(UniformListScrollHandle::new);
        let scroll = list
            .as_ref()
            .map(|l| l.0.borrow().base_handle.clone())
            .unwrap_or_default();
        let h = cx.add_window(|_, _| ScrollView(list.clone(), scroll.clone()));
        cx.update_window(h.into(), |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        let send = |cx: &mut TestAppContext, delta| {
            cx.update_window(h.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(50.), px(50.)),
                        delta,
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
        };
        let tick = |cx: &mut TestAppContext, ms| {
            cx.dispatcher.advance_clock(Duration::from_millis(ms));
            cx.update_window(h.into(), |_, w, cx| {
                w.simulate_next_frame(cx);
                w.draw(cx).clear(cx);
            })
            .unwrap();
            scroll.offset().y
        };
        let wheel = |lines| ScrollDelta::Lines(point(0., lines));
        send(&mut cx, wheel(-3.));
        assert_eq!(scroll.offset().y, px(0.));
        let first = tick(&mut cx, 16);
        let second = tick(&mut cx, 16);
        assert!(px(0.) > first && first > second && second > px(-60.));
        send(&mut cx, wheel(-3.));
        assert!(tick(&mut cx, 16) < second);
        assert_eq!(tick(&mut cx, 160), px(-120.));

        send(&mut cx, wheel(-3.));
        let mid = tick(&mut cx, 40);
        send(&mut cx, wheel(3.));
        assert!(tick(&mut cx, 16) > mid);
        let precise = scroll.offset().y - px(7.);
        send(&mut cx, ScrollDelta::Pixels(point(px(0.), px(-7.))));
        assert_eq!(scroll.offset().y, precise);
        assert_eq!(tick(&mut cx, 180), precise);

        send(&mut cx, wheel(-3.));
        tick(&mut cx, 40);
        if let Some(list) = &list {
            list.scroll_to_item_strict(10, ScrollStrategy::Top);
        } else {
            scroll.set_offset(point(px(0.), px(-200.)));
        }
        assert_eq!(tick(&mut cx, 16), px(-200.));
        assert_eq!(tick(&mut cx, 180), px(-200.));
        send(&mut cx, wheel(100.));
        assert_eq!(tick(&mut cx, 180), px(0.));
        send(&mut cx, wheel(-0.5));
        assert_eq!(scroll.offset().y, px(-10.));
        cx.update(|cx| cx.set_reduce_motion(true));
        send(&mut cx, wheel(-3.));
        assert_eq!(scroll.offset().y, px(-70.));
    }
}
