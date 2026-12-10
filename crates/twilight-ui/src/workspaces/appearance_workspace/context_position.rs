//! Measure object-local tools before choosing the least-overlapping side of the selection.
use gpui::*;

pub struct AppearanceContextTools {
    pub child: AnyElement,
    pub selection: Option<[f32; 4]>,
    pub stage_size: [f32; 2],
}

impl Element for AppearanceContextTools {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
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
        let child = self.child.request_layout(window, cx);
        let layout = window.request_layout(
            Style {
                position: Position::Absolute,
                display: Display::Flex,
                ..Default::default()
            },
            [child],
            cx,
        );
        (layout, child)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let size = window.layout_bounds(*child).size;
        let [w, h] = [size.width.as_f32(), size.height.as_f32()];
        let [x, y] = position(self.stage_size, [w, h], self.selection);
        let offset = point(px(x), px(y));
        window.with_element_offset(offset, |window| self.child.prepaint(window, cx));
        crate::audit::record(
            "appearance-context-tools".into(),
            vec![Bounds::new(bounds.origin + offset, size)],
            cx,
        );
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
        self.child.paint(window, cx);
    }
}

// Candidate order matches AppearanceWindowPreview.paintContextTools. Preserve that
// order for numerically tied scores: f32 projection can make a centered region's
// bottom edge 0.00002px farther out, otherwise flipping the toolbar to the top.
fn position(stage: [f32; 2], tools: [f32; 2], selection: Option<[f32; 4]>) -> [f32; 2] {
    let [w, h] = tools;
    let max_x = (stage[0] - w - 8.).max(8.);
    let max_y = (stage[1] - h - 8.).max(8.);
    let Some([left, top, width, height]) = selection else {
        return [max_x, 8.];
    };
    let mut best = ([max_x, 8.], f32::INFINITY);
    for [original_x, original_y] in [
        [left, top + height + 8.],
        [left, top - h - 8.],
        [left + width + 8., top],
        [left - w - 8., top],
    ] {
        let x = original_x.clamp(8., max_x);
        let y = original_y.clamp(8., max_y);
        let overlap = ((x + w).min(left + width) - x.max(left)).max(0.)
            * ((y + h).min(top + height) - y.max(top)).max(0.);
        let score = overlap + (x - original_x).hypot(y - original_y);
        let roundoff = 16. * f32::EPSILON * score.abs().max(best.1.abs()).max(1.);
        if !best.1.is_finite() || score < best.1 - roundoff {
            best = ([x, y], score);
        }
    }
    best.0
}
#[cfg(test)]
mod tests {
    use super::position;
    #[test]
    fn context_tools_keep_source_candidate_order_for_centered_float_roundoff() {
        let p = position(
            [1168., 541.],
            [344., 51.],
            Some([31.9999485, 36.9615364, 1104.00005, 467.0769463]),
        );
        assert!((p[0] - 32.).abs() < 0.001);
        assert_eq!(p[1], 482.);
        // A genuinely smaller overlap still chooses the top.
        let p = position([1168., 541.], [344., 51.], Some([32., 100., 1104., 400.]));
        assert_eq!(p[1], 41.);
        // Where there is room, ordinary toolbar anchoring is untouched.
        assert_eq!(
            position([1168., 541.], [344., 51.], Some([32., 100., 400., 200.])),
            [32., 308.]
        );
    }
}
