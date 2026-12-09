//! Original liquidGlassEnvironment.ts sampling and material contrast contract.
use indexmap::IndexMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    pub context: &'static str,
    pub luminance: f64,
    pub variables: IndexMap<String, String>,
}
fn luminance([r, g, b]: [f64; 3]) -> f64 {
    let channel = |v: f64| {
        let n = v / 255.;
        if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        }
    };
    channel(r) * 0.2126 + channel(g) * 0.7152 + channel(b) * 0.0722
}
fn variables(rgb: [f64; 3], lum: f64, variance: f64, fallback: bool) -> Environment {
    let busy = variance >= 0.034;
    let context = if busy {
        "busy"
    } else if lum >= 0.68 {
        "bright"
    } else if lum <= 0.32 {
        "dark"
    } else {
        "balanced"
    };
    let dark_labels = lum <= 0.52;
    let density = (0.3
        + (lum - 0.5).abs() * 0.28
        + if busy { 0.12 } else { 0. }
        + if fallback { 0.05 } else { 0. })
    .clamp(0.24, if fallback { 0.42 } else { 0.68 });
    let shadow = (0.1 + if dark_labels { 0.15_f64 } else { 0.05 } + if busy { 0.11 } else { 0. })
        .clamp(0.1, 0.36);
    let label = if dark_labels {
        "248 250 252"
    } else {
        "15 23 42"
    };
    let substrate = if dark_labels {
        [8., 10., 14.]
    } else {
        [250., 252., 255.]
    };
    let weight = if dark_labels { 0.2 } else { 0.22 };
    let [red, green, blue] = rgb;
    let [mr, mg, mb] =
        std::array::from_fn(|i| (rgb[i] * (1. - weight) + substrate[i] * weight).round());
    let alpha = format!("{density:.3}");
    let shadow = format!("{shadow:.3}");
    let rim = if dark_labels { "0.480" } else { "0.620" };
    let variables = [
        ("--te-lg-context-rgb", format!("{red}, {green}, {blue}")),
        ("--te-lg-context-surface-alpha", alpha.clone()),
        ("--te-lg-context-shadow-alpha", shadow.clone()),
        (
            "--te-lg-context-diffusion",
            if busy { "22px" } else { "16px" }.into(),
        ),
        ("--te-lg-context-rim-alpha", rim.into()),
        ("--te-lg-context-label-rgb", label.replace(' ', ", ")),
        (
            "--te-lg-context-surface",
            format!("rgb({red} {green} {blue} / {alpha})"),
        ),
        (
            "--te-lg-context-surface-solid",
            format!("rgb({red} {green} {blue})"),
        ),
        (
            "--te-lg-context-material",
            format!("rgb({mr} {mg} {mb} / {alpha})"),
        ),
        ("--te-lg-context-label", format!("rgb({label})")),
        ("--te-lg-context-shadow", format!("rgb(0 0 0 / {shadow})")),
        ("--te-lg-context-rim", format!("rgb(255 255 255 / {rim})")),
        ("--te-lg-context-luminance", format!("{lum:.3}")),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    Environment {
        context,
        luminance: lum,
        variables,
    }
}
pub fn fallback(dark: bool) -> Environment {
    if dark {
        variables([26., 32., 44.], 0.014, 0., true)
    } else {
        variables([241., 245., 249.], 0.907, 0., true)
    }
}
pub fn solid(color: &str, dark: bool) -> Environment {
    use twilight_theme::native_style::Color;
    let Some(Color::Rgba([r, g, b, _])) = Color::parse(color) else {
        return fallback(dark);
    };
    let rgb = [r, g, b].map(f64::from);
    variables(rgb, luminance(rgb), 0., true)
}
pub fn pixels(bytes: &[u8], dark: bool) -> Environment {
    let (mut weight, mut rgb, mut lum) = (0., [0.; 3], 0.);
    for pixel in bytes.chunks_exact(4).filter(|p| p[3] >= 128) {
        let a = pixel[3] as f64 / 255.;
        let c = [pixel[0], pixel[1], pixel[2]].map(f64::from);
        weight += a;
        for i in 0..3 {
            rgb[i] += c[i] * a
        }
        lum += luminance(c) * a;
    }
    if weight == 0. {
        return fallback(dark);
    }
    let mean = lum / weight;
    let variance = bytes
        .chunks_exact(4)
        .filter(|p| p[3] >= 128)
        .map(|p| {
            let d = luminance([p[0], p[1], p[2]].map(f64::from)) - mean;
            d * d * p[3] as f64 / 255.
        })
        .sum::<f64>()
        / weight;
    variables(rgb.map(|n| (n / weight).round()), mean, variance, false)
}
/// The original renderer draws the decoded wallpaper into a 48x48 canvas before
/// alpha-weighted analysis. Sample only the page backdrop, never a cover card.
pub fn bitmap(bitmap: &twilight_gpu_fx::WallpaperImageBitmap, dark: bool) -> Environment {
    let Some(source) = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(
        bitmap.width,
        bitmap.height,
        bitmap.rgba_pixels.as_ref(),
    ) else {
        return fallback(dark);
    };
    let sample = image::imageops::resize(&source, 48, 48, image::imageops::FilterType::Triangle);
    pixels(sample.as_raw(), dark)
}
pub fn adaptive_dark(luminance: f64, dark: bool) -> bool {
    dark || (luminance.is_finite() && luminance >= 0.62)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn liquid_environment_keeps_original_contrast_and_alpha_bounds() {
        let bright = pixels(&[250, 248, 244, 255], false);
        let dark = pixels(&[12, 18, 28, 255], false);
        assert_eq!(bright.context, "bright");
        assert_eq!(bright.variables["--te-lg-context-label-rgb"], "15, 23, 42");
        assert_eq!(dark.context, "dark");
        assert_eq!(dark.variables["--te-lg-context-label-rgb"], "248, 250, 252");
        assert_eq!(pixels(&[255, 255, 255, 0], true), fallback(true));
        let busy = pixels(&[0, 0, 0, 255, 255, 255, 255, 255], false);
        assert_eq!(busy.context, "busy");
        assert_eq!(busy.variables["--te-lg-context-diffusion"], "22px");
        assert_eq!(busy.variables["--te-lg-context-surface-alpha"], "0.420");
        assert_eq!(
            solid("#ffffff", false).variables["--te-lg-context-material"],
            "rgb(254 254 255 / 0.420)"
        );
        assert!(adaptive_dark(0.62, false));
        assert!(!adaptive_dark(f64::NAN, false));
        assert!(adaptive_dark(0.1, true));
    }
    #[test]
    fn liquid_environment_uses_alpha_weights_and_ignores_invisible_pixels() {
        let mixed = pixels(&[255, 255, 255, 255, 0, 0, 0, 128, 255, 0, 0, 127], false);
        assert_eq!(mixed.variables["--te-lg-context-rgb"], "170, 170, 170");
        assert!((mixed.luminance - 255. / 383.).abs() < 1e-12);
        assert_eq!(solid("linear-gradient(#fff,#000)", true), fallback(true));
    }
}
