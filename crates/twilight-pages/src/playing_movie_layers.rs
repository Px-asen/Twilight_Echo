//! PlayingMusic stacks the cover after the movie, but disables its pointer events
//! as soon as cinema is requested. Prepaint hitboxes in input order and paint in DOM order.
use gpui::{prelude::*, *};
pub(super) struct MovieLayers {
    pub movie: AnyElement,
    pub cover: Option<AnyElement>,
    pub cinema: bool,
}
impl Element for MovieLayers {
    type RequestLayoutState = ();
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
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let movie = self.movie.request_layout(w, cx);
        let cover = self.cover.as_mut().map(|v| v.request_layout(w, cx));
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Default::default()
        };
        (
            w.request_layout(style, Some(movie).into_iter().chain(cover), cx),
            (),
        )
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        if self.cinema {
            if let Some(cover) = &mut self.cover {
                cover.prepaint(w, cx);
                w.insert_hitbox(bounds, HitboxBehavior::BlockMouse);
            }
            self.movie.prepaint(w, cx);
        } else {
            self.movie.prepaint(w, cx);
            if let Some(cover) = &mut self.cover {
                cover.prepaint(w, cx);
            }
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.movie.paint(w, cx);
        if let Some(cover) = &mut self.cover {
            cover.paint(w, cx);
        }
    }
}
