//! Custom GPU effects and material descriptors for Twilight Echo GPUI
//! (Apple Music fluid cover backdrop, Liquid Glass refraction/specular, AMLL lyric blur).

use bytemuck::{Pod, Zeroable};
use gpui::Hsla;
use serde::{Deserialize, Serialize};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable, Serialize, Deserialize)]
pub struct LiquidGlassProfile {
    pub refraction_strength: f32,
    pub chromatic_aberration: f32,
    pub blur_radius_px: f32,
    pub specular_intensity: f32,
    pub saturation: f32,
}

impl Default for LiquidGlassProfile {
    fn default() -> Self {
        Self {
            refraction_strength: 0.35,
            chromatic_aberration: 0.015,
            blur_radius_px: 24.0,
            specular_intensity: 0.4,
            saturation: 1.2,
        }
    }
}

pub fn default_fluid_tint() -> Hsla {
    gpui::hsla(0.62, 0.45, 0.14, 1.0)
}
