//! Exercise the real Window -> Taffy measurement path without platform fonts.
#![cfg(feature = "visual-tests")]
use gpui::{
    App, AppContext, Bounds, Context, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Render, Size, Styled,
    TestAppContext, Window, div, px, size,
};
use std::{cell::RefCell, rc::Rc};

type Evidence = Rc<RefCell<Vec<(bool, Size<Pixels>, Size<Pixels>)>>>;
struct MeasuredLeaf { fractional: bool, evidence: Evidence }
impl Element for MeasuredLeaf {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, _: &mut App) -> (LayoutId, LayoutId) {
        let measure = |_, _, _: &mut Window, _: &mut App| size(px(10.2), px(18.2));
        let id = if self.fractional {
            window.request_measured_layout_with_fractional_height(Default::default(), measure)
        } else { window.request_measured_layout(Default::default(), measure) };
        (id, id)
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, id: &mut LayoutId, window: &mut Window, _: &mut App) {
        self.evidence.borrow_mut().push((self.fractional, window.layout_content_size(*id), bounds.size));
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut LayoutId, _: &mut (), _: &mut Window, _: &mut App) {}
}
struct MeasurementView { evidence: Evidence }
impl Render for MeasurementView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().items_start()
            .child(MeasuredLeaf { fractional: false, evidence: self.evidence.clone() })
            .child(MeasuredLeaf { fractional: true, evidence: self.evidence.clone() })
    }
}

#[gpui::test]
fn fractional_height_preserves_layout_while_width_and_paint_keep_snapping(cx: &mut TestAppContext) {
    let evidence = Evidence::default();
    let handle = cx.add_window(|_, _| MeasurementView { evidence: evidence.clone() });
    cx.update_window(handle.into(), |_, window, _| {
        let scale = window.scale_factor();
        let width = px((10.2 * scale).ceil() / scale);
        let ordinary_height = px((18.2 * scale).ceil() / scale);
        let snapped_height = px((18.2 * scale - 0.5).ceil() / scale);
        let records = evidence.borrow();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0], (false, size(width, ordinary_height), size(width, ordinary_height)));
        assert_eq!(records[1], (true, size(width, px(18.2)), size(width, snapped_height)));
    }).unwrap();
}

type PositionEvidence = Rc<RefCell<Vec<(Bounds<Pixels>, Bounds<Pixels>)>>>;
struct PositionLeaf { evidence: PositionEvidence }
impl Element for PositionLeaf {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, LayoutId) {
        let mut style = gpui::Style::default();
        style.size = size(px(75.).into(), px(12.).into());
        let id = window.request_layout(style, [], cx);
        (id, id)
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, painted: Bounds<Pixels>, id: &mut LayoutId, window: &mut Window, _: &mut App) {
        self.evidence.borrow_mut().push((window.unsnapped_layout_bounds(*id), painted));
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut LayoutId, _: &mut (), _: &mut Window, _: &mut App) {}
}
struct PaddingView { evidence: PositionEvidence }
impl Render for PaddingView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let row = |fractional| {
            let mut parent = div().flex().w(px(160.)).pl(px(10.2));
            parent.style().preserve_fractional_padding = Some(fractional);
            let mut inner = div().flex().pl(px(7.15));
            inner.style().preserve_fractional_padding = Some(fractional);
            parent.child(inner.child(PositionLeaf { evidence: self.evidence.clone() }))
        };
        div().flex().flex_col().items_start().child(row(false)).child(row(true))
    }
}

#[gpui::test]
fn fractional_padding_keeps_nested_pointer_geometry_and_default_layout_contract(cx: &mut TestAppContext) {
    let evidence = PositionEvidence::default();
    let handle = cx.add_window(|_, _| PaddingView { evidence: evidence.clone() });
    cx.update_window(handle.into(), |_, window, _| {
        let records = evidence.borrow();
        assert_eq!(records.len(), 2);
        let scale = window.scale_factor();
        let old_x = ((10.2 * scale).round() + (7.15 * scale).round()) / scale;
        assert!((records[0].0.origin.x.as_f32() - old_x).abs() < 0.0001);
        assert!((records[1].0.origin.x.as_f32() - 17.35).abs() < 0.0001);
        assert_eq!(records[1].0.size.width, px(75.));
        let paint_x = (17.35 * scale - 0.5).ceil() / scale;
        assert_eq!(records[1].1.origin.x, px(paint_x));
        let click = 41.;
        let ratio = (click - records[1].0.origin.x.as_f32()) / records[1].0.size.width.as_f32();
        assert!((ratio - (41. - 17.35) / 75.).abs() < 0.0001);
    }).unwrap();
}

struct SizedRows { evidence: PositionEvidence }
impl Render for SizedRows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let column=|fractional| {
            let mut parent=div().flex().flex_col();
            for _ in 0..3 {
                let mut row=div().h(px(18.2)).min_h(px(18.1)).max_h(px(18.3)).flex_shrink_0()
                    .child(PositionLeaf { evidence:self.evidence.clone() });
                row.style().preserve_fractional_size=Some(fractional);
                parent=parent.child(row);
            }
            parent
        };
        div().flex().items_start().child(column(false)).child(column(true))
    }
}

#[gpui::test]
fn fractional_explicit_sizes_accumulate_before_paint_rounding(cx:&mut TestAppContext) {
    let evidence=PositionEvidence::default();
    let handle=cx.add_window(|_,_|SizedRows{evidence:evidence.clone()});
    cx.update_window(handle.into(),|_,w,_|{
        let rows=evidence.borrow();assert_eq!(rows.len(),6);
        let ordinary=(18.2*w.scale_factor()).round()/w.scale_factor();
        assert!((rows[2].0.origin.y.as_f32()-2.*ordinary).abs()<0.0001);
        for i in 0..3 {assert!((rows[i+3].0.origin.y.as_f32()-i as f32*18.2).abs()<0.0001);}
    }).unwrap();
}
