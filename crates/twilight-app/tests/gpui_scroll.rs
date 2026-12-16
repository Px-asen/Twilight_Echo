#![cfg(feature = "visual-tests")]

use gpui::{
    div, list, point, prelude::*, px, uniform_list, Context, ListAlignment, ListOffset, ListState,
    PlatformInput, ScrollDelta, ScrollEvent, ScrollHandle, ScrollStrategy, TestAppContext,
    UniformListScrollHandle, Window, WindowHandle,
};
use std::time::Duration;

struct ScrollView(Option<UniformListScrollHandle>, ScrollHandle, f32);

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
                .child(div().h(px(self.2)))
                .into_any_element()
        }
    }
}

fn send<V: 'static>(cx: &mut TestAppContext, h: WindowHandle<V>, delta: ScrollDelta) {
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
}

fn frame<V: 'static>(cx: &mut TestAppContext, h: WindowHandle<V>, ms: u64) -> usize {
    cx.dispatcher.advance_clock(Duration::from_millis(ms));
    cx.update_window(h.into(), |_, w, cx| {
        let callbacks = w.simulate_next_frame(cx);
        w.draw(cx).clear(cx);
        callbacks
    })
    .unwrap()
}

fn settle<V: 'static>(cx: &mut TestAppContext, h: WindowHandle<V>) {
    for _ in 0..40 {
        if frame(cx, h, 16) == 0 {
            return;
        }
    }
    panic!("wheel still requesting frames after 640 ms");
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
        let h = cx.add_window(|_, _| ScrollView(list.clone(), scroll.clone(), 2000.));
        cx.update_window(h.into(), |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        let send = |cx: &mut TestAppContext, delta| send(cx, h, delta);
        let tick = |cx: &mut TestAppContext, ms| {
            frame(cx, h, ms);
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
        settle(&mut cx, h);
        assert_eq!(scroll.offset().y, px(-120.));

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
        settle(&mut cx, h);
        assert_eq!(scroll.offset().y, px(0.));
        send(&mut cx, wheel(-0.5));
        let fractional = tick(&mut cx, 16);
        assert!(px(0.) > fractional && fractional > px(-10.));
        settle(&mut cx, h);
        assert_eq!(scroll.offset().y, px(-10.));
        cx.update(|cx| cx.set_reduce_motion(true));
        send(&mut cx, wheel(-3.));
        assert_eq!(scroll.offset().y, px(-70.));
    }
}

#[test]
fn wheel_stops_requesting_frames_when_content_shrinks() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::default();
    let h = cx.add_window(|_, _| ScrollView(None, scroll.clone(), 700.));
    scroll.set_offset(point(px(0.), px(-100.)));
    frame(&mut cx, h, 6);
    send(&mut cx, h, ScrollDelta::Lines(point(0., -3.)));
    frame(&mut cx, h, 6);
    assert!(scroll.offset().y < px(-100.) && scroll.offset().y > px(-140.));
    h.update(&mut cx, |v, _, cx| {
        v.2 = 340.;
        cx.notify();
    })
    .unwrap();
    frame(&mut cx, h, 6);
    assert_eq!(scroll.max_offset().y, px(140.));
    settle(&mut cx, h);
    assert_eq!(scroll.offset().y, px(-140.));
}

struct VariableList(ListState);

impl Render for VariableList {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        list(self.0.clone(), |_, _, _| div().h(px(20.)).into_any_element()).size(px(200.))
    }
}

#[test]
fn list_navigation_cancels_pending_wheel_frames() {
    let mut cx = TestAppContext::single();
    let state = ListState::new(100, ListAlignment::Top, px(20.));
    let h = cx.add_window(|_, _| VariableList(state.clone()));
    let mut check = |navigate: fn(&ListState)| {
        state.scroll_to(ListOffset::default());
        frame(&mut cx, h, 16);
        send(&mut cx, h, ScrollDelta::Lines(point(0., -3.)));
        assert_eq!(frame(&mut cx, h, 16), 1);
        assert_ne!(state.logical_scroll_top(), ListOffset::default());
        navigate(&state);
        let target = state.logical_scroll_top();
        // The queued callback must neither move the new anchor nor queue a successor.
        cx.dispatcher.advance_clock(Duration::from_millis(16));
        cx.update_window(h.into(), |_, w, cx| {
            assert_eq!(w.simulate_next_frame(cx), 1);
            assert_eq!(state.logical_scroll_top(), target);
            assert_eq!(w.simulate_next_frame(cx), 0);
        })
        .unwrap();
    };
    check(|s| s.scroll_to(ListOffset { item_ix: 8, offset_in_item: px(0.) }));
    check(|s| s.scroll_to_reveal_item(15));
    check(|s| s.scroll_by(px(10.)));
    check(ListState::scroll_to_end);
    check(|s| s.reset(100));
    check(|s| s.reset_with_uniform_height(100, px(20.)));
    check(|s| s.set_offset_from_scrollbar(point(px(0.), px(-20.))));
    check(ListState::scrollbar_drag_started);
}
