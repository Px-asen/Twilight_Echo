//! The viewport mask wraps painting only; layout, input, and lyric clocks stay live.
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Window,
};
#[cfg(windows)]
use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
#[cfg(windows)]
use twilight_gpu_fx::lyric_viewport_mask::LyricViewportMaskSurface;
use twilight_gpu_fx::lyric_viewport_mask::LyricViewportMaskCache;

/// `covered` is the height at the bottom that a see-through player bar draws over: nothing is
/// painted there, and the fade ends above it.
pub(super) fn wrap(content: impl IntoElement, cache: LyricViewportMaskCache, covered: Pixels) -> MaskedViewport {
    MaskedViewport { content: content.into_any_element(), cache, covered }
}

pub(super) struct MaskedViewport {
    content: AnyElement,
    cache: LyricViewportMaskCache,
    covered: Pixels,
}

impl Element for MaskedViewport {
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
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, mut bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        bounds.size.height = (bounds.size.height - self.covered).max(gpui::px(0.));
        let clip = (self.covered > gpui::px(0.)).then_some(gpui::ContentMask { bounds });
        #[cfg(windows)]
        {
        static GENERATION: AtomicU64 = AtomicU64::new(1);
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        let surface = |capture| Arc::new(LyricViewportMaskSurface {
            cache: self.cache.clone(), generation, capture,
        });
        twilight_ui::paint_gpu_surface(window, bounds, Default::default(), surface(true));
        window.with_content_mask(clip, |window| self.content.paint(window, cx));
        twilight_ui::paint_gpu_surface(window, bounds, Default::default(), surface(false));
        }
        #[cfg(not(windows))]
        self.cache.paint(window, bounds, |window| window.with_content_mask(clip, |window| self.content.paint(window, cx)));
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("pm-lyrics-viewport-mask".into(), serde_json::json!({
                "rect":[bounds.origin.x.as_f32(),bounds.origin.y.as_f32(),bounds.size.width.as_f32(),bounds.size.height.as_f32()],
                "stops":[[0.,0.],[0.06,0.26],[0.18,1.],[0.82,1.],[0.94,0.26],[1.,0.]],
                "groupComposite":cfg!(windows),
            }).to_string());
        }
    }
}
