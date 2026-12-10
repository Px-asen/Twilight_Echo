//! Color parsing, alpha compositing, WCAG contrast ratios, and adaptive cover-accent solver.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// Canonical theme tone (`pureWhite` light tone vs `dark` dark tone).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ThemeTone {
    /// Light ("Pure White") appearance variant.
    #[serde(rename = "pureWhite")]
    PureWhite,
    /// Dark appearance variant.
    #[default]
    #[serde(rename = "dark")]
    Dark,
}

impl ThemeTone {
    /// Returns the DOM `data-theme` attribute string (`"pureWhite"` or `"dark"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PureWhite => "pureWhite",
            Self::Dark => "dark",
        }
    }

    /// Returns the default canvas color behind translucent window surfaces for this tone.
    pub const fn default_canvas(self) -> &'static str {
        match self {
            Self::PureWhite => "#f4f4f7",
            Self::Dark => "#17181a",
        }
    }
}

/// Behavior of `appearance.contrastGuard`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ContrastGuardMode {
    /// Do not inspect or adjust text contrast.
    Off,
    /// Report low-contrast foreground/background pairs without altering token values.
    #[default]
    Warn,
    /// Automatically clamp/adjust low-contrast foreground tokens to meet the minimum ratio.
    Enforce,
}

/// Parsed sRGBA color with channels `r, g, b` in `0.0..=255.0` and `a` in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeRgbColor {
    /// Red channel in `[0, 255]`.
    pub r: f64,
    /// Green channel in `[0, 255]`.
    pub g: f64,
    /// Blue channel in `[0, 255]`.
    pub b: f64,
    /// Alpha channel in `[0, 1]`.
    pub a: f64,
}

impl ThemeRgbColor {
    /// Creates a new `ThemeRgbColor`.
    pub const fn new(r: f64, g: f64, b: f64, a: f64) -> Self {
        Self { r, g, b, a }
    }
}

/// Contrast audit finding for a foreground/background token pair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContrastDiagnostic {
    /// Foreground token ID (for example `color.neutral.900`).
    pub foreground_token_id: String,
    /// Background token ID (for example `surface.app`).
    pub background_token_id: String,
    /// Measured WCAG contrast ratio after compositing over canvas.
    pub ratio: f64,
    /// Minimum required contrast ratio (typically `4.5`).
    pub minimum: f64,
    /// Corrected foreground value when contrast guard enforces a fix.
    pub corrected_value: Option<String>,
}

/// Validates whether a CSS color literal conforms to Twilight Echo's allowed color subset.
///
/// Mirrors `isThemeColor` in `src/shared/theme.ts`: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`,
/// `rgb(...)`, `rgba(...)`, `hsl(...)`, `hsla(...)`, `transparent`, and `currentColor`.
pub fn is_theme_color(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("transparent") || trimmed.eq_ignore_ascii_case("currentcolor") {
        return true;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let lower = trimmed.to_ascii_lowercase();
    for prefix in ["rgb(", "rgba(", "hsl(", "hsla("] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if let Some(inner) = rest.strip_suffix(')') {
                return !inner.is_empty()
                    && inner.len() <= 80
                    && !inner.contains('(')
                    && !inner.contains(')');
            }
        }
    }
    false
}

/// Parses a color string (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `hsl()`,
/// `hsla()`, `transparent`) into `ThemeRgbColor`.
pub fn parse_theme_rgb(value: &str) -> Option<ThemeRgbColor> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("transparent") {
        return Some(ThemeRgbColor::new(0.0, 0.0, 0.0, 0.0));
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        return parse_hex_color(hex);
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        return parse_rgb_functional(inner);
    }
    if let Some(inner) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|s| s.strip_suffix(')'))
    {
        return parse_hsl_functional(inner);
    }
    None
}

fn parse_hex_color(hex: &str) -> Option<ThemeRgbColor> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(ThemeRgbColor::new(
                f64::from(r),
                f64::from(g),
                f64::from(b),
                1.0,
            ))
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
            Some(ThemeRgbColor::new(
                f64::from(r),
                f64::from(g),
                f64::from(b),
                f64::from(a) / 255.0,
            ))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(ThemeRgbColor::new(
                f64::from(r),
                f64::from(g),
                f64::from(b),
                1.0,
            ))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(ThemeRgbColor::new(
                f64::from(r),
                f64::from(g),
                f64::from(b),
                f64::from(a) / 255.0,
            ))
        }
        _ => None,
    }
}

