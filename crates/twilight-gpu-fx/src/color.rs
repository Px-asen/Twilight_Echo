//! Perceptual OkLab color conversions (Björn Ottosson) and Rec.709 backdrop luminance analysis.

use serde::{Deserialize, Serialize};

/// Perceptual OkLab tuple `(L, a, b)`.
pub type OkLab = [f32; 3];

/// UI polarity driving tone-adaptive material, transmission, and Fluid luminance ceilings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MaterialTone {
    Light,
    #[default]
    Dark,
}

/// Adaptive backdrop classification emitted by environment luminance sampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiquidGlassContext {
    Bright,
    Dark,
    #[default]
    Balanced,
    Busy,
}

/// Luminance threshold at or above which Light Liquid Glass automatically flips to Dark mode.
pub const ADAPTIVE_TONE_LUMINANCE_THRESHOLD: f64 = 0.62;
const MIN_ENV_ALPHA: u8 = 128;
const MAX_CONTEXT_ALPHA: f64 = 0.68;
const MIN_CONTEXT_ALPHA: f64 = 0.24;
const MAX_SOLID_CONTEXT_ALPHA: f64 = 0.42;

/// Summary of sampled backdrop optical environment for adaptive chrome materials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiquidGlassEnvironment {
    pub context: LiquidGlassContext,
    /// Mean Rec.709 relative luminance in `[0.0, 1.0]`.
    pub luminance: f64,
    /// Weighted luminance variance across sampled opaque pixels.
    pub variance: f64,
    pub mean_rgb: [u8; 3],
    pub surface_alpha: f32,
    pub shadow_alpha: f32,
    pub rim_alpha: f32,
    pub diffusion_px: f32,
    pub dark_labels: bool,
    pub label_rgb: [u8; 3],
    pub material_rgb: [u8; 3],
}

