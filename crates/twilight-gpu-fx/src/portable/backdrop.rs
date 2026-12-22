//! Contrast scrim for renderers without access to the compositor's backdrop texture.
use gpui::{Bounds, Corners, CustomGpuSurface, Pixels, Window, fill, hsla, px};

#[derive(Clone, Debug, Default)]
pub struct BackdropBlurCache;

#[derive(Debug)]
pub struct BackdropBlurSurface {
    sigma: f32,
    radius: f32,
    saturation: f32,
    isolated: bool,
}

impl BackdropBlurSurface {
    pub fn new(sigma: f32, _: BackdropBlurCache) -> Self {
        Self { sigma, radius: 0., saturation: 1., isolated: false }
    }
    pub fn rounded_filter(mut self, radius: f32, saturation: f32) -> Self {
        self.radius = radius;
        self.saturation = saturation;
        self
    }
    pub fn clamp_to_bounds(mut self, enabled: bool) -> Self {
        self.isolated = enabled;
        self
    }
}

impl CustomGpuSurface for BackdropBlurSurface {
    fn paint_gpui(&self, window: &mut Window, bounds: Bounds<Pixels>, _: Corners<Pixels>) {
        let scale = window.scale_factor();
        let strength = (self.sigma / scale / 32.).clamp(0., 1.);
        let opacity = if self.isolated { 0.035 } else { 0.12 } * strength;
        let tone = (0.5 * self.saturation).clamp(0., 1.);
        window.paint_quad(fill(bounds, hsla(0., 0., tone, opacity)).corner_radii(px(self.radius / scale)));
    }
}