fn parse_rgb_functional(inner: &str) -> Option<ThemeRgbColor> {
    let (channels_part, alpha_opt) = if let Some((left, right)) = inner.split_once('/') {
        (left.trim(), Some(right.trim()))
    } else {
        (inner.trim(), None)
    };
    let parts: Vec<&str> = if channels_part.contains(',') {
        channels_part.split(',').map(str::trim).collect()
    } else {
        channels_part.split_whitespace().collect()
    };

    let (r_str, g_str, b_str, a_str) = match (parts.len(), alpha_opt) {
        (3, None) => (parts[0], parts[1], parts[2], None),
        (3, Some(a)) => (parts[0], parts[1], parts[2], Some(a)),
        (4, None) => (parts[0], parts[1], parts[2], Some(parts[3])),
        _ => return None,
    };

    let parse_channel = |s: &str| -> Option<f64> {
        let v: f64 = s.parse().ok()?;
        if v.is_finite() && (0.0..=255.0).contains(&v) {
            Some(v)
        } else {
            None
        }
    };
    let r = parse_channel(r_str)?;
    let g = parse_channel(g_str)?;
    let b = parse_channel(b_str)?;
    let a = parse_alpha_opt(a_str)?;
    Some(ThemeRgbColor::new(r, g, b, a))
}

fn parse_hsl_functional(inner: &str) -> Option<ThemeRgbColor> {
    let (channels_part, alpha_opt) = if let Some((left, right)) = inner.split_once('/') {
        (left.trim(), Some(right.trim()))
    } else {
        (inner.trim(), None)
    };
    let parts: Vec<&str> = if channels_part.contains(',') {
        channels_part.split(',').map(str::trim).collect()
    } else {
        channels_part.split_whitespace().collect()
    };
    let (h_str, s_str, l_str, a_str) = match (parts.len(), alpha_opt) {
        (3, None) => (parts[0], parts[1], parts[2], None),
        (3, Some(a)) => (parts[0], parts[1], parts[2], Some(a)),
        (4, None) => (parts[0], parts[1], parts[2], Some(parts[3])),
        _ => return None,
    };
    let h_raw = h_str.strip_suffix("deg").unwrap_or(h_str);
    let h_deg: f64 = h_raw.parse().ok()?;
    let s_pct: f64 = s_str.strip_suffix('%')?.parse().ok()?;
    let l_pct: f64 = l_str.strip_suffix('%')?.parse().ok()?;
    if !h_deg.is_finite()
        || !s_pct.is_finite()
        || !l_pct.is_finite()
        || !(0.0..=100.0).contains(&s_pct)
        || !(0.0..=100.0).contains(&l_pct)
    {
        return None;
    }
    let a = parse_alpha_opt(a_str)?;
    let h = ((h_deg % 360.0) + 360.0) % 360.0;
    let s = s_pct / 100.0;
    let l = l_pct / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Some(ThemeRgbColor::new(
        ((r1 + m) * 255.0).round(),
        ((g1 + m) * 255.0).round(),
        ((b1 + m) * 255.0).round(),
        a,
    ))
}

fn parse_alpha_opt(a_str: Option<&str>) -> Option<f64> {
    match a_str {
        None | Some("") => Some(1.0),
        Some(s) => {
            let v = if let Some(pct) = s.strip_suffix('%') {
                pct.parse::<f64>().ok()? / 100.0
            } else {
                s.parse::<f64>().ok()?
            };
            if v.is_finite() && (0.0..=1.0).contains(&v) {
                Some(v)
            } else {
                None
            }
        }
    }
}

/// Alpha-composites `foreground` over `background` using standard Porter-Duff source-over math.
pub fn composite_theme_color(
    foreground: ThemeRgbColor,
    background: ThemeRgbColor,
) -> ThemeRgbColor {
    let alpha = foreground.a + background.a * (1.0 - foreground.a);
    if alpha <= 0.0 {
        return ThemeRgbColor::new(0.0, 0.0, 0.0, 0.0);
    }
    ThemeRgbColor::new(
        ((foreground.r * foreground.a + background.r * background.a * (1.0 - foreground.a))
            / alpha)
            .round(),
        ((foreground.g * foreground.a + background.g * background.a * (1.0 - foreground.a))
            / alpha)
            .round(),
        ((foreground.b * foreground.a + background.b * background.a * (1.0 - foreground.a))
            / alpha)
            .round(),
        alpha,
    )
}