#[inline]
pub fn srgb_channel_to_linear(channel01: f64) -> f64 {
    let c = channel01.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn linear_channel_to_srgb(linear: f64) -> f64 {
    let c = linear.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Converts normalized sRGB `[0..1]` channels to perceptual OkLab `(L, a, b)`.
#[inline]
pub fn srgb_to_oklab(r01: f64, g01: f64, b01: f64) -> [f64; 3] {
    let r = srgb_channel_to_linear(r01);
    let g = srgb_channel_to_linear(g01);
    let b = srgb_channel_to_linear(b01);

    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();

    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

/// Converts perceptual OkLab `(L, a, b)` directly to unclamped linear RGB.
#[inline]
pub fn oklab_to_linear_rgb(l: f64, a: f64, b: f64) -> [f64; 3] {
    let l_root = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_root = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_root = l - 0.089_484_177_5 * a - 1.291_485_548 * b;

    let l3 = l_root * l_root * l_root;
    let m3 = m_root * m_root * m_root;
    let s3 = s_root * s_root * s_root;

    [
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701 * s3,
    ]
}

/// Converts OkLab to sRGB `[0..1]` while binary-searching chroma inside the sRGB cube
/// (6 steps) so out-of-gamut colors clip along constant hue and lightness.
pub fn oklab_to_gamut_srgb(l: f64, a: f64, b: f64) -> [f64; 3] {
    let clamped_l = l.clamp(0.0, 1.0);
    let [mut lr, mut lg, mut lb] = oklab_to_linear_rgb(clamped_l, a, b);
    if lr < 0.0 || lr > 1.0 || lg < 0.0 || lg > 1.0 || lb < 0.0 || lb > 1.0 {
        let mut low = 0.0;
        let mut high = 1.0;
        for _ in 0..6 {
            let mid = (low + high) * 0.5;
            let [tr, tg, tb] = oklab_to_linear_rgb(clamped_l, a * mid, b * mid);
            if tr >= -0.0005
                && tr <= 1.0005
                && tg >= -0.0005
                && tg <= 1.0005
                && tb >= -0.0005
                && tb <= 1.0005
            {
                low = mid;
            } else {
                high = mid;
            }
        }
        [lr, lg, lb] = oklab_to_linear_rgb(clamped_l, a * low, b * low);
    }
    [
        linear_channel_to_srgb(lr),
        linear_channel_to_srgb(lg),
        linear_channel_to_srgb(lb),
    ]
}

/// Perceptual OkLab separation distance with `0.65` lightness weighting matching Fluid mastering.
#[inline]
pub fn oklab_distance(a: OkLab, b: OkLab) -> f64 {
    let dl = (a[0] as f64 - b[0] as f64) * 0.65;
    let da = a[1] as f64 - b[1] as f64;
    let db = a[2] as f64 - b[2] as f64;
    (dl * dl + da * da + db * db).sqrt()
}

/// Rec.709 relative luminance for `[0..255]` sRGB channels.
#[inline]
pub fn relative_luminance(red: u8, green: u8, blue: u8) -> f64 {
    let r = srgb_channel_to_linear(red as f64 / 255.0);
    let g = srgb_channel_to_linear(green as f64 / 255.0);
    let b = srgb_channel_to_linear(blue as f64 / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Flips light Liquid Glass to dark profile once backdrop luminance reaches `0.62`.
#[inline]
pub fn resolve_adaptive_glass_tone(
    mean_luminance: f64,
    current_tone: MaterialTone,
) -> MaterialTone {
    if current_tone == MaterialTone::Light
        && mean_luminance.is_finite()
        && mean_luminance >= ADAPTIVE_TONE_LUMINANCE_THRESHOLD
    {
        MaterialTone::Dark
    } else {
        current_tone
    }
}

fn environment_from_stats(
    red: u8,
    green: u8,
    blue: u8,
    luminance: f64,
    variance: f64,
    fallback: bool,
) -> LiquidGlassEnvironment {
    let busy = variance >= 0.034;
    let context = if busy {
        LiquidGlassContext::Busy
    } else if luminance >= 0.68 {
        LiquidGlassContext::Bright
    } else if luminance <= 0.32 {
        LiquidGlassContext::Dark
    } else {
        LiquidGlassContext::Balanced
    };

    let dark_labels = luminance <= 0.52;
    let density = (0.3
        + (luminance - 0.5).abs() * 0.28
        + if busy { 0.12 } else { 0.0 }
        + if fallback { 0.05 } else { 0.0 })
    .clamp(
        MIN_CONTEXT_ALPHA,
        if fallback {
            MAX_SOLID_CONTEXT_ALPHA
        } else {
            MAX_CONTEXT_ALPHA
        },
    );
    let shadow = (0.1_f64 + if dark_labels { 0.15 } else { 0.05 } + if busy { 0.11 } else { 0.0 })
        .clamp(0.1, 0.36);

    let label_rgb = if dark_labels {
        [248, 250, 252]
    } else {
        [15, 23, 42]
    };
    let substrate = if dark_labels {
        [8.0, 10.0, 14.0]
    } else {
        [250.0, 252.0, 255.0]
    };
    let weight = if dark_labels { 0.2 } else { 0.22 };
    let mix_channel = |ch: u8, sub: f64| -> u8 {
        ((ch as f64 * (1.0 - weight) + sub * weight).round()).clamp(0.0, 255.0) as u8
    };

    LiquidGlassEnvironment {
        context,
        luminance,
        variance,
        mean_rgb: [red, green, blue],
        surface_alpha: density as f32,
        shadow_alpha: shadow as f32,
        rim_alpha: if dark_labels { 0.48 } else { 0.62 },
        diffusion_px: if busy { 22.0 } else { 16.0 },
        dark_labels,
        label_rgb,
        material_rgb: [
            mix_channel(red, substrate[0]),
            mix_channel(green, substrate[1]),
            mix_channel(blue, substrate[2]),
        ],
    }
}

/// Default environment metrics when no backdrop texture pixels can be sampled.
pub fn fallback_liquid_glass_environment(is_dark: bool) -> LiquidGlassEnvironment {
    if is_dark {
        environment_from_stats(26, 32, 44, 0.014, 0.0, true)
    } else {
        environment_from_stats(241, 245, 249, 0.907, 0.0, true)
    }
}

/// Computes environment metrics for a solid RGB backdrop color.
pub fn analyze_liquid_glass_rgb(red: u8, green: u8, blue: u8) -> LiquidGlassEnvironment {
    environment_from_stats(
        red,
        green,
        blue,
        relative_luminance(red, green, blue),
        0.0,
        true,
    )
}

/// Samples RGBA8 pixels (filtering `alpha >= 128`) and computes Rec.709 luminance & variance.
pub fn analyze_liquid_glass_pixels(
    rgba_pixels: &[u8],
    is_dark_fallback: bool,
) -> LiquidGlassEnvironment {
    let mut weight = 0.0;
    let mut red = 0.0;
    let mut green = 0.0;
    let mut blue = 0.0;
    let mut luminance = 0.0;

    for px in rgba_pixels.chunks_exact(4) {
        if px[3] < MIN_ENV_ALPHA {
            continue;
        }
        let na = px[3] as f64 / 255.0;
        let lum = relative_luminance(px[0], px[1], px[2]);
        weight += na;
        red += px[0] as f64 * na;
        green += px[1] as f64 * na;
        blue += px[2] as f64 * na;
        luminance += lum * na;
    }

    if weight <= 0.0 {
        return fallback_liquid_glass_environment(is_dark_fallback);
    }

    let mean_luminance = luminance / weight;
    let mut variance = 0.0;
    for px in rgba_pixels.chunks_exact(4) {
        if px[3] < MIN_ENV_ALPHA {
            continue;
        }
        let na = px[3] as f64 / 255.0;
        let delta = relative_luminance(px[0], px[1], px[2]) - mean_luminance;
        variance += delta * delta * na;
    }

    environment_from_stats(
        (red / weight).round().clamp(0.0, 255.0) as u8,
        (green / weight).round().clamp(0.0, 255.0) as u8,
        (blue / weight).round().clamp(0.0, 255.0) as u8,
        mean_luminance,
        variance / weight,
        false,
    )
}
