//! Gaussian blur of the live GPUI scene below an element, for Metal and Vulkan.
use gpui::{BackdropEffect, BackdropFilter, Bounds, Corners, CustomGpuSurface, Pixels, Window, px};

/// The renderer owns the shaders and scratch textures, so there is nothing to keep.
#[derive(Clone, Debug, Default)]
pub struct BackdropBlurCache;

/// A decorative backdrop effect; clipping applies only to output, not to neighbouring samples.
#[derive(Debug)]
pub struct BackdropBlurSurface {
    filter: BackdropFilter,
    radius_px: f32,
}

impl BackdropBlurSurface {
    /// Gaussian standard deviation in physical pixels (CSS blur length × display scale).
    pub fn new(sigma_px: f32, _: BackdropBlurCache) -> Self {
        Self {
            filter: BackdropFilter { sigma: sigma_px, saturation: 1., clamp_to_bounds: false },
            radius_px: 0.,
        }
    }
    /// Rounded clipping and CSS saturation for a translucent control.
    pub fn rounded_filter(mut self, radius_px: f32, saturation: f32) -> Self {
        self.radius_px = radius_px;
        self.filter.saturation = saturation;
        self
    }
    pub fn clamp_to_bounds(mut self, enabled: bool) -> Self {
        self.filter.clamp_to_bounds = enabled;
        self
    }
}

impl CustomGpuSurface for BackdropBlurSurface {
    fn needs_backdrop(&self) -> bool {
        true
    }
    fn is_optional(&self) -> bool {
        true
    }
    fn paint_gpui(&self, window: &mut Window, bounds: Bounds<Pixels>, _: Corners<Pixels>) {
        let corners = Corners::all(px(self.radius_px / window.scale_factor()));
        window.paint_backdrop(bounds, corners, BackdropEffect::Filter(self.filter));
    }
}