/// Linearly interpolates between two `ThemeRgbColor` values with rounded 8-bit channels.
pub fn mix_theme_colors(from: ThemeRgbColor, to: ThemeRgbColor, amount: f64) -> ThemeRgbColor {
    let ratio = amount.clamp(0.0, 1.0);
    ThemeRgbColor::new(
        (from.r + (to.r - from.r) * ratio).round(),
        (from.g + (to.g - from.g) * ratio).round(),
        (from.b + (to.b - from.b) * ratio).round(),
        from.a + (to.a - from.a) * ratio,
    )
}

/// Formats `ThemeRgbColor` RGB channels as lowercase `#rrggbb`.
pub fn theme_rgb_to_hex(color: ThemeRgbColor) -> String {
    let r = color.r.round().clamp(0.0, 255.0) as u8;
    let g = color.g.round().clamp(0.0, 255.0) as u8;
    let b = color.b.round().clamp(0.0, 255.0) as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Computes WCAG relative luminance using Twilight Echo's `0.03928` linearization threshold.
pub fn theme_relative_luminance(color: ThemeRgbColor) -> f64 {
    let linearize = |channel: f64| -> f64 {
        let normalized = channel / 255.0;
        if normalized <= 0.03928 {
            normalized / 12.92
        } else {
            ((normalized + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linearize(color.r) + 0.7152 * linearize(color.g) + 0.0722 * linearize(color.b)
}

/// Computes WCAG contrast ratio between `foreground` and `background` composited over `canvas`.
pub fn theme_contrast_ratio(foreground: &str, background: &str, canvas: &str) -> Option<f64> {
    let canvas_color = parse_theme_rgb(canvas)?;
    let foreground_color = parse_theme_rgb(foreground)?;
    let background_color = parse_theme_rgb(background)?;
    let opaque_bg = composite_theme_color(background_color, canvas_color);
    let opaque_fg = composite_theme_color(foreground_color, opaque_bg);
    let fg_lum = theme_relative_luminance(opaque_fg);
    let bg_lum = theme_relative_luminance(opaque_bg);
    let light = fg_lum.max(bg_lum);
    let dark = fg_lum.min(bg_lum);
    Some((light + 0.05) / (dark + 0.05))
}

/// Returns `foreground` unchanged if its contrast against `background` meets `minimum`,
/// or picks the highest-contrast accessible neutral fallback (`#111827`, `#f8fafc`, `#000000`, `#ffffff`).
pub fn ensure_theme_text_contrast(
    foreground: &str,
    background: &str,
    minimum: f64,
    canvas: &str,
) -> String {
    if let Some(ratio) = theme_contrast_ratio(foreground, background, canvas) {
        if ratio >= minimum {
            return foreground.to_string();
        }
    }
    let dark = "#111827";
    let light = "#f8fafc";
    let dark_ratio = theme_contrast_ratio(dark, background, canvas).unwrap_or(0.0);
    let light_ratio = theme_contrast_ratio(light, background, canvas).unwrap_or(0.0);
    if dark_ratio.max(light_ratio) < minimum {
        let black_ratio = theme_contrast_ratio("#000000", background, canvas).unwrap_or(0.0);
        let white_ratio = theme_contrast_ratio("#ffffff", background, canvas).unwrap_or(0.0);
        if black_ratio.max(white_ratio) > dark_ratio.max(light_ratio) {
            return if black_ratio >= white_ratio {
                "#000000".to_string()
            } else {
                "#ffffff".to_string()
            };
        }
    }
    if dark_ratio >= light_ratio {
        dark.to_string()
    } else {
        light.to_string()
    }
}

/// Solves all 10 primary/accent tokens from a cover or settings accent color.
///
/// Mirrors `createThemeAccentTokenOverrides` in `src/shared/theme.ts`:
/// when `adaptive` is true, blends 10% `#808080` and falls back to `#f59e0b` (dark) or
/// `#2563eb` (pureWhite) if contrast against `background` drops below `3.0`.
pub fn create_theme_accent_token_overrides(
    color: &str,
    tone: ThemeTone,
    background: &str,
    adaptive: bool,
) -> IndexMap<String, String> {
    let fallback = match tone {
        ThemeTone::Dark => "#f59e0b",
        ThemeTone::PureWhite => "#2563eb",
    };
    let source = parse_theme_rgb(color);
    let muted = match (adaptive, source) {
        (true, Some(src)) => {
            mix_theme_colors(src, ThemeRgbColor::new(128.0, 128.0, 128.0, 1.0), 0.1)
        }
        (_, Some(src)) => src,
        (_, None) => {
            parse_theme_rgb(fallback).unwrap_or(ThemeRgbColor::new(37.0, 99.0, 235.0, 1.0))
        }
    };
    let mut primary = theme_rgb_to_hex(muted);
    if adaptive
        && theme_contrast_ratio(&primary, background, tone.default_canvas()).unwrap_or(0.0) < 3.0
    {
        primary = fallback.to_string();
    }
    let base = parse_theme_rgb(&primary).unwrap_or(ThemeRgbColor::new(37.0, 99.0, 235.0, 1.0));
    let white = ThemeRgbColor::new(255.0, 255.0, 255.0, 1.0);
    let primary400 = theme_rgb_to_hex(mix_theme_colors(
        base,
        white,
        if tone == ThemeTone::Dark { 0.18 } else { 0.12 },
    ));
    let primary300 = theme_rgb_to_hex(mix_theme_colors(
        base,
        white,
        if tone == ThemeTone::Dark { 0.44 } else { 0.38 },
    ));
    let rgb = format!("{}, {}, {}", base.r as u8, base.g as u8, base.b as u8);
    let (glow_alpha, active_alpha, nav_alpha, nav_text) = match tone {
        ThemeTone::Dark => ("0.2", "0.16", "0.14", primary300.clone()),
        ThemeTone::PureWhite => ("0.14", "0.1", "0.08", primary.clone()),
    };

    let mut out = IndexMap::new();
    out.insert("color.primary.500".into(), primary.clone());
    out.insert("color.primary.400".into(), primary400);
    out.insert("color.primary.300".into(), primary300);
    out.insert("color.primary.rgb".into(), rgb.clone());
    out.insert(
        "material.glowMain".into(),
        format!("rgba({rgb}, {glow_alpha})"),
    );
    out.insert(
        "surface.active".into(),
        format!("rgba({rgb}, {active_alpha})"),
    );
    out.insert(
        "navigation.activeSurface".into(),
        format!("rgba({rgb}, {nav_alpha})"),
    );
    out.insert("navigation.activeText".into(), nav_text);
    out.insert("navigation.indicator".into(), primary.clone());
    out.insert("playback.accent".into(), primary);
    out
}

/// Core foreground/background pairs guarded by `appearance.contrastGuard` (`4.5:1` AA threshold).
pub const CONTRAST_GUARD_PAIRS: &[(&str, &str)] = &[
    ("color.neutral.900", "surface.app"),
    ("settings.text.primary", "surface.settings"),
    ("navigation.text", "navigation.surface"),
    ("typography.chromeText", "surface.app"),
];

/// Runs WCAG contrast auditing (and optional enforcement) across the guarded token pairs.
///
/// If `mode == ContrastGuardMode::Enforce`, mutates `resolved_tokens` in place so each guarded
/// foreground token satisfies at least `4.5:1` contrast against its surface.
pub fn evaluate_contrast_guard(
    mode: ContrastGuardMode,
    resolved_tokens: &mut IndexMap<String, String>,
) -> Vec<ContrastDiagnostic> {
    if mode == ContrastGuardMode::Off {
        return Vec::new();
    }
    let canvas = resolved_tokens
        .get("surface.app")
        .cloned()
        .unwrap_or_else(|| "#ffffff".to_string());
    let mut diagnostics = Vec::new();

    for &(fg_id, bg_id) in CONTRAST_GUARD_PAIRS {
        let Some(fg) = resolved_tokens.get(fg_id).cloned() else {
            continue;
        };
        let bg = resolved_tokens
            .get(bg_id)
            .cloned()
            .unwrap_or_else(|| canvas.clone());
        let Some(ratio) = theme_contrast_ratio(&fg, &bg, "#ffffff") else {
            continue;
        };
        if ratio < 4.5 {
            let corrected = if mode == ContrastGuardMode::Enforce {
                let fixed = ensure_theme_text_contrast(&fg, &bg, 4.5, "#ffffff");
                resolved_tokens.insert(fg_id.to_string(), fixed.clone());
                Some(fixed)
            } else {
                None
            };
            diagnostics.push(ContrastDiagnostic {
                foreground_token_id: fg_id.to_string(),
                background_token_id: bg_id.to_string(),
                ratio,
                minimum: 4.5,
                corrected_value: corrected,
            });
        }
    }

    diagnostics
}
