//! CSS Images 4 interpolation prelude. Lightning CSS already implements Color 4
//! conversions/missing components/hue fixup/premultiplication for color-mix,
//! but this parser release does not consume that prelude in gradient functions.
use super::background::split_list;
use lightningcss::{
    properties::{
        Property,
        custom::{Token, TokenOrValue as V},
    },
    stylesheet::PrinterOptions,
    traits::Parse,
    values::color::*,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Space {
    Srgb,
    Linear,
    P3,
    A98,
    ProPhoto,
    Rec2020,
    Lab,
    Oklab,
    Xyz50,
    Xyz65,
    Hsl,
    Hwb,
    Lch,
    Oklch,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hue {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GradientInterpolation {
    pub space: Space,
    pub hue: Hue,
}
impl GradientInterpolation {
    fn method(name: &str, route: Option<&str>) -> Option<Self> {
        use Space::*;
        let space = match name {
            "srgb" => Srgb,
            "srgb-linear" => Linear,
            "display-p3" => P3,
            "a98-rgb" => A98,
            "prophoto-rgb" => ProPhoto,
            "rec2020" => Rec2020,
            "lab" => Lab,
            "oklab" => Oklab,
            "xyz" | "xyz-d65" => Xyz65,
            "xyz-d50" => Xyz50,
            "hsl" => Hsl,
            "hwb" => Hwb,
            "lch" => Lch,
            "oklch" => Oklch,
            _ => return None,
        };
        if route.is_some() && !matches!(space, Hsl | Hwb | Lch | Oklch) {
            return None;
        }
        Some(Self {
            space,
            hue: match route.unwrap_or("shorter") {
                "shorter" => Hue::Shorter,
                "longer" => Hue::Longer,
                "increasing" => Hue::Increasing,
                "decreasing" => Hue::Decreasing,
                _ => return None,
            },
        })
    }
    /// A small segment LUT built once per raster asset. Input definitions are
    /// kept in their original color space, including missing hue/alpha.
    pub fn tables(self, colors: &[String], current: [u8; 4]) -> Option<Vec<Vec<[u8; 4]>>> {
        let current = CssColor::parse_string(&format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            current[0], current[1], current[2], current[3]
        ))
        .ok()?;
        let stops = colors
            .iter()
            .map(|s| {
                let c = CssColor::parse_string(s).ok()?;
                Some(if c == CssColor::CurrentColor {
                    current.clone()
                } else {
                    c
                })
            })
            .collect::<Option<Vec<_>>>()?;
        // Avoid hundreds of conversions per near-coincident stop in a dense
        // author gradient. Small, usual palettes keep the full 9-bit curve.
        let intervals = (8192 / stops.len().saturating_sub(1).max(1)).clamp(1, 512);
        stops
            .windows(2)
            .map(|cs| {
                (0..=intervals)
                    .map(|i| self.mix(&cs[0], &cs[1], i as f32 / intervals as f32))
                    .collect()
            })
            .collect()
    }
    fn mix(self, a: &CssColor, b: &CssColor, t: f32) -> Option<[u8; 4]> {
        use HueInterpolationMethod as H;
        let h = match self.hue {
            Hue::Shorter => H::Shorter,
            Hue::Longer => H::Longer,
            Hue::Increasing => H::Increasing,
            Hue::Decreasing => H::Decreasing,
        };
        macro_rules! mix {
            ($t:ty) => {
                a.interpolate::<$t>(1. - t, b, t, h)
            };
        }
        // Lightning provides these conversions but has not implemented its
        // Interpolate trait for the wide RGB structs. Their channels use the
        // same rectangular premultiplication as SRGB; reuse that implementation
        // without converting these coordinates into another color space.
        macro_rules! wide {
            ($ty:ident) => {{
                let a = $ty::try_from(a).ok()?;
                let b = $ty::try_from(b).ok()?;
                let mut a = SRGB {
                    r: a.r,
                    g: a.g,
                    b: a.b,
                    alpha: a.alpha,
                };
                let mut b = SRGB {
                    r: b.r,
                    g: b.g,
                    b: b.b,
                    alpha: b.alpha,
                };
                a.fill_missing_components(&b);
                b.fill_missing_components(&a);
                a.premultiply();
                b.premultiply();
                let mut c = Interpolate::interpolate(&a, 1. - t, &b, t);
                c.unpremultiply(1.);
                Ok(CssColor::from($ty {
                    r: c.r,
                    g: c.g,
                    b: c.b,
                    alpha: c.alpha,
                }))
            }};
        }
        let c = match self.space {
            Space::Srgb => mix!(SRGB),
            Space::Linear => mix!(SRGBLinear),
            Space::P3 => wide!(P3),
            Space::A98 => wide!(A98),
            Space::ProPhoto => wide!(ProPhoto),
            Space::Rec2020 => wide!(Rec2020),
            Space::Lab => mix!(LAB),
            Space::Oklab => mix!(OKLAB),
            Space::Xyz50 => mix!(XYZd50),
            Space::Xyz65 => mix!(XYZd65),
            Space::Hsl => mix!(HSL),
            Space::Hwb => mix!(HWB),
            Space::Lch => mix!(LCH),
            Space::Oklch => mix!(OKLCH),
        }
        .ok()?;
        // Float matrix round-trips can put an sRGB boundary a few millionths
        // outside its gamut. Lightning then chroma-maps pure blue to #002cea.
        // Clip that conversion noise before its gamut mapper; genuinely wide
        // colors keep the existing mapping, after interpolation has completed.
        let rgb = SRGB::try_from(&c).ok()?;
        if [rgb.r, rgb.g, rgb.b]
            .iter()
            .all(|v| (-0.00001..=1.00001).contains(v))
        {
            return Some(
                [rgb.r, rgb.g, rgb.b, rgb.alpha]
                    .map(|v| (v.clamp(0., 1.) * 255.).round() as u8),
            );
        }
        match c.to_rgb().ok()? {
            CssColor::RGBA(c) => Some([c.red, c.green, c.blue, c.alpha]),
            _ => None,
        }
    }
}
pub(super) struct Explicit {
    pub clean: String,
    pub layers: Vec<Option<(GradientInterpolation, String)>>,
}
impl Explicit {
    pub fn restore(&self, images: &str) -> Option<String> {
        let plain = split_list(images);
        if plain.len() != self.layers.len() {
            return None;
        }
        Some(
            plain
                .into_iter()
                .zip(&self.layers)
                .map(|(p, k)| k.as_ref().map(|(_, s)| s.as_str()).unwrap_or(p))
                .collect::<Vec<_>>()
                .join(", "),
        )
    }
}
pub(super) fn explicit(p: &Property<'_>) -> Option<Explicit> {
    let Property::Unparsed(src) = p else {
        return None;
    };
    if !matches!(src.property_id.name(), "background" | "background-image") {
        return None;
    }
    let mut out = src.clone();
    let mut layers = vec![None];
    let mut changed = false;
    for t in &mut out.value.0 {
        if matches!(t, V::Token(Token::Comma)) {
            layers.push(None);
            continue;
        }
        let V::Function(f) = t else { continue };
        if !matches!(
            f.name.0.to_ascii_lowercase().as_str(),
            "linear-gradient"
                | "repeating-linear-gradient"
                | "radial-gradient"
                | "repeating-radial-gradient"
                | "conic-gradient"
                | "repeating-conic-gradient"
        ) {
            continue;
        }
        let orig = f.clone();
        let end = f
            .arguments
            .0
            .iter()
            .position(|v| matches!(v, V::Token(Token::Comma)))?;
        let tokens = f.arguments.0[..end]
            .iter()
            .enumerate()
            .filter(|(_, v)| !matches!(v, V::Token(Token::WhiteSpace(_) | Token::Comment(_))))
            .collect::<Vec<_>>();
        let word = |i: usize| {
            tokens.get(i).and_then(|(_, v)| match v {
                V::Token(Token::Ident(id)) => Some(id.to_ascii_lowercase()),
                _ => None,
            })
        };
        let Some(i) = (0..tokens.len()).find(|i| word(*i).as_deref() == Some("in")) else {
            continue;
        };
        let space = word(i + 1)?;
        let mut after = i + 2;
        let route = if word(after + 1).as_deref() == Some("hue") {
            let s = word(after)?;
            after += 2;
            Some(s)
        } else {
            None
        };
        if i != 0 && after != tokens.len() {
            return None;
        }
        if tokens
            .iter()
            .enumerate()
            .skip(i + 1)
            .any(|(n, _)| word(n).as_deref() == Some("in"))
        {
            return None;
        }
        // If a prelude survives, its first component belongs to the geometry.
        // Without this check, removing "in srgb" would turn an invalid
        // "in srgb red,blue" (missing comma) into an apparently valid stop list.
        if i > 0 || after < tokens.len() {
            let first = tokens[if i == 0 { after } else { 0 }].1;
            let mut token = src.clone();
            token.value.0 = vec![first.clone()];
            let ink = Property::Unparsed(token)
                .value_to_css_string(PrinterOptions::default())
                .ok()?;
            if CssColor::parse_string(&ink).is_ok() {
                return None;
            }
        }
        let method = GradientInterpolation::method(&space, route.as_deref())?;
        let mut original = src.clone();
        original.value.0 = vec![V::Function(orig)];
        let text = Property::Unparsed(original)
            .value_to_css_string(PrinterOptions::default())
            .ok()?;
        let layer = layers.last_mut()?;
        if layer.is_some() {
            return None;
        }
        *layer = Some((method, text));
        changed = true;
        if i == 0 && after == tokens.len() {
            f.arguments.0.drain(..=end);
        } else {
            let a = tokens[i].0;
            let z = tokens[after - 1].0;
            f.arguments.0.drain(a..=z);
        }
    }
    if !changed {
        return None;
    }
    let clean = Property::Unparsed(out)
        .value_to_css_string(PrinterOptions::default())
        .ok()?;
    Some(Explicit { clean, layers })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn perceptual_endpoints_keep_srgb_boundary_colors() {
        let method = GradientInterpolation::method("oklab", None).unwrap();
        for (blue, expected) in [
            ("blue", [0, 0, 255, 255]),
            ("color(srgb 0 0 1 / .4)", [0, 0, 255, 102]),
            ("currentColor", [0, 0, 255, 153]),
        ] {
            let tables = method
                .tables(
                    &["color(srgb 1 0 0)".into(), blue.into(), "magenta".into()],
                    [0, 0, 255, 153],
                )
                .unwrap();
            assert_eq!(*tables[0].last().unwrap(), expected, "{blue}");
            assert_eq!(tables[1][0], expected, "{blue}");
            assert_eq!(*tables[1].last().unwrap(), [255, 0, 255, 255]);
        }
    }
    #[test]
    fn explicit_gradient_interpolation_midpoints_and_alpha() {
        for (space, route, want) in [
            ("srgb", None, [128, 0, 128]),
            ("srgb-linear", None, [188, 0, 188]),
            ("hsl", Some("shorter"), [255, 0, 255]),
            ("hsl", Some("longer"), [0, 255, 0]),
        ] {
            let tables = GradientInterpolation::method(space, route)
                .unwrap()
                .tables(&["currentColor".into(), "blue".into()], [255, 0, 0, 255])
                .unwrap();
            let v = tables[0][256];
            assert!(
                (0..3).all(|i| v[i].abs_diff(want[i]) <= 1),
                "{space} {route:?}: {v:?}"
            );
        }
        for space in [
            "srgb",
            "srgb-linear",
            "display-p3",
            "a98-rgb",
            "prophoto-rgb",
            "rec2020",
            "lab",
            "oklab",
            "xyz",
            "xyz-d50",
            "hsl",
            "hwb",
            "lch",
            "oklch",
        ] {
            let t = GradientInterpolation::method(space, None)
                .unwrap()
                .tables(&["#039c".into(), "#326".into()], [0; 4])
                .unwrap();
            assert_eq!(t[0].len(), 513);
            assert!(t[0][256][3].abs_diff(230) <= 1, "{space}");
        }
    }
    #[test]
    fn explicit_gradient_shorthand_preserves_layers_geometry_and_stop_positions() {
        use crate::native_style::{
            BackgroundImage as Image, BackgroundSize, Color, Length, StylePatch,
        };
        let p=StylePatch::background("url('twilight.test/x,in.png'), repeating-linear-gradient(in hsl longer hue to right, currentColor 0 10px, #248 30px) left / 32px 16px repeat-x #132435").unwrap();
        let l = p.background_layers.as_ref().unwrap();
        assert_eq!(l.len(), 2);
        assert!(matches!(&l[0].image,Image::Url(url) if url.ends_with("x,in.png")));
        let Image::Interpolated {
            shape,
            method,
            colors,
            repeating,
            ..
        } = &l[1].image
        else {
            panic!("missing repeating layer: {:?}", l[1]);
        };
        assert!(*repeating && matches!(**shape, Image::Linear { .. }));
        assert_eq!(method.hue, Hue::Longer);
        assert_eq!(colors.len(), 3);
        assert_eq!(
            l[1].size,
            BackgroundSize::Explicit([Length::Px(32.), Length::Px(16.)])
        );
        assert_eq!(p.background, Color::parse("#132435"));
    }
    #[test]
    fn explicit_gradient_hints_keep_positions_and_double_stops() {
        use crate::native_style::{BackgroundImage as Image, Length, StylePatch};
        for (css, count, hint, repeated) in [
            (
                "linear-gradient(red 0 10%, 20%, blue)",
                3,
                (1, Length::Percent(20.)),
                false,
            ),
            (
                "repeating-radial-gradient(in display-p3, red, 12px, blue 40px)",
                2,
                (0, Length::Px(12.)),
                true,
            ),
            (
                "conic-gradient(in rec2020,red 0deg,30deg,blue 90deg)",
                2,
                (0, Length::Percent(30. / 3.6)),
                false,
            ),
        ] {
            let p = StylePatch::background(css).unwrap();
            let Image::Interpolated {
                colors,
                hints,
                repeating,
                ..
            } = &p.background_layers.as_ref().unwrap()[0].image
            else {
                panic!("{css}: {p:?}")
            };
            assert_eq!(colors.len(), count);
            assert_eq!(hints[hint.0], Some(hint.1));
            assert_eq!(*repeating, repeated);
        }
    }
}
