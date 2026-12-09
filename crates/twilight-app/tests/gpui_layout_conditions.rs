#![cfg(feature = "visual-tests")]
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Element, ElementId, EntityId, FocusHandle,
    GlobalElementId, HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement, LayoutId,
    ParentElement, Pixels, Render, Size, StatefulInteractiveElement, Styled, TestAppContext, Window, div, px,
    size,
};
use std::{cell::RefCell, rc::Rc};

#[test]
fn css_outset_shadow_matches_gpu_record_layout() {
    assert_eq!(std::mem::size_of::<gpui::Shadow>(), 128);
    assert_eq!(std::mem::offset_of!(gpui::Shadow, outset_cutout), 108);
    assert_eq!(std::mem::offset_of!(gpui::Shadow, cutout_bounds), 112);
}

#[derive(Default)]
struct Measurements {
    measured: Option<Size<Pixels>>,
    state_ids: Vec<EntityId>,
    initializations: usize,
    paints: usize,
    prepaints: usize,
    cycle: bool,
}
struct RetainedFocus {
    focus: FocusHandle,
}
struct ConditionView {
    measurements: Rc<RefCell<Measurements>>,
}
impl Render for ConditionView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        ConditionMeter {
            measurements: self.measurements.clone(),
            drawn: None,
        }
    }
}
struct ConditionMeter {
    measurements: Rc<RefCell<Measurements>>,
    drawn: Option<AnyElement>,
}
impl Element for ConditionMeter {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        Some("condition-meter".into())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let measurements = self.measurements.clone();
        let state = window.use_keyed_state("retained-focus", cx, move |_, cx| {
            measurements.borrow_mut().initializations += 1;
            RetainedFocus {
                focus: cx.focus_handle(),
            }
        });
        self.measurements
            .borrow_mut()
            .state_ids
            .push(state.entity_id());
        let focus = state.read(cx).focus.clone();
        if window.focused(cx).is_none() {
            window.focus(&focus, cx);
        }
        let mut drawn = div()
            .id("condition-child")
            .role(gpui::Role::Button)
            .track_focus(&focus)
            .w(px(600.))
            .h(px(600.))
            .p(px(40.))
            .border(px(10.))
            .bg(gpui::rgb(0x123456))
            .into_any_element();
        let id = drawn.request_layout(window, cx);
        self.drawn = Some(drawn);
        (id, id)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        id: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let measured = window.layout_content_size(*id);
        let mut state = self.measurements.borrow_mut();
        state.prepaints += 1;
        if state.measured != Some(measured) || state.cycle {
            state.measured = Some(measured);
            window.request_layout_retry();
        }
        drop(state);
        let bounds = window.layout_bounds(*id);
        window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.drawn.as_mut().unwrap().prepaint(window, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.measurements.borrow_mut().paints += 1;
        self.drawn.as_mut().unwrap().paint(window, cx);
    }
}

#[gpui::test]
fn layout_conditions_retry_before_paint_and_keep_focus_state(cx: &mut TestAppContext) {
    let measurements = Rc::new(RefCell::new(Measurements::default()));
    let window = cx.add_window(|window, _| {
        window.test_enable_accessibility();
        ConditionView {
            measurements: measurements.clone(),
        }
    });
    cx.update_window(window.into(), |_, window, cx| {
        // App::open_window draws once before returning. Inspect that frame,
        // rather than accidentally counting another explicit draw as a retry.
        let state = measurements.borrow();
        assert_eq!(state.measured, Some(size(px(500.), px(500.))));
        assert_eq!(state.prepaints, 2);
        assert_eq!(state.paints, 1);
        assert_eq!(state.initializations, 1);
        assert_eq!(state.state_ids.len(), 2);
        assert_eq!(state.state_ids[0], state.state_ids[1]);
        assert!(window.focused(cx).is_some());
        let a11y: serde_json::Value = serde_json::from_str(
            &window
                .debug_a11y_tree_json()
                .expect("accepted frame accessibility tree"),
        )
        .unwrap();
        assert_eq!(a11y["frame"]["node_count"], 2);
        assert_eq!(a11y["frame"]["frame_number"], 1);
        assert!(a11y["gpui_focus"].is_string());
        // Exactly one meter hitbox and one interactive child survive rollback.
        assert_eq!(window.test_rendered_hitbox_count(), 2);
        drop(state);
        window.refresh();
        window.draw(cx).clear(cx);
        let state = measurements.borrow();
        assert_eq!(state.prepaints, 3, "unchanged second frame must not retry");
        assert_eq!(state.paints, 2);
        assert_eq!(state.initializations, 1);
    })
    .unwrap();
}

