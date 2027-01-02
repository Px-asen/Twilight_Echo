//! Liquid Glass optical material: SDF lens displacement maps, 4x4 subpixel AA,
//! Dual-Kawase ping-pong blur, per-channel RGB chromatic aberration, light/dark
//! transmission, pointer elasticity, directional specular + 8x8 Bayer dither, and DX11 renderer.

use crate::color::{
    LiquidGlassEnvironment, MaterialTone, analyze_liquid_glass_pixels,
    fallback_liquid_glass_environment, resolve_adaptive_glass_tone,
};
#[cfg(windows)]
use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, clone_borrowed_com, compiled_shaders,
    content_mask_to_scissor, create_constant_buffer, create_pixel_shader, create_vertex_shader,
    draw_quad_pass, same_com_device, unbind_ps_srvs, update_constant_buffer, TextureReadback,
};
#[cfg(windows)]
use anyhow::Context;
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use crate::cache::SmallLruCache;
use gpui::Hsla;
#[cfg(windows)]
use gpui::{CustomGpuSurface, Dx11SurfaceContext};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};
#[cfg(windows)]
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11VertexShader,
};
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
#[cfg(windows)]
use windows_core::Interface;

/// Surface material choice shared across chrome, playbar, and settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceMaterial {
    #[default]
    Standard,
    Transparent,
    LiquidGlass,
}

/// Legacy/current Liquid Glass coverage mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiquidGlassCoverage {
    #[default]
    Functional,
    Expanded,
}

/// Optical treatment of the backdrop, independent of the theme's control settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiquidGlassVariant {
    #[default]
    Regular,
    Clear,
    /// Contrast-limited glass for floating chrome.
    Floating,
    /// A wide floating transport over scrolling artwork and text.
    PlayerBar,
}

/// Runtime quality tier for the shared glass compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiquidGlassQuality {
    #[default]
    Performance,
    High,
}

/// Backwards-compatible summary shader profile preserved for UI callers.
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

/// Per-tone optical material parameters (exact parity with `src/shared/liquidGlass.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiquidGlassTheme {
    /// Percent of physically valid corner-radius lens displacement `[0, 100]`.
    pub displacement_scale: f32,
    /// Backdrop Dual-Kawase blur radius in CSS px `[0, 40]`.
    pub blur_amount: f32,
    /// Backdrop saturation percent `[80, 200]`.
    pub saturation: f32,
    /// Chromatic aberration falloff intensity `[0, 8]`.
    pub aberration_intensity: f32,
    /// Pointer-reach elasticity percent `[0, 100]` (`<= 10px` warp shift).
    pub elasticity: f32,
    /// Specular rim and sheen intensity percent `[0, 100]`.
    pub specular_opacity: f32,
    /// Surface body tint opacity percent `[0, 100]`.
    pub tint_opacity: f32,
}

impl LiquidGlassTheme {
    pub const DEFAULT_LIGHT: Self = Self {
        displacement_scale: 95.0,
        blur_amount: 5.0,
        saturation: 150.0,
        aberration_intensity: 1.1,
        elasticity: 12.0,
        specular_opacity: 74.0,
        tint_opacity: 4.0,
    };

    pub const DEFAULT_DARK: Self = Self {
        displacement_scale: 100.0,
        blur_amount: 5.0,
        saturation: 155.0,
        aberration_intensity: 1.2,
        elasticity: 10.0,
        specular_opacity: 76.0,
        tint_opacity: 4.0,
    };

    /// Clamps every parameter into `LIQUID_GLASS_BOUNDS`.
    pub fn clamped(self) -> Self {
        let safe = |v: f32, min: f32, max: f32, fallback: f32| -> f32 {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                fallback
            }
        };
        Self {
            displacement_scale: safe(self.displacement_scale, 0.0, 100.0, 95.0),
            blur_amount: safe(self.blur_amount, 0.0, 40.0, 5.0),
            saturation: safe(self.saturation, 80.0, 200.0, 150.0),
            aberration_intensity: safe(self.aberration_intensity, 0.0, 8.0, 1.1),
            elasticity: safe(self.elasticity, 0.0, 100.0, 12.0),
            specular_opacity: safe(self.specular_opacity, 0.0, 100.0, 74.0),
            tint_opacity: safe(self.tint_opacity, 0.0, 100.0, 4.0),
        }
    }

    /// Restrained derivative used on expanded content surfaces.
    pub fn resolved_expanded(self) -> Self {
        Self {
            displacement_scale: self.displacement_scale.min(35.0),
            blur_amount: self.blur_amount.min(16.0),
            saturation: self.saturation.min(150.0),
            aberration_intensity: self.aberration_intensity.min(0.5),
            elasticity: 0.0,
            specular_opacity: self.specular_opacity.min(36.0),
            tint_opacity: self.tint_opacity,
        }
    }
}

impl From<LiquidGlassProfile> for LiquidGlassTheme {
    fn from(profile: LiquidGlassProfile) -> Self {
        Self {
            displacement_scale: (profile.refraction_strength * 200.0).clamp(0.0, 100.0),
            blur_amount: (profile.blur_radius_px * 0.25).clamp(0.0, 40.0),
            saturation: (profile.saturation * 125.0).clamp(80.0, 200.0),
            aberration_intensity: (profile.chromatic_aberration * 80.0).clamp(0.0, 8.0),
            elasticity: 10.0,
            specular_opacity: (profile.specular_intensity * 185.0).clamp(0.0, 100.0),
            tint_opacity: 4.0,
        }
    }
}

/// Complete application-level Liquid Glass settings structure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiquidGlassSettings {
    pub coverage: LiquidGlassCoverage,
    pub follow_pointer: bool,
    pub over_light: bool,
    pub adaptive_tone: bool,
    pub light: LiquidGlassTheme,
    pub dark: LiquidGlassTheme,
    pub navigation_enabled: bool,
    pub playbar_enabled: bool,
    pub settings_navigation_enabled: bool,
}

impl Default for LiquidGlassSettings {
    fn default() -> Self {
        Self {
            coverage: LiquidGlassCoverage::Functional,
            follow_pointer: true,
            over_light: false,
            adaptive_tone: true,
            light: LiquidGlassTheme::DEFAULT_LIGHT,
            dark: LiquidGlassTheme::DEFAULT_DARK,
            navigation_enabled: false,
            playbar_enabled: false,
            settings_navigation_enabled: false,
        }
    }
}

impl LiquidGlassSettings {
    /// Resolves effective chrome polarity using manual `over_light` or adaptive luminance.
    pub fn effective_tone(
        &self,
        app_tone: MaterialTone,
        sampled_luminance: Option<f64>,
    ) -> MaterialTone {
        if app_tone == MaterialTone::Dark || self.over_light {
            return MaterialTone::Dark;
        }
        if self.adaptive_tone
            && let Some(lum) = sampled_luminance
        {
            return resolve_adaptive_glass_tone(lum, app_tone);
        }
        MaterialTone::Light
    }

