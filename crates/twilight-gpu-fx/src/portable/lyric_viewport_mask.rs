pub use crate::lyric_coverage::lyric_viewport_alpha;

/// GPUI applies coverage during scene submission, with no retained texture.
#[derive(Clone, Default, Debug)]
pub struct LyricViewportMaskCache;

impl LyricViewportMaskCache {
    pub fn paint<R>(&self, window: &mut gpui::Window, bounds: gpui::Bounds<gpui::Pixels>, draw: impl FnOnce(&mut gpui::Window) -> R) -> R {
        window.paint_vertical_fade(bounds, lyric_viewport_alpha, draw)
    }
}
