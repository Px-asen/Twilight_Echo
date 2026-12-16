#![cfg(feature = "visual-tests")]

use gpui::{Context, FocusHandle, Role, TestAppContext, Window, div, prelude::*};
use std::time::Duration;

struct PlayerButton {
    label: &'static str,
    focus: FocusHandle,
    renders: usize,
}

impl Render for PlayerButton {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        div()
            .id("playback")
            .role(Role::Button)
            .track_focus(&self.focus)
            .aria_label(self.label)
    }
}

#[gpui::test]
fn idle_window_publishes_the_last_throttled_change(cx: &mut TestAppContext) {
    let h = cx.add_window(|window, cx| {
        window.test_enable_accessibility();
        PlayerButton {
            label: "Play",
            focus: cx.focus_handle(),
            renders: 0,
        }
    });
    let advance = |cx: &mut TestAppContext, ms| {
        cx.dispatcher.advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    // Test mode automatically draws dirty windows. Don't force a draw while inspecting.
    let tree = |cx: &mut TestAppContext| {
        cx.update_window(h.into(), |_, w, _| w.debug_a11y_tree_json().unwrap())
            .unwrap()
    };

    advance(cx, 50);
    h.update(cx, |v, _, cx| {
        v.label = "Pause";
        cx.notify();
    })
    .unwrap();
    assert!(tree(cx).contains("Play"));
    advance(cx, 99);
    assert!(!tree(cx).contains("Pause"));
    advance(cx, 1);
    assert!(tree(cx).contains("Pause"), "the timer must update an idle window");

    // An immediate focus update supersedes a second pending timer.
    advance(cx, 20);
    h.update(cx, |v, _, cx| {
        v.label = "Resume";
        cx.notify();
    })
    .unwrap();
    assert!(tree(cx).contains("Pause"));
    h.update(cx, |v, window, cx| {
        window.focus(&v.focus, cx);
    })
    .unwrap();
    assert!(tree(cx).contains("Resume"));
    let renders = cx.update(|cx| h.read(cx).unwrap().renders);
    advance(cx, 150);
    assert_eq!(cx.update(|cx| h.read(cx).unwrap().renders), renders);
}

#[gpui::test]
fn duplicate_accessibility_id_keeps_the_first_node_and_its_siblings(cx: &mut TestAppContext) {
    struct DuplicateLabels;

    impl Render for DuplicateLabels {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(div().id("track").role(Role::Label).aria_label("First track"))
                .child(div().id("track").role(Role::Label).aria_label("Duplicate track"))
                .child(div().id("artist").role(Role::Label).aria_label("Artist name"))
        }
    }

    let h = cx.add_window(|window, _| {
        window.test_enable_accessibility();
        DuplicateLabels
    });
    let tree = cx.update_window(h.into(), |_, w, _| w.debug_a11y_tree_json().unwrap()).unwrap();
    assert!(tree.contains("First track"));
    assert!(!tree.contains("Duplicate track"));
    assert!(tree.contains("Artist name"));
}