    /// Selects the active clamped theme for `tone` and `sampled_luminance`.
    pub fn resolve_active_theme(
        &self,
        app_tone: MaterialTone,
        sampled_luminance: Option<f64>,
    ) -> (MaterialTone, LiquidGlassTheme) {
        let tone = self.effective_tone(app_tone, sampled_luminance);
        let theme = match tone {
            MaterialTone::Light => self.light.clamped(),
            MaterialTone::Dark => self.dark.clamped(),
        };
        (tone, theme)
    }
}

/// Optical post-lens transmission parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidGlassTransmission {
    pub transmit_contrast: f32,
    pub transmit_saturation: f32,
    pub brightness_luma: f32,
    pub tint_rgb: [f32; 3],
}

impl LiquidGlassTransmission {
    pub const LIGHT: Self = Self {
        transmit_contrast: 0.50,
        transmit_saturation: 0.62,
        brightness_luma: 1.40,
        tint_rgb: [0.98, 0.99, 1.0],
    };

    pub const DARK: Self = Self {
        transmit_contrast: 0.60,
        transmit_saturation: 1.00,
        brightness_luma: 0.66,
        tint_rgb: [0.05, 0.06, 0.08],
    };

    // Keep black gutters distinct from bright artwork, with headroom for white controls.
    const SMOKED: Self = Self {
        transmit_contrast: 0.73,
        transmit_saturation: 1.08,
        brightness_luma: 0.58,
        tint_rgb: [0.12, 0.12, 0.15],
    };

    // Keep a readable floor for black artwork without washing colour out of the lens.
    const PEARL: Self = Self {
        transmit_contrast: 0.34,
        transmit_saturation: 1.24,
        brightness_luma: 1.35,
        tint_rgb: [1.0, 1.0, 1.0],
    };

    // A neutral ramp from 0.51 to 0.94 before tint. The DX11 lens shapes
    // the middle of that ramp independently of the artwork's chroma.
    const PLAYER_LIGHT: Self = Self {
        transmit_contrast: 0.30,
        transmit_saturation: 1.34,
        brightness_luma: 1.45,
        tint_rgb: [0.94, 0.96, 0.98],
    };

    pub(crate) fn for_surface(tone: MaterialTone, variant: LiquidGlassVariant) -> Self {
        match (variant, tone) {
            (LiquidGlassVariant::Floating, MaterialTone::Light) => Self::PEARL,
            (LiquidGlassVariant::PlayerBar, MaterialTone::Light) => Self::PLAYER_LIGHT,
            (LiquidGlassVariant::Floating | LiquidGlassVariant::PlayerBar, MaterialTone::Dark) => Self::SMOKED,
            _ => Self::for_tone(tone),
        }
    }

    pub fn for_tone(tone: MaterialTone) -> Self {
        match tone {
            MaterialTone::Light => Self::LIGHT,
            MaterialTone::Dark => Self::DARK,
        }
    }
}

pub const NEUTRAL_BYTE: u8 = 128;
pub const MAX_DISPLACEMENT_MAP_AXIS: u32 = 1024;
pub const MAX_GLASS_RASTER_AXIS: u32 = 2048;
pub const MAX_GLASS_RASTER_PIXELS: usize = 2 * 1024 * 1024;
pub const LIQUID_GLASS_SPECULAR_MAP_CEILING: f32 = 0.55;
pub const DEFAULT_SPECULAR_ANGLE_DEG: f32 = 135.0;
pub const SPECULAR_EDGE_BAND_PX: f32 = 1.5;
pub const SPECULAR_EXPONENT: f32 = 3.4;
pub const SPECULAR_MIN_INCIDENCE: f32 = 0.1;
pub const SPECULAR_PRIMARY_LOBE: f32 = 0.72;
pub const SPECULAR_COUNTER_LOBE: f32 = 0.30;
pub const MAX_ELASTIC_SHIFT_PX: f32 = 10.0;
const ANGLE_GAIN: f32 = 1.2;
const MAX_OFFSET_PERCENT: f32 = 100.0;
const REL_INPUT_EXPONENT: f64 = 1.75;
const REL_INNER_EXPONENT: f64 = 1.25;
const REL_OUTER_EXPONENT: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplacementGeometry {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub blur_radius: Option<f32>,
}

impl DisplacementGeometry {
    pub const PLAYBAR_NOMINAL: Self = Self {
        width: 1180.0,
        height: 72.0,
        radius: 22.0,
        blur_radius: None,
    };

    pub const CARD_NOMINAL: Self = Self {
        width: 320.0,
        height: 320.0,
        radius: 18.0,
        blur_radius: None,
    };

