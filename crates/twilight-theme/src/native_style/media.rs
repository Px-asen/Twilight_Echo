//! Media conditions retain the parser's boolean tree and evaluate per window.
use lightningcss::{
    media_query::{
        MediaCondition, MediaFeature, MediaFeatureComparison, MediaFeatureId, MediaFeatureName,
        MediaFeatureValue, MediaList, MediaType, Operator, Qualifier, QueryFeature,
    },
    stylesheet::PrinterOptions,
    traits::ToCss,
    values::{
        calc::{Calc, MathFunction, RoundingStrategy},
        length::{Length, LengthValue},
    },
};
use std::collections::BTreeSet;

/// CSS pixels of the source document, before preview scaling or camera transforms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MediaEnvironment {
    pub width: f32,
    pub height: f32,
    pub hover: Option<bool>,
    pub pointer_fine: Option<bool>,
    pub reduced_motion: Option<bool>,
    pub dark_scheme: Option<bool>,
}
impl MediaEnvironment {
    pub fn viewport(width: f32, height: f32) -> Self {
        Self { width, height, hover: None, pointer_fine: None, reduced_motion:None, dark_scheme:None }
    }
    /// Capabilities of the active native document's primary pointing device.
    pub fn with_pointer(mut self, hover: bool, fine: bool) -> Self {
        self.hover = Some(hover);
        self.pointer_fine = Some(fine);
        self
    }
    pub fn with_preferences(mut self, reduced_motion: bool, dark_scheme: bool) -> Self {
        self.reduced_motion=Some(reduced_motion);self.dark_scheme=Some(dark_scheme);self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Condition {
    Constant(bool),
    Unknown,
    Not(Box<Self>),
    And(Vec<Self>),
    Or(Vec<Self>),
    Compare(Dimension, MediaFeatureComparison, Value),
    Boolean(Dimension),
    Portrait(bool),
    Hover(bool),
    PointerFine(bool),
    ReducedMotion(bool),
    DarkScheme(bool),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Dimension {
    Width,
    Height,
    AspectRatio,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    Length(Length),
    Ratio(f32),
}

impl Condition {
    pub fn from_list(list: &MediaList<'_>, unsupported: &mut BTreeSet<String>) -> Self {
        Self::Or(
            list.media_queries
                .iter()
                .map(|query| {
                    let kind = Self::Constant(matches!(
                        query.media_type,
                        MediaType::All | MediaType::Screen
                    ));
                    let condition = query
                        .condition
                        .as_ref()
                        .map(|c| Self::from_condition(c, unsupported))
                        .unwrap_or(Self::Constant(true));
                    let query_condition = Self::And(vec![kind, condition]);
                    if query.qualifier == Some(Qualifier::Not) {
                        Self::Not(Box::new(query_condition))
                    } else {
                        query_condition
                    }
                })
                .collect(),
        )
    }
    fn from_condition(condition: &MediaCondition<'_>, unsupported: &mut BTreeSet<String>) -> Self {
        match condition {
            MediaCondition::Feature(f) => Self::from_feature(f, unsupported),
            MediaCondition::Not(c) => Self::Not(Box::new(Self::from_condition(c, unsupported))),
            MediaCondition::Operation {
                operator,
                conditions,
            } => {
                let children = conditions
                    .iter()
                    .map(|c| Self::from_condition(c, unsupported))
                    .collect();
                match operator {
                    Operator::And => Self::And(children),
                    Operator::Or => Self::Or(children),
                }
            }
            MediaCondition::Unknown(_) => {
                unsupported.insert(format!(
                    "media-condition:{}",
                    condition
                        .to_css_string(PrinterOptions::default())
                        .unwrap_or_default()
                ));
                Self::Unknown
            }
        }
    }
    fn from_feature(feature: &MediaFeature<'_>, unsupported: &mut BTreeSet<String>) -> Self {
        let result = match feature {
            QueryFeature::Boolean { name } => dimension(name).map(Self::Boolean).or_else(|| {
                matches!(
                    name,
                    MediaFeatureName::Standard(MediaFeatureId::Orientation)
                )
                .then_some(Self::Constant(true))
            }),
            QueryFeature::Plain { name, value } => {
                if matches!(name, MediaFeatureName::Standard(MediaFeatureId::Hover)) {
                    match value {
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("hover") => Some(Self::Hover(true)),
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("none") => Some(Self::Hover(false)),
                        _ => None,
                    }
                } else if matches!(name, MediaFeatureName::Standard(MediaFeatureId::Pointer)) {
                    match value {
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("fine") => Some(Self::PointerFine(true)),
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("coarse") => Some(Self::PointerFine(false)),
                        _ => None,
                    }
                } else if matches!(name,MediaFeatureName::Standard(MediaFeatureId::PrefersReducedMotion)) {
                    match value {
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("reduce")=>Some(Self::ReducedMotion(true)),
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("no-preference")=>Some(Self::ReducedMotion(false)),
                        _=>None,
                    }
                } else if matches!(name,MediaFeatureName::Standard(MediaFeatureId::PrefersColorScheme)) {
                    match value {
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("dark")=>Some(Self::DarkScheme(true)),
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("light")=>Some(Self::DarkScheme(false)),
                        _=>None,
                    }
                } else if matches!(
                    name,
                    MediaFeatureName::Standard(MediaFeatureId::Orientation)
                ) {
                    match value {
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("portrait") => {
                            Some(Self::Portrait(true))
                        }
                        MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("landscape") => {
                            Some(Self::Portrait(false))
                        }
                        _ => None,
                    }
                } else {
                    comparison(name, MediaFeatureComparison::Equal, value)
                }
            }
            QueryFeature::Range {
                name,
                operator,
                value,
            } => comparison(name, *operator, value),
            QueryFeature::Interval {
                name,
                start,
                start_operator,
                end,
                end_operator,
            } => comparison(name, reverse(*start_operator), start)
                .zip(comparison(name, *end_operator, end))
                .map(|(a, b)| Self::And(vec![a, b])),
        };
        result.unwrap_or_else(|| {
            unsupported.insert(format!(
                "media-feature:{}",
                feature
                    .to_css_string(PrinterOptions::default())
                    .unwrap_or_default()
            ));
            Self::Unknown
        })
    }
    pub fn matches(&self, environment: Option<MediaEnvironment>) -> bool {
        self.evaluate(environment) == Some(true)
    }
    // An unimplemented environment feature remains unknown under negation; it
    // cannot activate an arbitrary style simply because its capability is absent.
    fn evaluate(&self, environment: Option<MediaEnvironment>) -> Option<bool> {
        match self {
            Self::Constant(value) => Some(*value),
            Self::Unknown => None,
            Self::Not(c) => c.evaluate(environment).map(|v| !v),
            Self::And(children) => aggregate(children, environment, false),
            Self::Or(children) => aggregate(children, environment, true),
            Self::Portrait(portrait) => environment.map(|e| (e.height >= e.width) == *portrait),
            Self::Hover(expected) => environment?.hover.map(|value| value == *expected),
            Self::PointerFine(expected) => environment?.pointer_fine.map(|value| value == *expected),
            Self::ReducedMotion(expected) => environment?.reduced_motion.map(|value| value == *expected),
            Self::DarkScheme(expected) => environment?.dark_scheme.map(|value| value == *expected),
            Self::Boolean(dimension) => Some(dimension.value(environment?) != 0.),
            Self::Compare(dimension, operator, value) => {
                let environment = environment?;
                let a = dimension.value(environment);
                let b = match value {
                    Value::Length(l) => length(l, environment)?,
                    Value::Ratio(r) => *r,
                };
                Some(compare(a, *operator, b))
            }
        }
    }
}
fn aggregate(
    children: &[Condition],
    environment: Option<MediaEnvironment>,
    decisive: bool,
) -> Option<bool> {
    let mut unknown = false;
    for child in children {
        match child.evaluate(environment) {
            Some(v) if v == decisive => return Some(decisive),
            None => unknown = true,
            _ => {}
        }
    }
    if unknown { None } else { Some(!decisive) }
}
impl Dimension {
    fn value(self, environment: MediaEnvironment) -> f32 {
        match self {
            Self::Width => environment.width,
            Self::Height => environment.height,
            Self::AspectRatio => environment.width / environment.height,
        }
    }
}
fn dimension(name: &MediaFeatureName<'_, MediaFeatureId>) -> Option<Dimension> {
    match name {
        MediaFeatureName::Standard(MediaFeatureId::Width) => Some(Dimension::Width),
        MediaFeatureName::Standard(MediaFeatureId::Height) => Some(Dimension::Height),
        MediaFeatureName::Standard(MediaFeatureId::AspectRatio) => Some(Dimension::AspectRatio),
        _ => None,
    }
}
fn comparison(
    name: &MediaFeatureName<'_, MediaFeatureId>,
    operator: MediaFeatureComparison,
    value: &MediaFeatureValue<'_>,
) -> Option<Condition> {
    let dimension = dimension(name)?;
    let value = match (dimension, value) {
        (Dimension::AspectRatio, MediaFeatureValue::Ratio(r)) => Value::Ratio(r.0 / r.1),
        (Dimension::Width | Dimension::Height, MediaFeatureValue::Length(l)) => {
            // Validate units/functions up front so unsupported syntax is visible.
            length(l, MediaEnvironment::viewport(1000., 800.))?;
            Value::Length(l.clone())
        }
        _ => return None,
    };
    Some(Condition::Compare(dimension, operator, value))
}
pub(super) fn reverse(operator: MediaFeatureComparison) -> MediaFeatureComparison {
    use MediaFeatureComparison::*;
    match operator {
        Equal => Equal,
        GreaterThan => LessThan,
        GreaterThanEqual => LessThanEqual,
        LessThan => GreaterThan,
        LessThanEqual => GreaterThanEqual,
    }
}
pub(super) fn compare(a: f32, operator: MediaFeatureComparison, b: f32) -> bool {
    use MediaFeatureComparison::*;
    match operator {
        Equal => a == b,
        GreaterThan => a > b,
        GreaterThanEqual => a >= b,
        LessThan => a < b,
        LessThanEqual => a <= b,
    }
}
fn length(value: &Length, environment: MediaEnvironment) -> Option<f32> {
    relative_length(value, environment, 16., 16.)
}
pub(super) fn relative_length(
    value: &Length,
    environment: MediaEnvironment,
    font: f32,
    root_font: f32,
) -> Option<f32> {
    relative_length_with_containers(value, environment, font, root_font, None)
}
#[derive(Clone, Copy)]
pub(super) struct ContainerUnits {
    pub width: f32,
    pub height: f32,
    pub inline: f32,
    pub block: f32,
}
pub(super) fn relative_length_with_containers(
    value: &Length, environment: MediaEnvironment, font: f32, root_font: f32,
    containers: Option<ContainerUnits>,
) -> Option<f32> {
    let resolved = match value {
        Length::Calc(c) => calc(c, environment, font, root_font, containers),
        Length::Value(v) => {
            if let Some(px) = v.to_px() {
                return Some(px);
            }
            use LengthValue::*;
            match v {
                // Media-query relative fonts use the initial browser font size,
                // never authored :root font-size or GPUI's application rem size.
                Em(n) => Some(n * font),
                Rem(n) => Some(n * root_font),
                Cqw(n) => containers.map(|c| n * c.width / 100.),
                Cqh(n) => containers.map(|c| n * c.height / 100.),
                Cqi(n) => containers.map(|c| n * c.inline / 100.),
                Cqb(n) => containers.map(|c| n * c.block / 100.),
                Cqmin(n) => containers.map(|c| n * c.inline.min(c.block) / 100.),
                Cqmax(n) => containers.map(|c| n * c.inline.max(c.block) / 100.),
                Vw(n) | Svw(n) | Lvw(n) | Dvw(n) => Some(n * environment.width / 100.),
                Vh(n) | Svh(n) | Lvh(n) | Dvh(n) => Some(n * environment.height / 100.),
                Vmin(n) | Svmin(n) | Lvmin(n) | Dvmin(n) => {
                    Some(n * environment.width.min(environment.height) / 100.)
                }
                Vmax(n) | Svmax(n) | Lvmax(n) | Dvmax(n) => {
                    Some(n * environment.width.max(environment.height) / 100.)
                }
                _ => None,
            }
        }
    };
    resolved.filter(|value| value.is_finite())
}
fn calc(
    value: &Calc<Length>,
    environment: MediaEnvironment,
    font: f32,
    root_font: f32,
    containers: Option<ContainerUnits>,
) -> Option<f32> {
    let calc = |v: &Calc<Length>, e| self::calc(v, e, font, root_font, containers);
    let result = match value {
        Calc::Value(v) => relative_length_with_containers(v, environment, font, root_font, containers)?,
        Calc::Number(v) => *v,
        Calc::Sum(a, b) => calc(a, environment)? + calc(b, environment)?,
        Calc::Product(a, b) => a * calc(b, environment)?,
        Calc::Function(f) => match f.as_ref() {
            MathFunction::Calc(v) => calc(v, environment)?,
            MathFunction::Min(values) => values
                .iter()
                .map(|v| calc(v, environment))
                .collect::<Option<Vec<_>>>()?
                .into_iter()
                .reduce(f32::min)?,
            MathFunction::Max(values) => values
                .iter()
                .map(|v| calc(v, environment))
                .collect::<Option<Vec<_>>>()?
                .into_iter()
                .reduce(f32::max)?,
            MathFunction::Clamp(a, b, c) => calc(b, environment)?
                .min(calc(c, environment)?)
                .max(calc(a, environment)?),
            MathFunction::Abs(v) => calc(v, environment)?.abs(),
            MathFunction::Sign(v) => {
                let n = calc(v, environment)?;
                if n == 0. { n } else { n.signum() }
            }
            MathFunction::Hypot(values) => values
                .iter()
                .map(|v| calc(v, environment))
                .collect::<Option<Vec<_>>>()?
                .into_iter()
                .map(|v| v * v)
                .sum::<f32>()
                .sqrt(),
            MathFunction::Round(strategy, a, b) => {
                let step = calc(b, environment)?;
                let n = calc(a, environment)? / step;
                (match strategy {
                    RoundingStrategy::Nearest => (n + 0.5).floor(),
                    RoundingStrategy::Up => n.ceil(),
                    RoundingStrategy::Down => n.floor(),
                    RoundingStrategy::ToZero => n.trunc(),
                }) * step
            }
            MathFunction::Rem(a, b) => calc(a, environment)? % calc(b, environment)?,
            MathFunction::Mod(a, b) => {
                let a = calc(a, environment)?;
                let b = calc(b, environment)?;
                ((a % b) + b) % b
            }
        },
    };
    result.is_finite().then_some(result)
}