#[gpui::test]
fn layout_condition_cycles_are_bounded_and_paint_once(cx: &mut TestAppContext) {
    let measurements = Rc::new(RefCell::new(Measurements {
        cycle: true,
        ..Default::default()
    }));
    let window = cx.add_window(|_, _| ConditionView {
        measurements: measurements.clone(),
    });
    cx.update_window(window.into(), |_, window, cx| {
        let state = measurements.borrow();
        assert_eq!(state.prepaints, 8);
        assert_eq!(state.paints, 1);
        assert_eq!(state.initializations, 1);
        assert!(state.state_ids.iter().all(|id| *id == state.state_ids[0]));
        assert_eq!(window.test_rendered_hitbox_count(), 2);
        drop(state);
        window.refresh();
        window.draw(cx).clear(cx);
        let state = measurements.borrow();
        assert_eq!(
            state.prepaints, 16,
            "each of two frames has exactly eight bounded passes"
        );
        assert_eq!(
            state.paints, 2,
            "a cycle may submit only one paint per frame"
        );
        assert_eq!(state.initializations, 1);
    })
    .unwrap();
}

type ContentBoxes = Rc<RefCell<Vec<(bool, bool, Size<Pixels>)>>>;
struct ContentBoxMeter {
    x: bool,
    y: bool,
    boxes: ContentBoxes,
}
impl Element for ContentBoxMeter {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, w: &mut Window, cx: &mut App) -> (LayoutId, LayoutId) {
        let mut style = gpui::Style::default();
        style.size = size(px(1172.).into(), px(796.).into());
        // Each specimen keeps its authored box even when all four are placed
        // in the finite test window. Flex shrinking would test another size.
        style.flex_shrink = 0.;
        style.padding = gpui::Edges {
            left: px(48.).into(), right: px(48.).into(),
            top: px(68.).into(), bottom: px(132.).into(),
        };
        style.scrollbar_width = px(10.).into();
        style.overflow.x = if self.x { gpui::Overflow::Scroll } else { gpui::Overflow::Hidden };
        style.overflow.y = if self.y { gpui::Overflow::Scroll } else { gpui::Overflow::Hidden };
        let id = w.request_layout(style, [], cx);
        (id, id)
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, id: &mut LayoutId, w: &mut Window, _: &mut App) {
        self.boxes.borrow_mut().push((self.x, self.y, w.layout_content_size(*id)));
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut LayoutId, _: &mut (), _: &mut Window, _: &mut App) {}
}
struct ContentBoxView { boxes: ContentBoxes }
impl Render for ContentBoxView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().items_start().children(
            [(false, false), (false, true), (true, false), (true, true)]
                .map(|(x, y)| ContentBoxMeter { x, y, boxes: self.boxes.clone() }),
        )
    }
}
#[gpui::test]
fn content_boxes_exclude_scrollbar_gutters_on_the_real_window_path(cx: &mut TestAppContext) {
    let boxes = ContentBoxes::default();
    let h = cx.add_window(|_, _| ContentBoxView { boxes: boxes.clone() });
    cx.update_window(h.into(), |_, _, _| {
        let boxes = boxes.borrow();
        assert_eq!(boxes.len(), 4);
        for &(x, y, measured) in boxes.iter() {
            assert_eq!(measured.width, px(if y { 1066. } else { 1076. }));
            assert_eq!(measured.height, px(if x { 586. } else { 596. }));
        }
    }).unwrap();
}