    pub fn geometry_key(&self) -> String {
        let r = resolve_raster_geometry(*self);
        format!(
            "{}x{}@{:.2}@{:.2}",
            r.width, r.height, r.shape.radius, r.blur_radius
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundedRectShape {
    pub half_width: f64,
    pub half_height: f64,
    pub radius: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedRasterGeometry {
    pub width: u32,
    pub height: u32,
    pub shape: RoundedRectShape,
    pub blur_radius: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedRasterSampling {
    pub width: u32,
    pub height: u32,
    pub shape: RoundedRectShape,
    pub blur_radius: f64,
    pub scale_x: f64,
    pub scale_y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidGlassChannelScales {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GlassRaster {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SharedBlurKey {
    device: usize,
    source: usize,
    frame_id: u64,
    viewport: (u32, u32),
    blur_bits: u32,
}

#[cfg(windows)]
#[derive(Clone, Debug)]
struct SharedBlurEntry {
    key: SharedBlurKey,
    target: OffscreenTarget,
}

#[cfg(windows)]
fn shared_blur_cache() -> &'static Mutex<Vec<SharedBlurEntry>> {
    static CACHE: OnceLock<Mutex<Vec<SharedBlurEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

#[cfg(windows)]
#[derive(Debug, Default)]
struct SharedBackdropSampleState {
    device: usize,
    last_submit: Option<Instant>,
    luminance: Option<f64>,
}

#[cfg(windows)]
fn shared_backdrop_sample_state() -> &'static Mutex<SharedBackdropSampleState> {
    static STATE: OnceLock<Mutex<SharedBackdropSampleState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(SharedBackdropSampleState::default()))
}

/// Signed distance to a rounded rectangle centered on the origin.
#[inline]
pub fn rounded_rect_sdf(x: f64, y: f64, half_width: f64, half_height: f64, radius: f64) -> f64 {
    let qx = x.abs() - half_width + radius;
    let qy = y.abs() - half_height + radius;
    qx.max(qy).min(0.0) + qx.max(0.0).hypot(qy.max(0.0)) - radius
}

/// Outward unit normal of the rounded rectangle SDF.
#[inline]
pub fn sdf_normal(x: f64, y: f64, shape: RoundedRectShape) -> [f64; 2] {
    let qx = x.abs() - shape.half_width + shape.radius;
    let qy = y.abs() - shape.half_height + shape.radius;
    let sx = if x < 0.0 { -1.0 } else { 1.0 };
    let sy = if y < 0.0 { -1.0 } else { 1.0 };
    if qx > 0.0 && qy > 0.0 {
        let len = qx.hypot(qy).max(1e-12);
        [(sx * qx) / len, (sy * qy) / len]
    } else if qx > qy {
        [sx, 0.0]
    } else {
        [0.0, sy]
    }
}

/// Geometric refraction distance bounded by `radius` at the outer contour.
#[inline]
pub fn refraction_distance(signed_distance: f64, radius: f64) -> f64 {
    (radius + signed_distance).max(0.0).min(radius)
}

/// Optical lens transmission fraction (`0` at boundary -> `1` at inner edge).
#[inline]
pub fn liquid_rel(t: f64) -> f64 {
    let normalized = (1.0 - t).clamp(0.0, 1.0).powf(REL_INPUT_EXPONENT);
    1.0 - (1.0 - (1.0 - normalized).powf(REL_INNER_EXPONENT)).powf(REL_OUTER_EXPONENT)
}

/// Normalized inward displacement offset `[x, y, magnitude]` in `[-1, 1]`.
#[inline]
pub fn refraction_offset(x: f64, y: f64, shape: RoundedRectShape, blur_radius: f64) -> [f64; 3] {
    let signed_distance = rounded_rect_sdf(x, y, shape.half_width, shape.half_height, shape.radius);
    if signed_distance > 0.0 || shape.radius <= 0.0 {
        return [0.0, 0.0, 0.0];
    }
    if signed_distance <= -shape.radius.min(blur_radius) {
        return [0.0, 0.0, 0.0];
    }
    let distance = refraction_distance(signed_distance, shape.radius);
    let depth = -signed_distance;
    let rel = liquid_rel((depth / blur_radius.max(1e-6)).min(1.0));
    let magnitude = (distance / shape.radius) * (1.0 - rel);
    let normal = sdf_normal(x, y, shape);
    let clean = |v: f64| if v == 0.0 { 0.0 } else { v };
    [
        clean(-normal[0] * magnitude),
        clean(-normal[1] * magnitude),
        magnitude,
    ]
}

/// Physically bounded lens displacement scale (`2 * radius * strength`).
#[inline]
pub fn displacement_scale_for_radius(radius: f32, strength: f32) -> f32 {
    if !radius.is_finite() || !strength.is_finite() {
        return 0.0;
    }
    radius.max(0.0) * 2.0 * strength.max(0.0)
}

/// Per-channel displacement scales separating red/green/blue at the rim.
#[inline]
pub fn resolve_channel_scales(
    base_scale: f32,
    aberration_intensity: f32,
) -> LiquidGlassChannelScales {
    let base = base_scale.max(0.0);
    let step = aberration_intensity.max(0.0) * 0.05;
    LiquidGlassChannelScales {
        red: base,
        green: (base * (1.0 - step)).max(0.0),
        blue: (base * (1.0 - step * 2.0)).max(0.0),
    }
}

#[inline]
pub fn resolve_aberration_blur(aberration_intensity: f32) -> f32 {
    (0.5 - aberration_intensity.max(0.0) * 0.1).max(0.1)
}

#[inline]
pub fn resolve_specular_map_strength(specular_opacity: f32) -> f32 {
    if !specular_opacity.is_finite() {
        return if specular_opacity.is_sign_positive() && specular_opacity.is_infinite() {
            LIQUID_GLASS_SPECULAR_MAP_CEILING
        } else {
            0.0
        };
    }
    (specular_opacity.clamp(0.0, 100.0) / 100.0) * LIQUID_GLASS_SPECULAR_MAP_CEILING
}

/// Clamps display density (`clamp(dpr, 2.0, 3.0)` for crisp rim coverage).
#[inline]
pub fn glass_raster_density(dpr: f32) -> f32 {
    if dpr.is_finite() {
        dpr.clamp(2.0, 3.0)
    } else {
        2.0
    }
}

pub fn resolve_raster_geometry(geometry: DisplacementGeometry) -> ResolvedRasterGeometry {
    let width = geometry.width.round().max(1.0) as u32;
    let height = geometry.height.round().max(1.0) as u32;
    let scale = 1.0_f64.min(MAX_DISPLACEMENT_MAP_AXIS as f64 / width.max(height) as f64);
    let rw = (width as f64 * scale).round().max(1.0) as u32;
    let rh = (height as f64 * scale).round().max(1.0) as u32;
    let radius = (geometry.radius as f64 * scale)
        .min(rw as f64 * 0.5)
        .min(rh as f64 * 0.5)
        .max(0.0);
    let blur_radius = (geometry.blur_radius.unwrap_or(geometry.radius) as f64 * scale).max(1e-6);
    ResolvedRasterGeometry {
        width: rw,
        height: rh,
        shape: RoundedRectShape {
            half_width: rw as f64 * 0.5,
            half_height: rh as f64 * 0.5,
            radius,
        },
        blur_radius,
    }
}

pub fn resolve_raster_sampling(
    geometry: DisplacementGeometry,
    density: f32,
) -> ResolvedRasterSampling {
    let resolved = resolve_raster_geometry(geometry);
    let requested = if density.is_finite() {
        (density as f64).clamp(1.0, 3.0)
    } else {
        1.0
    };
    let area = (resolved.width as f64) * (resolved.height as f64);
    let scale = requested
        .min(MAX_GLASS_RASTER_AXIS as f64 / resolved.width.max(resolved.height) as f64)
        .min((MAX_GLASS_RASTER_PIXELS as f64 / area).sqrt());
    let width = (resolved.width as f64 * scale).floor().max(1.0) as u32;
    let height = (resolved.height as f64 * scale).floor().max(1.0) as u32;
    ResolvedRasterSampling {
        width,
        height,
        shape: resolved.shape,
        blur_radius: resolved.blur_radius,
        scale_x: width as f64 / resolved.width as f64,
        scale_y: height as f64 / resolved.height as f64,
    }
}

/// Builds an RGBA8 displacement raster with 4x4 subpixel contour AA and guaranteed opaque `A = 255`.
pub fn build_displacement_pixels(
    geometry: DisplacementGeometry,
    density: f32,
) -> Result<GlassRaster> {
    anyhow::ensure!(
        geometry.width.is_finite()
            && geometry.height.is_finite()
            && geometry.width >= 1.0
            && geometry.height >= 1.0,
        "invalid displacement map size: {}x{}",
        geometry.width,
        geometry.height
    );

    let sampling = resolve_raster_sampling(geometry, density);
    let w = sampling.width as usize;
    let h = sampling.height as usize;
    let mut pixels = vec![NEUTRAL_BYTE; w * h * 4];
    for px in pixels.chunks_exact_mut(4) {
        px[3] = 255;
    }

    let subpixels = [-0.375_f64, -0.125, 0.125, 0.375];
    let diag = (0.5 / sampling.scale_x).hypot(0.5 / sampling.scale_y);

    for y in 0..h {
        let py = (y as f64 + 0.5) / sampling.scale_y - sampling.shape.half_height;
        for x in 0..w {
            let px = (x as f64 + 0.5) / sampling.scale_x - sampling.shape.half_width;
            let distance = rounded_rect_sdf(
                px,
                py,
                sampling.shape.half_width,
                sampling.shape.half_height,
                sampling.shape.radius,
            );
            let (ox, oy) = if distance.abs() < diag {
                let mut sx = 0.0;
                let mut sy = 0.0;
                for &dy in &subpixels {
                    for &dx in &subpixels {
                        let part = refraction_offset(
                            px + dx / sampling.scale_x,
                            py + dy / sampling.scale_y,
                            sampling.shape,
                            sampling.blur_radius,
                        );
                        sx += part[0] / 16.0;
                        sy += part[1] / 16.0;
                    }
                }
                (sx, sy)
            } else {
                let sample = refraction_offset(px, py, sampling.shape, sampling.blur_radius);
                (sample[0], sample[1])
            };

            let r = ((ox * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            let g = ((oy * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            let idx = (y * w + x) * 4;
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = g;
            pixels[idx + 3] = 255;
        }
    }

    Ok(GlassRaster {
        width: sampling.width,
        height: sampling.height,
        pixels: pixels.into(),
    })
}

/// 8x8 zero-mean Bayer ordered dither matrix.
const BAYER_8X8_RAW: [u8; 64] = [
    0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60,
    28, 52, 20, 62, 30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15,
    47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21,
];

#[inline]
pub fn bayer_offset(x: usize, y: usize) -> f64 {
    (BAYER_8X8_RAW[(y & 7) * 8 + (x & 7)] as f64 - 31.5) / 64.0
}

#[inline]
pub fn light_vector_from_angle(angle_degrees: f64) -> [f64; 2] {
    let rad = angle_degrees.to_radians();
    [-rad.sin(), rad.cos()]
}

#[inline]
pub fn screen_combine(a: f64, b: f64) -> f64 {
    a + b - a * b
}

#[inline]
pub fn specular_intensity(
    x: f64,
    y: f64,
    shape: RoundedRectShape,
    rim_width: f64,
    light_vector: [f64; 2],
) -> f64 {
    let signed_distance = rounded_rect_sdf(x, y, shape.half_width, shape.half_height, shape.radius);
    if signed_distance > 0.0 {
        return 0.0;
    }
    let depth = -signed_distance;
    if depth >= rim_width.max(SPECULAR_EDGE_BAND_PX as f64) {
        return 0.0;
    }
    let t = (depth / rim_width.max(1e-6)).min(1.0);
    let normal = sdf_normal(x, y, shape);
    let facing = normal[0] * light_vector[0] + normal[1] * light_vector[1];

    let rim_band = (SPECULAR_EDGE_BAND_PX as f64 - depth).clamp(0.0, 1.0);
    let rim = rim_band * facing.max(SPECULAR_MIN_INCIDENCE as f64);

    let rel = liquid_rel(t);
    let body_weight = 1.0 - rel * (1.0 - rel).powi(2);
    let falloff = (1.0 - t).powf(SPECULAR_EXPONENT as f64);
    let lobe = (facing * SPECULAR_PRIMARY_LOBE as f64)
        .max(-facing * SPECULAR_COUNTER_LOBE as f64)
        .max(0.0);
    let sheen = body_weight * falloff * lobe.powf(SPECULAR_EXPONENT as f64);
    screen_combine(rim, sheen).clamp(0.0, 1.0)
}

/// Builds an RGBA8 white specular highlight map (`A` holds dithered intensity).
pub fn build_specular_pixels(
    geometry: DisplacementGeometry,
    angle_degrees: f32,
    raster_scale: f32,
) -> Result<GlassRaster> {
    anyhow::ensure!(
        geometry.width.is_finite()
            && geometry.height.is_finite()
            && geometry.width >= 1.0
            && geometry.height >= 1.0,
        "invalid specular map size: {}x{}",
        geometry.width,
        geometry.height
    );
    let sampling = resolve_raster_sampling(geometry, raster_scale);
    let w = sampling.width as usize;
    let h = sampling.height as usize;
    let light_vec = light_vector_from_angle(angle_degrees as f64);
    let mut pixels = vec![255u8; w * h * 4];
    let subpixels = [-0.375_f64, -0.125, 0.125, 0.375];
    let diag = (0.5 / sampling.scale_x).hypot(0.5 / sampling.scale_y);

    for y in 0..h {
        let py = (y as f64 + 0.5) / sampling.scale_y - sampling.shape.half_height;
        for x in 0..w {
            let px = (x as f64 + 0.5) / sampling.scale_x - sampling.shape.half_width;
            let dist = rounded_rect_sdf(
                px,
                py,
                sampling.shape.half_width,
                sampling.shape.half_height,
                sampling.shape.radius,
            );
            let intensity = if dist.abs() < diag {
                let mut acc = 0.0;
                for &dy in &subpixels {
                    for &dx in &subpixels {
                        acc += specular_intensity(
                            px + dx / sampling.scale_x,
                            py + dy / sampling.scale_y,
                            sampling.shape,
                            sampling.blur_radius,
                            light_vec,
                        ) / 16.0;
                    }
                }
                acc
            } else {
                specular_intensity(px, py, sampling.shape, sampling.blur_radius, light_vec)
            };

            let alpha = if intensity <= 0.0 {
                0
            } else {
                (intensity * 255.0 + bayer_offset(x, y))
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            pixels[(y * w + x) * 4 + 3] = alpha;
        }
    }

    Ok(GlassRaster {
        width: sampling.width,
        height: sampling.height,
        pixels: pixels.into(),
    })
}

/// Process-wide 8-entry LRU caches matching the reference implementation.
fn displacement_cache() -> &'static Mutex<SmallLruCache<String, Arc<GlassRaster>>> {
    static CACHE: OnceLock<Mutex<SmallLruCache<String, Arc<GlassRaster>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(SmallLruCache::new(8)))
}

fn specular_cache() -> &'static Mutex<SmallLruCache<String, Arc<GlassRaster>>> {
    static CACHE: OnceLock<Mutex<SmallLruCache<String, Arc<GlassRaster>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(SmallLruCache::new(8)))
}

pub fn get_or_build_displacement_map(
    geometry: DisplacementGeometry,
    density: f32,
) -> Result<Arc<GlassRaster>> {
    let sampling = resolve_raster_sampling(geometry, density);
    let key = format!(
        "{}@{}x{}",
        geometry.geometry_key(),
        sampling.width,
        sampling.height
    );
    if let Some(hit) = displacement_cache().lock().get(&key) {
        return Ok(hit);
    }
    let built = Arc::new(build_displacement_pixels(geometry, density)?);
    displacement_cache().lock().insert(key, built.clone());
    Ok(built)
}

pub fn get_or_build_specular_map(
    geometry: DisplacementGeometry,
    angle_degrees: f32,
    density: f32,
) -> Result<Arc<GlassRaster>> {
    let sampling = resolve_raster_sampling(geometry, density);
    let key = format!(
        "{}@{}x{}@{:.2}",
        geometry.geometry_key(),
        sampling.width,
        sampling.height,
        angle_degrees
    );
    if let Some(hit) = specular_cache().lock().get(&key) {
        return Ok(hit);
    }
    let built = Arc::new(build_specular_pixels(geometry, angle_degrees, density)?);
    specular_cache().lock().insert(key, built.clone());
    Ok(built)
}

pub fn clear_glass_raster_caches() {
    displacement_cache().lock().clear();
    specular_cache().lock().clear();
}

/// Pointer-reactive highlight angle and bounded `<= 10px` elastic shift state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidGlassPointerState {
    pub offset_percent_x: f32,
    pub offset_percent_y: f32,
}

impl Default for LiquidGlassPointerState {
    fn default() -> Self {
        Self {
            offset_percent_x: 0.0,
            offset_percent_y: 0.0,
        }
    }
}

impl LiquidGlassPointerState {
    pub fn from_pointer_in_rect(
        pointer_x: f32,
        pointer_y: f32,
        left: f32,
        top: f32,
        width: f32,
        height: f32,
    ) -> Self {
        if width <= 0.0 || height <= 0.0 {
            return Self::default();
        }
        let cx = left + width * 0.5;
        let cy = top + height * 0.5;
        let clamp = |v: f32| {
            if v.is_finite() {
                v.clamp(-MAX_OFFSET_PERCENT, MAX_OFFSET_PERCENT)
            } else {
                0.0
            }
        };
        Self {
            offset_percent_x: clamp(((pointer_x - cx) / width) * 100.0),
            offset_percent_y: clamp(((pointer_y - cy) / height) * 100.0),
        }
    }

    pub fn highlight_angle_deg(self) -> f32 {
        DEFAULT_SPECULAR_ANGLE_DEG + self.offset_percent_x * ANGLE_GAIN
    }

    pub fn elastic_shift_px(self, elasticity: f32) -> [f32; 2] {
        let factor = elasticity.clamp(0.0, 100.0) / 100.0;
        [
            (self.offset_percent_x / 100.0) * factor * MAX_ELASTIC_SHIFT_PX,
            (self.offset_percent_y / 100.0) * factor * MAX_ELASTIC_SHIFT_PX,
        ]
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct KawaseCBuffer {
    texel_size: [f32; 2],
    offset: f32,
    center_weight: f32,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct GlassCompositeCBuffer {
    surface_rect_px: [f32; 4],
    clip_rect_px: [f32; 4],
    viewport_and_elastic: [f32; 4],
    geometry_params: [f32; 4],
    optical_params: [f32; 4],
    tone_params: [f32; 4],
    tint_rgba: [f32; 4],
    variant_params: [f32; 4],
}

/// GPU Dual-Kawase blur pyramid + Liquid Glass optical shader renderer for Direct3D 11.
#[cfg(windows)]
#[derive(Debug)]
pub struct Dx11LiquidGlassRenderer {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    fullscreen_vs: ID3D11VertexShader,
    composite_vs: ID3D11VertexShader,
    kawase_down_ps: ID3D11PixelShader,
    kawase_up_ps: ID3D11PixelShader,
    composite_ps: ID3D11PixelShader,
    backdrop_sample_ps: ID3D11PixelShader,
    kawase_cb: ID3D11Buffer,
    composite_cb: ID3D11Buffer,
    down_chain: [Option<OffscreenTarget>; 4],
    up_chain: [Option<OffscreenTarget>; 4],
    sample_target: Option<OffscreenTarget>,
    sample_readback: Option<TextureReadback>,
    sample_pending: bool,
    test_output: Option<OffscreenTarget>,
}

#[cfg(windows)]
impl Dx11LiquidGlassRenderer {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            common: CommonPipelineObjects::new(device)?,
            fullscreen_vs: create_vertex_shader(
                device,
                compiled_shaders::LIQUID_GLASS_FULLSCREEN_VS,
            )?,
            composite_vs: create_vertex_shader(
                device,
                compiled_shaders::LIQUID_GLASS_COMPOSITE_VS,
            )?,
            kawase_down_ps: create_pixel_shader(
                device,
                compiled_shaders::LIQUID_GLASS_KAWASE_DOWN_PS,
            )?,
            kawase_up_ps: create_pixel_shader(device, compiled_shaders::LIQUID_GLASS_KAWASE_UP_PS)?,
            composite_ps: create_pixel_shader(device, compiled_shaders::LIQUID_GLASS_COMPOSITE_PS)?,
            backdrop_sample_ps: create_pixel_shader(
                device,
                compiled_shaders::LIQUID_GLASS_BACKDROP_SAMPLE_PS,
            )?,
            kawase_cb: create_constant_buffer::<KawaseCBuffer>(device)?,
            composite_cb: create_constant_buffer::<GlassCompositeCBuffer>(device)?,
            down_chain: [None, None, None, None],
            up_chain: [None, None, None, None],
            sample_target: None,
            sample_readback: None,
            sample_pending: false,
            test_output: None,
        })
    }

    /// Queue one 8×8 backdrop sample for a later frame.
    fn submit_backdrop_sample(
        &mut self,
        context: &ID3D11DeviceContext,
        backdrop_srv: &ID3D11ShaderResourceView,
        ctx: &Dx11SurfaceContext,
    ) -> Result<()> {
        let sample = OffscreenTarget::ensure(
            &mut self.sample_target,
            &self.device,
            8,
            8,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?
        .clone();
        let cb = GlassCompositeCBuffer {
            surface_rect_px: [
                ctx.bounds.origin.x.0,
                ctx.bounds.origin.y.0,
                ctx.bounds.size.width.0.max(1.0),
                ctx.bounds.size.height.0.max(1.0),
            ],
            viewport_and_elastic: [
                ctx.viewport_width.max(1) as f32,
                ctx.viewport_height.max(1) as f32,
                0.0,
                0.0,
            ],
            ..Default::default()
        };
        update_constant_buffer(context, &self.composite_cb, &cb)?;
        unbind_ps_srvs(context);
        draw_quad_pass(
            context,
            &self.fullscreen_vs,
            &self.backdrop_sample_ps,
            &self.composite_cb,
            &[Some(backdrop_srv.clone())],
            &self.common.linear_clamp_sampler,
            &sample.rtv,
            8,
            8,
            &self.common.blend_opaque,
            &self.common.depth_disabled,
            &self.common.rasterizer_none,
            None,
        );
        if self.sample_readback.is_none() {
            self.sample_readback = Some(TextureReadback::new(&self.device, &sample.texture)?);
        }
        self.sample_readback
            .as_ref()
            .expect("staging texture initialized")
            .copy_from(context, &sample.texture);
        self.sample_pending = true;
        Ok(())
    }

    fn poll_backdrop_sample(&mut self, context: &ID3D11DeviceContext) -> Option<image::RgbaImage> {
        let result = self.sample_readback.as_ref()?.try_read(context);
        if matches!(result, Ok(None)) {
            return None;
        }
        self.sample_pending = false;
        result.ok().flatten()
    }

    /// Runs the Dual-Kawase ping-pong pyramid and returns an SRV to the blurred backdrop.
    pub fn blur_backdrop(
        &mut self,
        context: &ID3D11DeviceContext,
        sharp_srv: &ID3D11ShaderResourceView,
        vp_w: u32,
        vp_h: u32,
        blur_amount_px: f32,
    ) -> Result<ID3D11ShaderResourceView> {
        Ok(self
            .blur_backdrop_target(context, sharp_srv, vp_w, vp_h, blur_amount_px)?
            .srv)
    }

    fn blur_backdrop_target(
        &mut self,
        context: &ID3D11DeviceContext,
        sharp_srv: &ID3D11ShaderResourceView,
        vp_w: u32,
        vp_h: u32,
        blur_amount_px: f32,
    ) -> Result<OffscreenTarget> {
        let levels = if blur_amount_px <= 4.0 {
            1
        } else if blur_amount_px <= 11.0 {
            2
        } else if blur_amount_px <= 23.0 {
            3
        } else {
            4
        };
        // Each additional pyramid level roughly doubles the footprint of a tap.
        let spread = (blur_amount_px / [1.25, 5.0, 11.0, 23.0][levels - 1]).clamp(0.4, 2.8);

        let mut prev_srv = sharp_srv.clone();
        let mut prev_w = vp_w.max(1);
        let mut prev_h = vp_h.max(1);

        for level in 0..levels {
            let dst_w = (prev_w / 2).max(1);
            let dst_h = (prev_h / 2).max(1);
            let dst = OffscreenTarget::ensure(
                &mut self.down_chain[level],
                &self.device,
                dst_w,
                dst_h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
            )?;
            let cb = KawaseCBuffer {
                texel_size: [1.0 / prev_w as f32, 1.0 / prev_h as f32],
                offset: spread * (1.0 + level as f32 * 0.25),
                // With no up-pass, balance the center against the two taps on each side.
                center_weight: if levels == 1 { 2.0 } else { 4.0 },
            };
            update_constant_buffer(context, &self.kawase_cb, &cb)?;
            unbind_ps_srvs(context);
            draw_quad_pass(
                context,
                &self.fullscreen_vs,
                &self.kawase_down_ps,
                &self.kawase_cb,
                &[Some(prev_srv)],
                &self.common.linear_clamp_sampler,
                &dst.rtv,
                dst_w,
                dst_h,
                &self.common.blend_opaque,
                &self.common.depth_disabled,
                &self.common.rasterizer_none,
                None,
            );
            prev_srv = dst.srv.clone();
            prev_w = dst_w;
            prev_h = dst_h;
        }

        if levels == 1 {
            return self
                .down_chain[0]
                .as_ref()
                .cloned()
                .context("missing kawase down level");
        }

        for level in (0..levels - 1).rev() {
            let match_down = self.down_chain[level]
                .as_ref()
                .context("missing kawase down level")?;
            let dst_w = match_down.width;
            let dst_h = match_down.height;
            let dst = OffscreenTarget::ensure(
                &mut self.up_chain[level],
                &self.device,
                dst_w,
                dst_h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
            )?;
            let cb = KawaseCBuffer {
                texel_size: [1.0 / prev_w as f32, 1.0 / prev_h as f32],
                offset: spread,
                center_weight: 0.0,
            };
            update_constant_buffer(context, &self.kawase_cb, &cb)?;
            unbind_ps_srvs(context);
            draw_quad_pass(
                context,
                &self.fullscreen_vs,
                &self.kawase_up_ps,
                &self.kawase_cb,
                &[Some(prev_srv)],
                &self.common.linear_clamp_sampler,
                &dst.rtv,
                dst_w,
                dst_h,
                &self.common.blend_opaque,
                &self.common.depth_disabled,
                &self.common.rasterizer_none,
                None,
            );
            prev_srv = dst.srv.clone();
            prev_w = dst_w;
            prev_h = dst_h;
        }

        self.up_chain
            .iter()
            .flatten()
            .find(|target| target.srv.as_raw() == prev_srv.as_raw())
            .cloned()
            .context("missing kawase up level")
    }

    fn blur_backdrop_shared(
        &mut self,
        context: &ID3D11DeviceContext,
        sharp_srv: &ID3D11ShaderResourceView,
        vp_w: u32,
        vp_h: u32,
        blur_amount_px: f32,
        frame_id: u64,
    ) -> Result<ID3D11ShaderResourceView> {
        if blur_amount_px <= 0.05 {
            return Ok(sharp_srv.clone());
        }
        if frame_id == 0 {
            return self.blur_backdrop(context, sharp_srv, vp_w, vp_h, blur_amount_px);
        }

        let key = SharedBlurKey {
            device: self.device.as_raw() as usize,
            source: sharp_srv.as_raw() as usize,
            frame_id,
            viewport: (vp_w.max(1), vp_h.max(1)),
            blur_bits: blur_amount_px.to_bits(),
        };
        let mut cache = shared_blur_cache().lock();
        if let Some(entry) = cache.iter().find(|entry| entry.key == key) {
            return Ok(entry.target.srv.clone());
        }
        // Recycle only an older snapshot of this source. Other blur amounts in
        // the current generation may still be sampled by a later surface.
        let reusable = cache.iter().position(|entry| {
            entry.key.device == key.device
                && entry.key.source == key.source
                && entry.key.frame_id != frame_id
        }).map(|index| cache.remove(index).target);
        drop(cache);

        // Only the last half-resolution texture escapes the pyramid.
        let slot = |r: &mut Self, output| {
            let dst = if blur_amount_px <= 4.0 { &mut r.down_chain[0] } else { &mut r.up_chain[0] };
            std::mem::replace(dst, output)
        };
        let saved = slot(self, reusable);
        let rendered = self.blur_backdrop_target(context, sharp_srv, vp_w, vp_h, blur_amount_px);
        slot(self, saved);
        let target = rendered?;
        let result = target.srv.clone();
        let mut cache = shared_blur_cache().lock();
        cache.retain(|entry| entry.key != key);
        if cache.len() >= 8 {
            cache.remove(0);
        }
        cache.push(SharedBlurEntry { key, target });
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn composite_to_rtv(
        &mut self,
        context: &ID3D11DeviceContext,
        target_rtv: &ID3D11RenderTargetView,
        sharp_backdrop_srv: &ID3D11ShaderResourceView,
        ctx: &Dx11SurfaceContext,
        tone: MaterialTone,
        theme: LiquidGlassTheme,
        pointer: LiquidGlassPointerState,
        follow_pointer: bool,
        tint_override: Option<[f32; 3]>,
        backdrop_frame_id: u64,
        variant: LiquidGlassVariant,
        quality: LiquidGlassQuality,
    ) -> Result<()> {
        let theme = theme.clamped();
        let vp_w = ctx.viewport_width.max(1);
        let vp_h = ctx.viewport_height.max(1);
        let blur_amount = match variant {
            LiquidGlassVariant::Regular => theme.blur_amount,
            LiquidGlassVariant::Floating | LiquidGlassVariant::PlayerBar => theme.blur_amount * 0.5,
            LiquidGlassVariant::Clear => (theme.blur_amount * 0.28).min(8.0),
        };
        let blur_srv = self.blur_backdrop_shared(
            context,
            sharp_backdrop_srv,
            vp_w,
            vp_h,
            blur_amount,
            backdrop_frame_id,
        )?;

        let transmission = LiquidGlassTransmission::for_surface(tone, variant);
        let w = ctx.bounds.size.width.0.max(1.0);
        let h = ctx.bounds.size.height.0.max(1.0);
        let max_r = (w.min(h) * 0.5).max(0.0);
        let avg_radius = (ctx.corner_radii.top_left.0
            + ctx.corner_radii.top_right.0
            + ctx.corner_radii.bottom_right.0
            + ctx.corner_radii.bottom_left.0)
            * 0.25;
        let corner_radius = avg_radius.clamp(0.0, max_r);

        let base_scale =
            displacement_scale_for_radius(corner_radius, theme.displacement_scale / 100.0);
        let ch = resolve_channel_scales(base_scale, theme.aberration_intensity);
        let elastic = if follow_pointer {
            pointer.elastic_shift_px(theme.elasticity)
        } else {
            [0.0, 0.0]
        };
        let angle_deg = if follow_pointer {
            pointer.highlight_angle_deg()
        } else {
            DEFAULT_SPECULAR_ANGLE_DEG
        };
        let tint_rgb = tint_override.unwrap_or(transmission.tint_rgb);
        let floating = matches!(variant, LiquidGlassVariant::Floating | LiquidGlassVariant::PlayerBar);
        let light_player = variant == LiquidGlassVariant::PlayerBar && tone == MaterialTone::Light;
        let blur_mix = (blur_amount / if floating { 2.5 } else { 4.0 }).clamp(0.0, 1.0);
        let variant_params = [
            if light_player { -1.0 } else if variant == LiquidGlassVariant::Clear { 1.0 } else { 0.0 },
            if matches!(quality, LiquidGlassQuality::High) { 1.0 } else { 0.0 },
            match (floating, tone) {
                (true, MaterialTone::Light) => 0.28,
                (true, MaterialTone::Dark) => 1.0,
                _ => 0.6,
            },
            if floating || quality == LiquidGlassQuality::High { 1.0 } else { 0.72 },
        ];

        let cb = GlassCompositeCBuffer {
            surface_rect_px: [ctx.bounds.origin.x.0, ctx.bounds.origin.y.0, w, h],
            clip_rect_px: [
                ctx.content_mask.bounds.origin.x.0,
                ctx.content_mask.bounds.origin.y.0,
                ctx.content_mask.bounds.size.width.0,
                ctx.content_mask.bounds.size.height.0,
            ],
            viewport_and_elastic: [vp_w as f32, vp_h as f32, elastic[0], elastic[1]],
            geometry_params: [
                corner_radius,
                if floating { corner_radius * 0.50 } else { (corner_radius * 0.43).clamp(1.0, 24.0) },
                ch.red, ch.green,
            ],
            optical_params: [
                ch.blue,
                angle_deg.to_radians(),
                (theme.saturation / 100.0) * transmission.transmit_saturation,
                transmission.transmit_contrast,
            ],
            tone_params: [
                transmission.brightness_luma,
                resolve_specular_map_strength(theme.specular_opacity),
                (theme.tint_opacity / 100.0).clamp(0.0, 1.0),
                blur_mix,
            ],
            tint_rgba: [
                tint_rgb[0], tint_rgb[1], tint_rgb[2],
                match (floating, tone) {
                    (true, MaterialTone::Light) => 1.0,
                    (true, MaterialTone::Dark) => -1.0,
                    _ => 0.0,
                },
            ],
            variant_params,
        };
        update_constant_buffer(context, &self.composite_cb, &cb)?;
        unbind_ps_srvs(context);

        let scissor = content_mask_to_scissor(&ctx.content_mask, vp_w, vp_h);
        draw_quad_pass(
            context,
            &self.composite_vs,
            &self.composite_ps,
            &self.composite_cb,
            &[Some(sharp_backdrop_srv.clone()), Some(blur_srv)],
            &self.common.linear_clamp_sampler,
            target_rtv,
            vp_w,
            vp_h,
            &self.common.blend_alpha,
            &self.common.depth_disabled,
            &self.common.rasterizer_scissor,
            Some(scissor),
        );
        Ok(())
    }

    /// Headless render-to-texture helper used for automated DX11 GPU verification tests.
    pub fn render_to_offscreen(
        &mut self,
        context: &ID3D11DeviceContext,
        backdrop_srv: &ID3D11ShaderResourceView,
        ctx: &Dx11SurfaceContext,
        tone: MaterialTone,
        theme: LiquidGlassTheme,
        pointer: LiquidGlassPointerState,
    ) -> Result<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D> {
        let dst = OffscreenTarget::ensure(
            &mut self.test_output,
            &self.device,
            ctx.viewport_width,
            ctx.viewport_height,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?
        .clone();
        let clear = [0.0f32, 0.0, 0.0, 0.0];
        // SAFETY: Valid RTV created on `self.device`.
        unsafe { context.ClearRenderTargetView(&dst.rtv, &clear) };
        self.composite_to_rtv(
            context,
            &dst.rtv,
            backdrop_srv,
            ctx,
            tone,
            theme,
            pointer,
            true,
            None,
            ctx.backdrop_frame_id,
            LiquidGlassVariant::Regular,
            LiquidGlassQuality::Performance,
        )?;
        Ok(dst.texture)
    }
}

/// Dynamic parameters controlling a GPUI `LiquidGlassSurface`.
#[derive(Debug, Clone)]
pub struct LiquidGlassSurfaceParams {
    pub settings: LiquidGlassSettings,
    pub app_tone: MaterialTone,
    pub sampled_luminance: Option<f64>,
    pub pointer: LiquidGlassPointerState,
    pub tint_override: Option<[f32; 3]>,
    pub variant: LiquidGlassVariant,
    pub quality: LiquidGlassQuality,
}

impl Default for LiquidGlassSurfaceParams {
    fn default() -> Self {
        Self {
            settings: LiquidGlassSettings::default(),
            app_tone: MaterialTone::Dark,
            sampled_luminance: None,
            pointer: LiquidGlassPointerState::default(),
            tint_override: None,
            variant: LiquidGlassVariant::Regular,
            quality: LiquidGlassQuality::Performance,
        }
    }
}

/// GPUI [`CustomGpuSurface`] rendering multi-pass Dual-Kawase blur + Liquid Glass optics.
#[derive(Debug)]
pub struct LiquidGlassSurface {
    params: Mutex<LiquidGlassSurfaceParams>,
    #[cfg(windows)]
    renderer: Mutex<Option<Dx11LiquidGlassRenderer>>,
    backdrop_luminance: Arc<Mutex<Option<f64>>>,
    #[cfg(not(windows))]
    adaptation: Arc<crate::portable::liquid_glass::GlassAdaptation>,
}

impl LiquidGlassSurface {
    pub fn new(params: LiquidGlassSurfaceParams) -> Self {
        let backdrop_luminance = Arc::new(Mutex::new(None));
        Self {
            params: Mutex::new(params),
            #[cfg(windows)]
            renderer: Mutex::new(None),
            #[cfg(not(windows))]
            adaptation: Arc::new(crate::portable::liquid_glass::GlassAdaptation::new(
                backdrop_luminance.clone(),
            )),
            backdrop_luminance,
        }
    }

    pub fn update_params(&self, params: LiquidGlassSurfaceParams) {
        *self.params.lock() = params;
    }

    /// Returns explicit or GPU-sampled backdrop luminance (`0.0..=1.0`), if available.
    pub fn sampled_luminance(&self) -> Option<f64> {
        self.params
            .lock()
            .sampled_luminance
            .or(*self.backdrop_luminance.lock())
    }

    /// Evaluates sampled backdrop environment classification from RGBA8 backdrop pixels.
    pub fn analyze_backdrop(&self, rgba_pixels: &[u8]) -> LiquidGlassEnvironment {
        let is_dark = self.params.lock().app_tone == MaterialTone::Dark;
        if rgba_pixels.len() < 4 {
            fallback_liquid_glass_environment(is_dark)
        } else {
            let env = analyze_liquid_glass_pixels(rgba_pixels, is_dark);
            self.params.lock().sampled_luminance = Some(env.luminance);
            *self.backdrop_luminance.lock() = Some(env.luminance);
            env
        }
    }
}

#[cfg(not(windows))]
impl gpui::CustomGpuSurface for LiquidGlassSurface {
    fn needs_backdrop(&self) -> bool {
        true
    }

    fn paint_gpui(&self, w: &mut gpui::Window, bounds: gpui::Bounds<gpui::Pixels>, corners: gpui::Corners<gpui::Pixels>) {
        let params = self.params.lock().clone();
        crate::portable::liquid_glass::paint(&params, &self.adaptation, w, bounds, corners);
    }
}

#[cfg(windows)]
impl CustomGpuSurface for LiquidGlassSurface {
    fn needs_backdrop(&self) -> bool {
        true
    }

    fn can_share_backdrop(&self) -> bool {
        true
    }

    fn needs_follow_up_frame(&self) -> bool {
        let params = self.params.lock();
        params.sampled_luminance.is_none()
            && params.settings.adaptive_tone
            && !params.settings.over_light
            && self.renderer.lock().as_ref().is_some_and(|r| r.sample_pending)
    }

    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        // SAFETY: `DirectXRenderer` passes valid borrowed COM pointers for the call duration.
        let device: ID3D11Device = unsafe { clone_borrowed_com(ctx.device) }
            .context("LiquidGlassSurface requires a valid ID3D11Device")?;
        // SAFETY: Valid borrowed ID3D11DeviceContext.
        let context: ID3D11DeviceContext = unsafe { clone_borrowed_com(ctx.device_context) }
            .context("LiquidGlassSurface requires a valid ID3D11DeviceContext")?;
        // SAFETY: Valid borrowed ID3D11RenderTargetView.
        let rtv: ID3D11RenderTargetView = unsafe { clone_borrowed_com(ctx.render_target_view) }
            .context("LiquidGlassSurface requires an active RTV")?;
        // SAFETY: `needs_backdrop()` returns true so `DirectXRenderer` snapshots the scene into `backdrop_srv`.
        let backdrop_srv: ID3D11ShaderResourceView =
            unsafe { clone_borrowed_com(ctx.backdrop_srv) }
                .context("LiquidGlassSurface requires a backdrop SRV snapshot")?;

        let params = self.params.lock().clone();

        let mut renderer_guard = self.renderer.lock();
        let recreate = renderer_guard
            .as_ref()
            .is_none_or(|r| !same_com_device(&r.device, ctx.device));
        if recreate {
            *renderer_guard = Some(Dx11LiquidGlassRenderer::new(&device)?);
            *self.backdrop_luminance.lock() = None;
        }
        let renderer = renderer_guard.as_mut().expect("renderer initialized");

        let effective_luminance = if let Some(explicit) = params.sampled_luminance {
            Some(explicit)
        } else if params.settings.adaptive_tone && !params.settings.over_light {
            let mut luminance = None;
            if renderer.sample_pending {
                if let Some(rgba) = renderer.poll_backdrop_sample(&context) {
                    let env = analyze_liquid_glass_pixels(
                        rgba.as_raw(),
                        params.app_tone == MaterialTone::Dark,
                    );
                    luminance = Some(env.luminance);
                    *self.backdrop_luminance.lock() = luminance;
                    let mut shared = shared_backdrop_sample_state().lock();
                    shared.device = ctx.device as usize;
                    shared.luminance = luminance;
                }
            }

            let mut submit_sample = false;
            {
                let mut shared = shared_backdrop_sample_state().lock();
                if shared.device != ctx.device as usize {
                    *shared = SharedBackdropSampleState {
                        device: ctx.device as usize,
                        ..Default::default()
                    };
                }
                if luminance.is_none() {
                    luminance = shared.luminance;
                }
                if !renderer.sample_pending
                    && shared
                        .last_submit
                        .is_none_or(|time| time.elapsed() >= Duration::from_millis(120))
                {
                    shared.last_submit = Some(Instant::now());
                    submit_sample = true;
                }
            }
            if submit_sample {
                let _ = renderer.submit_backdrop_sample(&context, &backdrop_srv, ctx);
            }
            luminance
        } else {
            None
        };

        let (tone, theme) = params
            .settings
            .resolve_active_theme(params.app_tone, effective_luminance);

        renderer.composite_to_rtv(
            &context,
            &rtv,
            &backdrop_srv,
            ctx,
            tone,
            theme,
            params.pointer,
            params.settings.follow_pointer,
            params.tint_override,
            ctx.backdrop_frame_id,
            params.variant,
            params.quality,
        )
    }
}

pub fn default_fluid_tint() -> Hsla {
    gpui::hsla(0.62, 0.45, 0.14, 1.0)
}
