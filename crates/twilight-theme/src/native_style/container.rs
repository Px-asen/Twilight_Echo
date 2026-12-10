//! Container conditions select a real eligible ancestor before evaluating it.
use super::{
    ComputedStyle, ElementTree, MediaEnvironment, media,
    value::{Expression, Variables, without_substitution_boundaries},
};
use lightningcss::{
    media_query::{
        MediaFeatureComparison as Comparison, MediaFeatureName, MediaFeatureValue, Operator,
        QueryFeature,
    },
    rules::container::{
        ContainerCondition, ContainerRule, ContainerSizeFeature, ContainerSizeFeatureId, StyleQuery,
    },
    stylesheet::PrinterOptions,
    traits::ToCss,
    values::length::Length,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContainerSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContainerDescriptor {
    pub names: Vec<String>,
    pub size: bool,
    pub inline_size: bool,
    pub vertical: bool,
}
impl ContainerDescriptor {
    pub(super) fn from_properties(properties: &indexmap::IndexMap<String, String>) -> Self {
        let kind = properties
            .get("container-type")
            .map(String::as_str)
            .unwrap_or("normal");
        Self {
            names: properties
                .get("container-name")
                .into_iter()
                .flat_map(|s| s.split_whitespace())
                .filter(|s| *s != "none")
                .map(str::to_owned)
                .collect(),
            size: kind.split_whitespace().any(|s| s == "size"),
            inline_size: kind
                .split_whitespace()
                .any(|s| s == "inline-size" || s == "size"),
            vertical: properties
                .get("writing-mode")
                .is_some_and(|s| s.starts_with("vertical") || s.starts_with("sideways")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Condition {
    name: Option<String>,
    query: Query,
}
#[derive(Clone, Debug, PartialEq)]
enum Query {
    Unknown,
    True,
    Not(Box<Query>),
    And(Vec<Query>),
    Or(Vec<Query>),
    Boolean(Dimension),
    Compare(Dimension, Comparison, Value),
    Portrait(bool),
    Style(String, Option<Expression>),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dimension {
    Width,
    Height,
    Inline,
    Block,
    Ratio,
}
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Length(Length),
    Ratio(f32),
}

impl Condition {
    pub fn from_rule(rule: &ContainerRule<'_>, unsupported: &mut BTreeSet<String>) -> Self {
        Self {
            name: rule.name.as_ref().map(|n| n.0.0.to_string()),
            query: rule
                .condition
                .as_ref()
                .map(|q| Query::from_css(q, unsupported))
                .unwrap_or(Query::True),
        }
    }
    pub fn matches(
        &self,
        tree: &ElementTree,
        element: usize,
        cache: &super::ComputedStyleCache,
        viewport: Option<MediaEnvironment>,
    ) -> bool {
        let mut ancestor = tree.nodes[element].parent;
        while let Some(index) = ancestor {
            let style = &cache[&index];
            if self
                .name
                .as_ref()
                .is_none_or(|name| style.container.names.contains(name))
                && self.query.eligible(&style.container)
            {
                // Select first, then evaluate. An unmeasured nearest container is
                // unknown; neither a farther ancestor nor the viewport substitutes.
                return self
                    .query
                    .evaluate(style, tree.nodes[index].content_size, viewport)
                    == Some(true);
            }
            ancestor = tree.nodes[index].parent;
        }
        false
    }
}
impl Query {
    fn from_css(query: &ContainerCondition<'_>, unsupported: &mut BTreeSet<String>) -> Self {
        match query {
            ContainerCondition::Feature(f) => Self::feature(f, unsupported),
            ContainerCondition::Not(q) => Self::Not(Box::new(Self::from_css(q, unsupported))),
            ContainerCondition::Operation {
                operator,
                conditions,
            } => {
                let children = conditions
                    .iter()
                    .map(|q| Self::from_css(q, unsupported))
                    .collect();
                match operator {
                    Operator::And => Self::And(children),
                    Operator::Or => Self::Or(children),
                }
            }
            ContainerCondition::Style(q) => Self::style(q, unsupported),
            _ => {
                unsupported.insert(format!(
                    "container-condition:{}",
                    query
                        .to_css_string(PrinterOptions::default())
                        .unwrap_or_default()
                ));
                Self::Unknown
            }
        }
    }
    fn style(query: &StyleQuery<'_>, unsupported: &mut BTreeSet<String>) -> Self {
        match query {
            StyleQuery::Declaration(property)
                if property.property_id().name().starts_with("--") =>
            {
                Self::Style(
                    property.property_id().name().into(),
                    Some(Expression::from_property(property)),
                )
            }
            StyleQuery::Property(id) if id.name().starts_with("--") => {
                Self::Style(id.name().into(), None)
            }
            StyleQuery::Not(q) => Self::Not(Box::new(Self::style(q, unsupported))),
            StyleQuery::Operation {
                operator,
                conditions,
            } => {
                let children = conditions
                    .iter()
                    .map(|q| Self::style(q, unsupported))
                    .collect();
                match operator {
                    Operator::And => Self::And(children),
                    Operator::Or => Self::Or(children),
                }
            }
            _ => {
                unsupported.insert("container-style-noncustom-property".into());
                Self::Unknown
            }
        }
    }
    fn feature(feature: &ContainerSizeFeature<'_>, unsupported: &mut BTreeSet<String>) -> Self {
        let parsed = match feature {
            QueryFeature::Boolean { name } => dimension(name).map(Self::Boolean).or_else(|| {
                matches!(
                    name,
                    MediaFeatureName::Standard(ContainerSizeFeatureId::Orientation)
                )
                .then_some(Self::Portrait(true))
                .map(|_| Self::Boolean(Dimension::Ratio))
            }),
            QueryFeature::Plain { name, value }
                if matches!(
                    name,
                    MediaFeatureName::Standard(ContainerSizeFeatureId::Orientation)
                ) =>
            {
                match value {
                    MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("portrait") => {
                        Some(Self::Portrait(true))
                    }
                    MediaFeatureValue::Ident(v) if v.0.eq_ignore_ascii_case("landscape") => {
                        Some(Self::Portrait(false))
                    }
                    _ => None,
                }
            }
            QueryFeature::Plain { name, value } => comparison(name, Comparison::Equal, value),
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
            } => comparison(name, media::reverse(*start_operator), start)
                .zip(comparison(name, *end_operator, end))
                .map(|(a, b)| Self::And(vec![a, b])),
        };
        parsed.unwrap_or_else(|| {
            unsupported.insert(format!(
                "container-feature:{}",
                feature
                    .to_css_string(PrinterOptions::default())
                    .unwrap_or_default()
            ));
            Self::Unknown
        })
    }
    fn eligible(&self, c: &ContainerDescriptor) -> bool {
        match self {
            Self::Unknown => false,
            Self::Not(q) => q.eligible(c),
            Self::And(q) | Self::Or(q) => q.iter().all(|q| q.eligible(c)),
            Self::Boolean(d) | Self::Compare(d, _, _) => match d {
                Dimension::Width => {
                    if c.vertical {
                        c.size
                    } else {
                        c.inline_size
                    }
                }
                Dimension::Height => {
                    if c.vertical {
                        c.inline_size
                    } else {
                        c.size
                    }
                }
                Dimension::Inline => c.inline_size,
                Dimension::Block | Dimension::Ratio => c.size,
            },
            Self::Portrait(_) => c.size,
            Self::True | Self::Style(..) => true,
        }
    }
    fn evaluate(
        &self,
        style: &ComputedStyle,
        size: Option<ContainerSize>,
        viewport: Option<MediaEnvironment>,
    ) -> Option<bool> {
        match self {
            Self::Unknown => None,
            Self::True => Some(true),
            Self::Not(q) => q.evaluate(style, size, viewport).map(|v| !v),
            Self::And(q) | Self::Or(q) => {
                let decisive = matches!(self, Self::Or(_));
                let mut unknown = false;
                for q in q {
                    match q.evaluate(style, size, viewport) {
                        Some(v) if v == decisive => return Some(v),
                        None => unknown = true,
                        _ => {}
                    }
                }
                (!unknown).then_some(!decisive)
            }
            Self::Portrait(p) => Some((size?.height >= size?.width) == *p),
            Self::Boolean(d) => Some(d.value(size?, style.container.vertical) != 0.),
            Self::Compare(d, op, v) => {
                let actual = d.value(size?, style.container.vertical);
                let expected = match v {
                    Value::Ratio(r) => *r,
                    Value::Length(l) => media::relative_length(
                        l,
                        viewport.unwrap_or(MediaEnvironment::viewport(f32::NAN, f32::NAN)),
                        style.font_px,
                        style.root_font_px,
                    )?,
                };
                Some(media::compare(actual, *op, expected))
            }
            Self::Style(name, value) => {
                let Some(actual) = style.variables.get(name) else {
                    return Some(false);
                };
                let Some(value) = value else {
                    return Some(true);
                };
                let mut variables = Variables::new(&style.variables, Default::default());
                let expected = variables.resolve(value)?;
                Some(normalize(actual) == normalize(&expected))
            }
        }
    }
}
fn normalize(value: &str) -> String {
    without_substitution_boundaries(value)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
impl Dimension {
    fn value(self, size: ContainerSize, vertical: bool) -> f32 {
        match self {
            Self::Width => size.width,
            Self::Height => size.height,
            Self::Inline => {
                if vertical {
                    size.height
                } else {
                    size.width
                }
            }
            Self::Block => {
                if vertical {
                    size.width
                } else {
                    size.height
                }
            }
            Self::Ratio => size.width / size.height,
        }
    }
}
fn dimension(name: &MediaFeatureName<'_, ContainerSizeFeatureId>) -> Option<Dimension> {
    match name {
        MediaFeatureName::Standard(n) => match n {
            ContainerSizeFeatureId::Width => Some(Dimension::Width),
            ContainerSizeFeatureId::Height => Some(Dimension::Height),
            ContainerSizeFeatureId::InlineSize => Some(Dimension::Inline),
            ContainerSizeFeatureId::BlockSize => Some(Dimension::Block),
            ContainerSizeFeatureId::AspectRatio => Some(Dimension::Ratio),
            _ => None,
        },
        _ => None,
    }
}
fn comparison(
    name: &MediaFeatureName<'_, ContainerSizeFeatureId>,
    op: Comparison,
    value: &MediaFeatureValue<'_>,
) -> Option<Query> {
    let dimension = dimension(name)?;
    let value = match (dimension, value) {
        (Dimension::Ratio, MediaFeatureValue::Ratio(r)) => Value::Ratio(r.0 / r.1),
        (_, MediaFeatureValue::Length(l)) if dimension != Dimension::Ratio => {
            media::relative_length(l, MediaEnvironment::viewport(1000., 800.), 16., 16.)?;
            Value::Length(l.clone())
        }
        _ => return None,
    };
    Some(Query::Compare(dimension, op, value))
}

pub(super) fn font_pixels(
    value: &str,
    parent: f32,
    root: f32,
    viewport: Option<MediaEnvironment>,
    containers: Option<media::ContainerUnits>,
) -> Option<f32> {
    if let Some(percent) = value.strip_suffix('%') {
        return Some(percent.parse::<f32>().ok()? * parent / 100.);
    }
    use lightningcss::traits::Parse;
    media::relative_length_with_containers(
        &Length::parse_string(value).ok()?,
        viewport.unwrap_or(MediaEnvironment::viewport(f32::NAN, f32::NAN)),
        parent,
        root,
        containers,
    )
}

pub(super) fn font_units(tree: &ElementTree, element: usize, cache: &super::ComputedStyleCache,
    viewport: Option<MediaEnvironment>) -> media::ContainerUnits {
    let axis = |axis: Dimension| {
        let mut parent = tree.nodes[element].parent;
        while let Some(id) = parent {
            let c = &cache[&id].container;
            let eligible = match axis {
                Dimension::Width => c.size || (c.inline_size && !c.vertical),
                Dimension::Height => c.size || (c.inline_size && c.vertical),
                Dimension::Inline => c.inline_size,
                Dimension::Block => c.size,
                Dimension::Ratio => false,
            };
            if eligible {
                return tree.nodes[id].content_size.map(|s| match axis {
                    Dimension::Width => s.width, Dimension::Height => s.height,
                    Dimension::Inline if c.vertical => s.height,
                    Dimension::Block if !c.vertical => s.height,
                    _ => s.width,
                }).unwrap_or(f32::NAN);
            }
            parent=tree.nodes[id].parent;
        }
        viewport.map(|v|if matches!(axis,Dimension::Height|Dimension::Block){v.height}else{v.width}).unwrap_or(f32::NAN)
    };
    media::ContainerUnits { width:axis(Dimension::Width),height:axis(Dimension::Height),inline:axis(Dimension::Inline),block:axis(Dimension::Block) }
}
