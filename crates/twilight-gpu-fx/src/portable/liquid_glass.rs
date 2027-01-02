//! Liquid Glass for Metal and Vulkan: turns the settings into the optics GPUI's
//! backdrop shader draws with, and picks the tone from the pixels below.
use crate::color::{
    ADAPTIVE_TONE_LUMINANCE_THRESHOLD, MaterialTone, analyze_liquid_glass_pixels,
};
use crate::liquid_glass::{
    DEFAULT_SPECULAR_ANGLE_DEG, LiquidGlassSurfaceParams, LiquidGlassTheme, LiquidGlassTransmission,
    displacement_scale_for_radius, resolve_channel_scales, resolve_specular_map_strength,
};
use gpui::{BackdropEffect, BackdropGlass, BackdropObserver, Bounds, Corners, Pixels, Window};
use parking_lot::Mutex;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const SAMPLE_INTERVAL: Duration = Duration::from_millis(120);

/// The material for a tone. Lengths are physical pixels.
fn material(params: &LiquidGlassSurfaceParams, tone: MaterialTone, corner_radius: f32) -> BackdropGlass {
    let theme = match tone {
        MaterialTone::Light => params.settings.light,
        MaterialTone::Dark => params.settings.dark,
    }
    .clamped();
    let LiquidGlassTheme { blur_amount, .. } = theme;
    let transmission = LiquidGlassTransmission::for_surface(tone, params.variant);
    let scales = resolve_channel_scales(
        displacement_scale_for_radius(corner_radius, theme.displacement_scale / 100.),
        theme.aberration_intensity,
    );
    let (shift, angle) = if params.settings.follow_pointer {
        (params.pointer.elastic_shift_px(theme.elasticity), params.pointer.highlight_angle_deg())
    } else {
        ([0.; 2], DEFAULT_SPECULAR_ANGLE_DEG)
    };
    let [r, g, b] = params.tint_override.unwrap_or(transmission.tint_rgb);
    BackdropGlass {
        blur: blur_amount,
        blur_weight: (blur_amount / 4.).clamp(0., 1.),
        // A displacement map stores `offset / 2 + 0.5`, so the scale is twice the reach.
        refraction: [scales.red, scales.green, scales.blue].map(|scale| scale * 0.5),
        shift,
        light_angle: angle.to_radians(),
        saturation: theme.saturation / 100. * transmission.transmit_saturation,
        contrast: transmission.transmit_contrast,
        brightness: transmission.brightness_luma,
        specular: resolve_specular_map_strength(theme.specular_opacity),
        tint: [r, g, b, (theme.tint_opacity / 100.).clamp(0., 1.)],
    }
}

pub(crate) fn paint(
    params: &LiquidGlassSurfaceParams,
    adaptation: &Arc<GlassAdaptation>,
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
) {
    let scale = window.scale_factor();
    let half_side = f32::from(bounds.size.width.min(bounds.size.height)) * 0.5;
    let radii = [corners.top_left, corners.top_right, corners.bottom_right, corners.bottom_left];
    let average = radii.map(f32::from).iter().sum::<f32>() * 0.25;
    let radius = average.clamp(0., half_side.max(0.)) * scale;
    let material = |tone| material(params, tone, radius);

    let settings = &params.settings;
    let tone = settings.effective_tone(params.app_tone, params.sampled_luminance);
    // Only light glass has another tone to turn to.
    let adapts = settings.adaptive_tone && params.sampled_luminance.is_none() && tone == MaterialTone::Light;
    let effect = if adapts {
        BackdropEffect::AdaptiveGlass {
            materials: [material(MaterialTone::Light), material(MaterialTone::Dark)],
            observer: adaptation.clone(),
        }
    } else {
        BackdropEffect::Glass(material(tone))
    };
    window.paint_backdrop(bounds, corners, effect);
}

/// Watches how bright the pixels below a light glass surface are.
#[derive(Debug)]
pub(crate) struct GlassAdaptation {
    luminance: Arc<Mutex<Option<f64>>>,
    sampling: Mutex<Sampling>,
}

#[derive(Debug, Default)]
struct Sampling {
    pending: bool,
    last: Option<Instant>,
    /// The material of the last frame.
    drawn: usize,
}

impl GlassAdaptation {
    pub fn new(luminance: Arc<Mutex<Option<f64>>>) -> Self {
        Self { luminance, sampling: Mutex::default() }
    }

    fn wanted(&self) -> usize {
        let luminance = *self.luminance.lock();
        usize::from(luminance.is_some_and(|value| value >= ADAPTIVE_TONE_LUMINANCE_THRESHOLD))
    }
}

impl BackdropObserver for GlassAdaptation {
    fn material(&self) -> usize {
        let wanted = self.wanted();
        self.sampling.lock().drawn = wanted;
        wanted
    }

    fn begin_sample(&self) -> bool {
        let mut sampling = self.sampling.lock();
        if sampling.pending || sampling.last.is_some_and(|last| last.elapsed() < SAMPLE_INTERVAL) {
            return false;
        }
        sampling.last = Some(Instant::now());
        sampling.pending = true;
        true
    }

    fn finish_sample(&self, rgba: Option<&[u8]>) {
        if let Some(rgba) = rgba {
            *self.luminance.lock() = Some(analyze_liquid_glass_pixels(rgba, false).luminance);
        }
        self.sampling.lock().pending = false;
    }

    fn needs_present(&self) -> bool {
        let wanted = self.wanted();
        let sampling = self.sampling.lock();
        sampling.pending || sampling.drawn != wanted
    }
}
