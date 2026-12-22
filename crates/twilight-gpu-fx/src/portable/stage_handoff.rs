use gpui::*;

/// Transform only the stage. The controls above it remain in window coordinates.
pub struct HandoffSurface {
    pub content: AnyElement,
    pub zoom: f32,
    pub offset: Pixels,
    pub opacity: f32,
    pub background: u32,
}

impl Element for HandoffSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.content.request_layout(window, cx), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        self.content.prepaint(window, cx);
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let paper = Hsla::from(rgb(self.background));
        window.paint_quad(fill(bounds, paper));
        if self.opacity <= 0. { return; }
        window.paint_transformed_layer(bounds.center(), self.zoom, point(px(0.), self.offset), |w| {
            self.content.paint(w, cx);
        });
        // Mix the completed stage once, including overlaps, as in stage_handoff_ps.
        if self.opacity < 1. {
            window.paint_quad(fill(bounds, paper.opacity(1. - self.opacity)));
        }
    }
}
