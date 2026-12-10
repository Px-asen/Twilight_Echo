//! Typed background layers after the normal declaration cascade and var() resolution.
use super::properties::{Color, Length};
use indexmap::IndexMap;
use lightningcss::{
    properties::background::BackgroundSize as CssSize,
    stylesheet::PrinterOptions,
    traits::{Parse, ToCss},
    values::{
        gradient::{
            Circle, Ellipse, EndingShape, Gradient, GradientItem, LineDirection, ShapeExtent,
        },
        image::Image,
        position::PositionComponent,
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackgroundSize {
    Cover,
    Contain,
    Explicit([Length; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundRepeat {
    Repeat,
    NoRepeat,
    Space,
    Round,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundAttachment {
    Scroll,
    Fixed,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientDirection {
    Degrees(f32),
    Corner { right: bool, bottom: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub color: Color,
    pub position: Option<Length>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AngularStop {
    pub color: Color,
    /// Fractions of a turn, with negative and >1 positions retained for CSS fixup/repetition.
    pub turns: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialExtent {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialSize {
    Extent(RadialExtent),
    Explicit([Length; 2]),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientPosition {
    pub value: Length,
    pub from_end: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BackgroundImage {
    None,
    Url(String),
    Linear {
        direction: GradientDirection,
        stops: Vec<GradientStop>,
    },
    Conic {
        from_turns: f32,
        center: [GradientPosition; 2],
        stops: Vec<AngularStop>,
        repeating: bool,
        perceptual: bool,
    },
    Radial {
        circle: bool,
        size: RadialSize,
        center: [GradientPosition; 2],
        stops: Vec<GradientStop>,
        repeating: bool,
    },
    Interpolated {
        shape: Box<BackgroundImage>,
        method: super::GradientInterpolation,
        colors: Vec<String>,
        /// One optional midpoint between consecutive colors. Angular hints are
        /// stored as percentages of a turn; other shapes retain CSS lengths.
        hints: Vec<Option<Length>>,
        repeating: bool,
    },
    Unsupported(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct BackgroundLayer {
    pub image: BackgroundImage,
    pub size: BackgroundSize,
    pub position: [Length; 2],
    pub repeat: [BackgroundRepeat; 2],
    pub attachment: BackgroundAttachment,
}

/// CSS lists repeat independently to the number of image layers. In particular,
/// a comma inside an image URL or color function never introduces another layer.
pub(super) fn split_list(value: &str) -> Vec<&str> {
    let mut depth = 0;
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    let mut result = Vec::new();
    for (i, c) in value.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                result.push(value[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    result.push(value[start..].trim());
    result
}

fn serialize(value: &impl ToCss) -> String {
    value
        .to_css_string(PrinterOptions::default())
        .unwrap_or_default()
}

/// Chromium accepts unitless zero on angular stops (also used by LocalDashboard).
/// Lightning currently only accepts it after 'from'. Normalize zero tokens in
/// stop positions, never the origin, color arguments, URLs, or unitful values.
pub(super) fn angular_zeros(p: &lightningcss::properties::Property<'_>) -> Option<String> {
    use lightningcss::{
        properties::{
            Property,
            custom::{Token, TokenOrValue as V},
        },
        values::angle::Angle,
    };
    let Property::Unparsed(source) = p else {
        return None;
    };
    if !matches!(source.property_id.name(), "background" | "background-image") {
        return None;
    }
    let mut out = source.clone();
    let mut changed = false;
    for item in &mut out.value.0 {
        let V::Function(f) = item else { continue };
        if !f.name.0.eq_ignore_ascii_case("conic-gradient")
            && !f.name.0.eq_ignore_ascii_case("repeating-conic-gradient")
        {
            continue;
        }
        for part in f
            .arguments
            .0
            .split_mut(|v| matches!(v, V::Token(Token::Comma)))
        {
            let mut tokens = part
                .iter_mut()
                .filter(|v| !matches!(v, V::Token(Token::WhiteSpace(_) | Token::Comment(_))));
            let Some(first) = tokens.next() else { continue };
            if matches!(first,V::Token(Token::Ident(id)) if ["from","at","in"].iter().any(|s|id.eq_ignore_ascii_case(s)))
            {
                continue;
            }
            for t in tokens {
                if matches!(t,V::Token(Token::Number {value,..}) if *value==0.) {
                    *t = V::Angle(Angle::Deg(0.));
                    changed = true;
                }
            }
        }
    }
    changed
        .then(|| {
            Property::Unparsed(out)
                .value_to_css_string(PrinterOptions::default())
                .ok()
        })
        .flatten()
}

fn image(value: &str) -> Option<BackgroundImage> {
    use lightningcss::properties::{Property, PropertyId};
    if let Ok(typed) = Image::parse_string(value) {
        if let Image::Gradient(g) = &typed {
            use lightningcss::values::color::CssColor;
            let native_interpolation = match &**g {
                Gradient::Linear(g) | Gradient::RepeatingLinear(g) => {
                    g.items.iter().any(|i| match i {
                        GradientItem::Hint(_) => true,
                        GradientItem::ColorStop(stop) => !matches!(stop.color, CssColor::RGBA(_) | CssColor::CurrentColor),
                    })
                }
                Gradient::Radial(g) | Gradient::RepeatingRadial(g) => {
                    g.items.iter().any(|i| match i {
                        GradientItem::Hint(_) => true,
                        GradientItem::ColorStop(stop) => !matches!(stop.color, CssColor::RGBA(_) | CssColor::CurrentColor),
                    })
                }
                Gradient::Conic(g) | Gradient::RepeatingConic(g) => {
                    g.items.iter().any(|i| matches!(i, GradientItem::Hint(_)))
                }
                _ => false,
            };
            // A repeat is independent of a midpoint/interpolation prelude. A
            // modern stop also selects Oklab before its original color space is
            // converted to the native RGBA shape used for geometry.
            if native_interpolation || matches!(&**g, Gradient::RepeatingLinear(_)) {
                return interpolated((**g).clone(), value, None);
            }
        }
        return typed_image(typed, value);
    }
    let p = Property::parse_string(
        PropertyId::from("background-image"),
        value,
        Default::default(),
    )
    .ok()?;
    let x = super::gradient_interpolation::explicit(&p)?;
    let (method, _) = x.layers.first()?.as_ref()?;
    let normalized = Property::parse_string(
        PropertyId::from("background-image"),
        &x.clean,
        Default::default(),
    )
    .ok()
    .and_then(|p| angular_zeros(&p));
    let Image::Gradient(g) = Image::parse_string(normalized.as_deref().unwrap_or(&x.clean)).ok()?
    else {
        return None;
    };
    interpolated(*g, value, Some(*method))
}

fn interpolated(
    mut g: Gradient,
    value: &str,
    method: Option<super::GradientInterpolation>,
) -> Option<BackgroundImage> {
    use lightningcss::values::{color::CssColor, percentage::DimensionPercentage as D};
    let repeating = matches!(
        g,
        Gradient::RepeatingLinear(_) | Gradient::RepeatingRadial(_) | Gradient::RepeatingConic(_)
    );
    // CSS writes the repeat on the function name; positions and color stops
    // of that function have the same grammar as the non-repeating shape.
    fn extract<D: ToCss>(
        items: &mut Vec<GradientItem<D>>,
        position: impl Fn(&D) -> Option<Length>,
    ) -> Option<(Vec<String>, Vec<Option<Length>>, bool)> {
        let mut colors = Vec::new();
        let mut hints = Vec::new();
        let mut modern = false;
        for item in items.iter() {
            match item {
                GradientItem::ColorStop(c) => {
                    modern |= !matches!(c.color, CssColor::RGBA(_) | CssColor::CurrentColor);
                    colors.push(serialize(&c.color));
                    hints.push(None);
                }
                GradientItem::Hint(h) => {
                    let last = hints.last_mut()?;
                    if last.is_some() {
                        return None;
                    }
                    *last = Some(position(h)?);
                }
            }
        }
        // A midpoint must have a color on both sides, including parsers that
        // accept a trailing hint syntactically.
        if colors.len() < 2 || hints.pop()?.is_some() {
            return None;
        }
        items.retain(|i| matches!(i, GradientItem::ColorStop(_)));
        Some((colors, hints, modern))
    }
    let length = |p: &_| Length::parse(&serialize(p));
    let (colors, hints, modern) = match &mut g {
        Gradient::Linear(g) | Gradient::RepeatingLinear(g) => extract(&mut g.items, length)?,
        Gradient::Radial(g) | Gradient::RepeatingRadial(g) => extract(&mut g.items, length)?,
        Gradient::Conic(g) | Gradient::RepeatingConic(g) => extract(&mut g.items, |p| match p {
            D::Dimension(a) => Some(Length::Percent(a.to_degrees() / 3.6)),
            D::Percentage(p) => Some(Length::Percent(p.0 * 100.)),
            D::Calc(_) => None,
        })?,
        _ => return None,
    };
    let shape = match g {
        Gradient::RepeatingLinear(g) => Gradient::Linear(g),
        other => other,
    };
    let shape = typed_image(Image::Gradient(Box::new(shape)), value)?;
    Some(BackgroundImage::Interpolated {
        shape: Box::new(shape),
        method: method.unwrap_or(super::GradientInterpolation {
            space: if modern {
                super::GradientColorSpace::Oklab
            } else {
                super::GradientColorSpace::Srgb
            },
            hue: super::GradientHue::Shorter,
        }),
        colors,
        hints,
        repeating,
    })
}

fn typed_image(typed: Image<'_>, value: &str) -> Option<BackgroundImage> {
    Some(match typed {
        Image::None => BackgroundImage::None,
        Image::Url(url) => BackgroundImage::Url(url.url.to_string()),
        Image::Gradient(gradient) => {
            let repeating = matches!(
                &*gradient,
                Gradient::RepeatingRadial(_) | Gradient::RepeatingConic(_)
            );
            match *gradient {
                Gradient::Conic(g) | Gradient::RepeatingConic(g) => {
                    use lightningcss::values::{
                        color::CssColor, percentage::DimensionPercentage as D,
                    };
                    let mut stops = Vec::with_capacity(g.items.len());
                    let mut perceptual = false;
                    for item in g.items {
                        let GradientItem::ColorStop(s) = item else {
                            return None;
                        };
                        perceptual |=
                            !matches!(s.color, CssColor::RGBA(_) | CssColor::CurrentColor);
                        stops.push(AngularStop {
                            color: Color::parse(&serialize(&s.color))?,
                            turns: match s.position {
                                Some(D::Dimension(a)) => Some(a.to_degrees() / 360.),
                                Some(D::Percentage(p)) => Some(p.0),
                                Some(D::Calc(_)) => return None,
                                None => None,
                            },
                        });
                    }
                    BackgroundImage::Conic {
                        from_turns: g.angle.to_degrees() / 360.,
                        center: [
                            gradient_position(&g.position.x)?,
                            gradient_position(&g.position.y)?,
                        ],
                        stops,
                        repeating,
                        perceptual,
                    }
                }
                Gradient::Linear(gradient) => {
                    let direction = match gradient.direction {
                        LineDirection::Angle(angle) => {
                            GradientDirection::Degrees(angle.to_degrees())
                        }
                        LineDirection::Horizontal(side) => {
                            GradientDirection::Degrees(if serialize(&side) == "right" {
                                90.
                            } else {
                                270.
                            })
                        }
                        LineDirection::Vertical(side) => {
                            GradientDirection::Degrees(if serialize(&side) == "bottom" {
                                180.
                            } else {
                                0.
                            })
                        }
                        LineDirection::Corner {
                            horizontal,
                            vertical,
                        } => GradientDirection::Corner {
                            right: serialize(&horizontal) == "right",
                            bottom: serialize(&vertical) == "bottom",
                        },
                    };
                    let mut stops = Vec::new();
                    for item in gradient.items {
                        let GradientItem::ColorStop(stop) = item else {
                            return None;
                        };
                        let color = Color::parse(&serialize(&stop.color))?;
                        let position = match stop.position {
                            Some(value) => Some(Length::parse(&serialize(&value))?),
                            None => None,
                        };
                        stops.push(GradientStop { color, position });
                    }
                    BackgroundImage::Linear { direction, stops }
                }
                Gradient::Radial(gradient) | Gradient::RepeatingRadial(gradient) => {
                    let extent = |extent| {
                        RadialSize::Extent(match extent {
                            ShapeExtent::ClosestSide => RadialExtent::ClosestSide,
                            ShapeExtent::FarthestSide => RadialExtent::FarthestSide,
                            ShapeExtent::ClosestCorner => RadialExtent::ClosestCorner,
                            ShapeExtent::FarthestCorner => RadialExtent::FarthestCorner,
                        })
                    };
                    let (circle, size) = match gradient.shape {
                        EndingShape::Circle(Circle::Extent(value)) => (true, extent(value)),
                        EndingShape::Ellipse(Ellipse::Extent(value)) => (false, extent(value)),
                        EndingShape::Circle(Circle::Radius(value)) => {
                            let r = Length::parse(&serialize(&value))?;
                            (true, RadialSize::Explicit([r, r]))
                        }
                        EndingShape::Ellipse(Ellipse::Size { x, y }) => (
                            false,
                            RadialSize::Explicit([
                                Length::parse(&serialize(&x))?,
                                Length::parse(&serialize(&y))?,
                            ]),
                        ),
                    };
                    let center = [
                        gradient_position(&gradient.position.x)?,
                        gradient_position(&gradient.position.y)?,
                    ];
                    let mut stops = Vec::new();
                    for item in gradient.items {
                        let GradientItem::ColorStop(stop) = item else {
                            return None;
                        };
                        stops.push(GradientStop {
                            color: Color::parse(&serialize(&stop.color))?,
                            position: match stop.position {
                                Some(value) => Some(Length::parse(&serialize(&value))?),
                                None => None,
                            },
                        });
                    }
                    BackgroundImage::Radial {
                        circle,
                        size,
                        center,
                        stops,
                        repeating,
                    }
                }
                _ => BackgroundImage::Unsupported(value.into()),
            }
        }
        _ => BackgroundImage::Unsupported(value.into()),
    })
}

fn gradient_position<S: ToCss>(value: &PositionComponent<S>) -> Option<GradientPosition> {
    Some(match value {
        PositionComponent::Center => GradientPosition {
            value: Length::Percent(50.),
            from_end: false,
        },
        PositionComponent::Length(value) => GradientPosition {
            value: Length::parse(&serialize(value))?,
            from_end: false,
        },
        PositionComponent::Side { side, offset } => GradientPosition {
            value: match offset {
                Some(value) => Length::parse(&serialize(value))?,
                None => Length::Px(0.),
            },
            from_end: matches!(serialize(side).as_str(), "right" | "bottom"),
        },
    })
}

fn size(value: &str) -> Option<BackgroundSize> {
    Some(match CssSize::parse_string(value).ok()? {
        CssSize::Cover => BackgroundSize::Cover,
        CssSize::Contain => BackgroundSize::Contain,
        CssSize::Explicit { width, height } => BackgroundSize::Explicit([
            Length::parse(&serialize(&width))?,
            Length::parse(&serialize(&height))?,
        ]),
    })
}

pub(super) fn position(value: &str) -> Option<Length> {
    match value {
        "left" | "top" => Some(Length::Percent(0.)),
        "center" => Some(Length::Percent(50.)),
        "right" | "bottom" => Some(Length::Percent(100.)),
        _ => Length::parse(value),
    }
}

fn repeat(value: &str) -> Option<[BackgroundRepeat; 2]> {
    use BackgroundRepeat::*;
    if value == "repeat-x" {
        return Some([Repeat, NoRepeat]);
    }
    if value == "repeat-y" {
        return Some([NoRepeat, Repeat]);
    }
    let items = value
        .split_whitespace()
        .map(|v| match v {
            "repeat" => Some(Repeat),
            "no-repeat" => Some(NoRepeat),
            "space" => Some(Space),
            "round" => Some(Round),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    match items.as_slice() {
        [x] => Some([*x, *x]),
        [x, y] => Some([*x, *y]),
        _ => None,
    }
}

pub(super) fn layers(
    values: &IndexMap<String, String>,
    unsupported: &mut Vec<(String, String)>,
) -> Option<Vec<BackgroundLayer>> {
    let raw = values.get("background-image")?;
    let mut result = split_list(raw)
        .iter()
        .map(|raw| BackgroundLayer {
            image: image(raw).unwrap_or_else(|| BackgroundImage::Unsupported((*raw).into())),
            size: BackgroundSize::Explicit([Length::Auto; 2]),
            position: [Length::Percent(0.); 2],
            repeat: [BackgroundRepeat::Repeat; 2],
            attachment: BackgroundAttachment::Scroll,
        })
        .collect::<Vec<_>>();
    apply_geometry(&mut result, values, unsupported);
    Some(result)
}

/// Reuse an explicitly supplied native image while applying independently
/// authored geometry longhands. Missing declarations retain the native values.
pub(super) fn apply_geometry(
    layers: &mut [BackgroundLayer],
    values: &IndexMap<String, String>,
    unsupported: &mut Vec<(String, String)>,
) {
    for (name, value) in values {
        if !matches!(
            name.as_str(),
            "background-size"
                | "background-position-x"
                | "background-position-y"
                | "background-repeat"
                | "background-attachment"
        ) {
            continue;
        }
        let list = split_list(value);
        for (i, layer) in layers.iter_mut().enumerate() {
            let raw = list[i % list.len()];
            let valid = match name.as_str() {
                "background-size" => size(raw).map(|v| layer.size = v),
                "background-position-x" => position(raw).map(|v| layer.position[0] = v),
                "background-position-y" => position(raw).map(|v| layer.position[1] = v),
                "background-repeat" => repeat(raw).map(|v| layer.repeat = v),
                _ => match raw {
                    "scroll" => Some(layer.attachment = BackgroundAttachment::Scroll),
                    "fixed" => Some(layer.attachment = BackgroundAttachment::Fixed),
                    "local" => Some(layer.attachment = BackgroundAttachment::Local),
                    _ => None,
                },
            };
            if valid.is_none() {
                unsupported.push((name.clone(), raw.into()));
            }
        }
    }
}

#[cfg(test)]
mod conic_tests {
    use super::*;
    #[test]
    fn angles_centers_double_stops_and_transition_hints() {
        let a=image("repeating-conic-gradient(from 100grad at right 10px bottom 25%, currentColor -90deg 0deg, transparent 0deg 25%)").unwrap();
        let BackgroundImage::Conic {
            from_turns,
            center,
            stops,
            repeating,
            perceptual,
        } = a
        else {
            panic!("conic not mapped")
        };
        assert!(repeating && !perceptual);
        assert_eq!(from_turns, 0.25);
        assert_eq!(center.map(|p| p.from_end), [true, true]);
        assert_eq!(
            center.map(|p| p.value),
            [Length::Px(10.), Length::Percent(25.)]
        );
        assert_eq!(
            stops.iter().map(|s| s.turns).collect::<Vec<_>>(),
            [Some(-0.25), Some(0.), Some(0.), Some(0.25)]
        );
        assert_eq!(stops[0].color, Color::Current);
        assert!(matches!(image("conic-gradient(red 0deg, 20deg, blue 90deg)"), Some(BackgroundImage::Interpolated { hints, .. }) if hints == [Some(Length::Percent(20. / 3.6))]));
    }
    #[test]
    fn conic_unitless_zero_in_author_backgrounds_only_in_stop_positions() {
        use crate::native_style::StylePatch;
        let p=StylePatch::background("radial-gradient(circle,white 0 9%,transparent 10%),conic-gradient(from 40deg, red 0 50%, blue 50% 100%)").unwrap();
        assert!(
            matches!(p.background_layers.as_deref(), Some([_,BackgroundLayer{image:BackgroundImage::Conic{stops,..},..}]) if stops[0].turns==Some(0.) && stops.len()==4)
        );
        assert!(StylePatch::background("conic-gradient(from 5,red 0 50%,blue)").is_none());
        assert!(StylePatch::background("conic-gradient(from 0deg,red 3 50%,blue)").is_none());
    }
}

#[cfg(test)]
mod implicit_interpolation_tests {
    use super::*;
    use crate::native_style::{GradientColorSpace, GradientHue, StylePatch};

    #[test]
    fn repeating_linear_without_hints_keeps_repeat_period_and_current_color() {
        let css = "repeating-linear-gradient(90deg, currentColor 0 8px, #586b83 8px 16px) left / 96px 40px no-repeat #263452";
        let patch = StylePatch::background(css).unwrap();
        let layers = patch.background_layers.unwrap();
        let BackgroundImage::Interpolated { shape, method, colors, hints, repeating } = &layers[0].image else {
            panic!("repeating author stripes were not mapped: {:?}", layers[0].image);
        };
        assert!(*repeating);
        assert_eq!(method.space, GradientColorSpace::Srgb);
        assert_eq!(method.hue, GradientHue::Shorter);
        assert_eq!(colors.len(), 4);
        assert_eq!(hints, &[None, None, None]);
        let BackgroundImage::Linear { direction, stops } = &**shape else { panic!("linear shape"); };
        assert_eq!(*direction, GradientDirection::Degrees(90.));
        assert_eq!(stops.iter().map(|s|s.position).collect::<Vec<_>>(), vec![Some(Length::Px(0.)),Some(Length::Px(8.)),Some(Length::Px(8.)),Some(Length::Px(16.))]);
        let tables = method.tables(colors, [24,32,42,255]).unwrap();
        assert!(tables[0].iter().all(|c|*c==[24,32,42,255]));
        assert!(tables[2].iter().all(|c|*c==[88,107,131,255]));
        assert_eq!(layers[0].size,BackgroundSize::Explicit([Length::Px(96.),Length::Px(40.)]));
        assert_eq!(layers[0].repeat,[BackgroundRepeat::NoRepeat;2]);
        assert_eq!(patch.background,Color::parse("#263452"));
    }

    #[test]
    fn implicit_modern_linear_and_radial_stops_use_original_colors_in_oklab() {
        for css in [
            "linear-gradient(90deg, color(srgb 1 0 0), blue)",
            "radial-gradient(circle at left center, color(srgb 1 0 0), blue)",
            "repeating-linear-gradient(90deg, color(srgb 1 0 0) 0px, blue 16px)",
            "repeating-radial-gradient(circle, color(srgb 1 0 0) 0px, blue 16px)",
        ] {
            let BackgroundImage::Interpolated { method, colors, .. } = image(css).unwrap() else { panic!("{css}"); };
            assert_eq!(method.space,GradientColorSpace::Oklab,"{css}");
            assert!(colors[0].starts_with("color(srgb"),"original color space was erased: {colors:?}");
            let tables=method.tables(&colors,[0;4]).unwrap();
            assert!((0..3).all(|i|tables[0][256][i].abs_diff([140,83,162][i])<=1),"{css}: {:?}",tables[0][256]);
        }
        // A P3 endpoint can be out of sRGB gamut. Its conversion must happen
        // after interpolation, not before constructing the segment palette.
        let BackgroundImage::Interpolated { method, colors, .. } = image("linear-gradient(color(display-p3 1 0 0), oklch(0.6 0.2 270 / .4))").unwrap() else {panic!("wide stops");};
        let expected=method.tables(&["color(display-p3 1 0 0)".into(),"oklch(0.6 0.2 270 / .4)".into()],[0;4]).unwrap();
        assert_eq!(method.tables(&colors,[0;4]).unwrap(),expected);
        for css in ["linear-gradient(red, blue)","radial-gradient(circle,red,blue)"] {
            assert!(matches!(image(css),Some(BackgroundImage::Linear{..}|BackgroundImage::Radial{..})),"legacy gradient changed: {css}");
        }
        let BackgroundImage::Interpolated{method,colors,..}=image("linear-gradient(90deg in srgb,color(srgb 1 0 0),blue)").unwrap()else{panic!("explicit override");};
        assert_eq!(method.tables(&colors,[0;4]).unwrap()[0][256],[128,0,128,255]);
    }
}
