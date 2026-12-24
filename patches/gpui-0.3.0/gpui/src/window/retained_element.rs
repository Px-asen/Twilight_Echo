//! One-shot drawing of an unmounted presentation, without an interaction tree.
use super::*;

impl Window {
    /// Lay out and paint a detached presentation into retained drawing commands.
    /// Call during prepaint, with independent view/scroll state. The temporary
    /// frame's hitboxes, listeners, tab stops, accessibility and element states
    /// are discarded; the active frame is neither presented nor modified.
    pub fn snapshot_element(
        &mut self,
        bounds: Bounds<Pixels>,
        cx: &mut App,
        mut build: impl FnMut(&mut Window, &mut App) -> AnyElement,
    ) -> ScenePaintSnapshot {
        self.snapshot_element_impl(bounds, cx, &mut build, false)
    }

    /// Acceptance variant: checks the same production capture transaction on
    /// a real window, including a denied focus request and restored input tree.
    pub fn snapshot_element_checked(
        &mut self,
        bounds: Bounds<Pixels>,
        cx: &mut App,
        mut build: impl FnMut(&mut Window, &mut App) -> AnyElement,
    ) -> ScenePaintSnapshot {
        self.snapshot_element_impl(bounds, cx, &mut build, true)
    }

    fn snapshot_element_impl(
        &mut self,
        bounds: Bounds<Pixels>,
        cx: &mut App,
        build: &mut impl FnMut(&mut Window, &mut App) -> AnyElement,
        checked: bool,
    ) -> ScenePaintSnapshot {
        self.invalidator.debug_assert_prepaint();
        let signature = |frame: &Frame| {
            [
                frame.hitboxes.len(),
                frame.dispatch_tree.len(),
                frame.mouse_listeners.len(),
                frame.input_handlers.len(),
                frame.cursor_styles.len(),
                frame.tab_stops.insertion_history.len(),
                frame.deferred_draws.len(),
                frame.scene.len(),
            ]
        };
        let before = checked.then(|| {
            (
                signature(&self.next_frame),
                signature(&self.rendered_frame),
                self.focus,
                self.a11y.is_enabled(),
                self.a11y.is_active(),
            )
        });
        let fresh = || Frame::new(DispatchTree::new(cx.keymap.clone(), cx.actions.clone()));
        let next = mem::replace(&mut self.next_frame, fresh());
        let rendered = mem::replace(&mut self.rendered_frame, fresh());
        let layout = self.layout_engine.replace(TaffyLayoutEngine::new());
        let ids = mem::take(&mut self.element_id_stack);
        let styles = self.text_style_stack.clone();
        let offsets = mem::take(&mut self.element_offset_stack);
        let masks = mem::replace(&mut self.content_mask_stack, vec![ContentMask { bounds }]);
        let opacity = mem::replace(&mut self.element_opacity, 1.);
        let pointer_events = mem::replace(&mut self.pointer_events, true);
        let css_visible = mem::replace(&mut self.css_visible, true);
        let css_stacking = mem::take(&mut self.css_stacking);
        let css_inline_layout=mem::replace(&mut self.css_inline_layout,false);
        let pointer_ancestors = mem::take(&mut self.pointer_ancestors);
        let refreshing = mem::replace(&mut self.refreshing, true);
        let retry = self.layout_retry_requested;
        let pass = self.layout_pass;
        let focus_enabled = mem::replace(&mut self.focus_enabled, false);
        let autoscroll = self.requested_autoscroll.take();
        let hit_test = mem::take(&mut self.mouse_hit_test);
        let a11y = mem::replace(
            &mut self.a11y,
            A11y::new(Arc::new(AtomicBool::new(false)), true, None),
        );
        let lines = self.text_system.layout_index();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if checked {
                let focus = cx.focus_handle();
                let before = self.focus;
                focus.focus(self, cx);
                assert_eq!(
                    self.focus, before,
                    "retained presentation changed live focus"
                );
            }
            let mut attempts = 0;
            let mut element = loop {
                attempts += 1;
                self.layout_pass = self.layout_pass.wrapping_add(1);
                self.layout_retry_requested = false;
                self.text_style_stack.clone_from(&styles);
                let attempt = self.transact(|window| {
                    let mut element = build(window, cx);
                    element.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                    window.prepaint_deferred_draws(0, cx);
                    if window.layout_retry_requested && attempts < 8 {
                        Err(())
                    } else {
                        Ok(element)
                    }
                });
                if let Ok(element) = attempt {
                    break element;
                }
            };
            self.invalidator.set_phase(DrawPhase::Paint);
            self.text_style_stack.clone_from(&styles);
            element.paint(self, cx);
            self.paint_deferred_draws(cx);
            if checked {
                assert!(
                    !self.a11y.is_enabled() && !self.a11y.is_active(),
                    "retained presentation exposed an accessibility tree"
                );
                assert!(
                    self.next_frame.scene.len() > 0,
                    "retained presentation produced no paint"
                );
            }
            self.snapshot_in_use.set(true);
            ScenePaintSnapshot(mem::take(&mut self.next_frame.scene))
        }));
        self.invalidator.set_phase(DrawPhase::Prepaint);
        self.next_frame = next;
        self.rendered_frame = rendered;
        self.layout_engine = layout;
        self.element_id_stack = ids;
        self.text_style_stack = styles;
        self.element_offset_stack = offsets;
        self.content_mask_stack = masks;
        self.element_opacity = opacity;
        self.pointer_events = pointer_events;
        self.css_visible = css_visible;
        self.css_stacking = css_stacking;
        self.css_inline_layout=css_inline_layout;
        self.pointer_ancestors = pointer_ancestors;
        self.refreshing = refreshing;
        self.layout_retry_requested = retry;
        self.layout_pass = pass;
        self.focus_enabled = focus_enabled;
        self.requested_autoscroll = autoscroll;
        self.mouse_hit_test = hit_test;
        self.a11y = a11y;
        self.text_system.truncate_layouts(lines);
        if let Some((next, rendered, focus, enabled, active)) = before {
            assert_eq!(
                signature(&self.next_frame),
                next,
                "retained presentation leaked live input or paint"
            );
            assert_eq!(
                signature(&self.rendered_frame),
                rendered,
                "retained presentation changed previous input"
            );
            assert_eq!(self.focus, focus, "retained presentation moved live focus");
            assert_eq!(
                (self.a11y.is_enabled(), self.a11y.is_active()),
                (enabled, active)
            );
        }
        match result {
            Ok(snapshot) => snapshot,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TestAppContext, canvas, div, prelude::*, rgb};
    use std::cell::Cell;

    struct Probe {
        focus: FocusHandle,
        inspected: Rc<Cell<bool>>,
    }
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let focus = self.focus.clone();
            let inspected = self.inspected.clone();
            canvas(
                move |bounds, window, cx| {
                    let counts = |w: &Window| {
                        [
                            w.next_frame.hitboxes.len(),
                            w.next_frame.dispatch_tree.len(),
                            w.next_frame.mouse_listeners.len(),
                            w.next_frame.input_handlers.len(),
                            w.next_frame.cursor_styles.len(),
                            w.next_frame.tab_stops.insertion_history.len(),
                            w.next_frame.scene.len(),
                        ]
                    };
                    let before = counts(window);
                    let current_focus = window.focus;
                    let snapshot = window.snapshot_element(bounds, cx, |window, cx| {
                        focus.focus(window, cx);
                        div()
                            .id("detached-button")
                            .size_full()
                            .bg(rgb(0x123456))
                            .track_focus(&focus)
                            .tab_stop(true)
                            .cursor_pointer()
                            .on_click(|_, _, _| panic!("retained control accepted input"))
                            .child("retained only")
                            .into_any_element()
                    });
                    assert!(snapshot.0.len() > 0);
                    assert_eq!(
                        before,
                        counts(window),
                        "temporary frame leaked interaction or paint"
                    );
                    assert_eq!(current_focus, window.focus, "temporary view moved focus");
                    inspected.set(true);
                    snapshot
                },
                |_, snapshot, window, _| window.paint_snapshot(&snapshot, Point::default()),
            )
            .size_full()
        }
    }

    #[gpui::test]
    fn detached_snapshot_discards_input_and_preserves_live_focus(cx: &mut TestAppContext) {
        let inspected = Rc::new(Cell::new(false));
        let window = cx.add_window({
            let inspected = inspected.clone();
            move |_, cx| Probe {
                focus: cx.focus_handle(),
                inspected,
            }
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
        assert!(inspected.get());
    }
}
