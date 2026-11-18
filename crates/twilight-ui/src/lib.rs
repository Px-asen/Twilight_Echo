//! Shared GPUI design-system primitives, typography, and themed surfaces for Twilight Echo.

pub use twilight_gpu_fx::LiquidGlassProfile;
pub use twilight_theme::{ThemeMode, ThemeTokenOverrides};

use gpui::{Hsla, Pixels, px};

#[derive(Debug, Clone, Copy)]
pub struct ShellMetrics {
    pub titlebar_height: Pixels,
    pub playerbar_height: Pixels,
    pub playerbar_bottom_margin: Pixels,
    pub sidebar_width: Pixels,
}

impl Default for ShellMetrics {
    fn default() -> Self {
        Self {
            titlebar_height: px(40.0),
            playerbar_height: px(80.0),
            playerbar_bottom_margin: px(22.0),
            sidebar_width: px(240.0),
        }
    }
}

pub fn surface_backdrop_color() -> Hsla {
    twilight_gpu_fx::default_fluid_tint()
}
