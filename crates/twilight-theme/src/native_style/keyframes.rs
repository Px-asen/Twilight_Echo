//! CSS animation cascade and timeline, independent from the native painter.
use super::{
    BTreeMap, Condition, Expression, IndexMap, ParserOptions, Property, PropertyId, Variables,
};
use lightningcss::{
    properties::transform::Transform as CssTransform,
    rules::keyframes::{KeyframeSelector, KeyframesName, KeyframesRule},
    traits::Parse,
    values::{length::LengthPercentage, percentage::DimensionPercentage},
};
use std::cmp::Ordering;

pub(super) fn longhand(name: &str) -> bool {
    matches!(
        name,
        "stroke-dashoffset"
            | "animation-name"
            | "animation-duration"
            | "animation-delay"
            | "animation-timing-function"
            | "animation-iteration-count"
            | "animation-direction"
            | "animation-fill-mode"
            | "animation-play-state"
            | "animation-timeline"
            | "transform-origin"
    )
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Definition {
    layer: Vec<u32>,
    conditions: Vec<Condition>,
    steps: Vec<(f32, Vec<(String, Expression)>)>,
}
impl Definition {
    pub(super) fn read(
        rule: &KeyframesRule<'_>,
        layer: Vec<u32>,
        conditions: &[Condition],
    ) -> (String, Self) {
        let name = match &rule.name {
            KeyframesName::Ident(s) => s.0.to_string(),
            KeyframesName::Custom(s) => s.to_string(),
        };
        let mut steps = vec![];
        for k in &rule.keyframes {
            let props = k
                .declarations
                .declarations
                .iter()
                .map(|p| {
                    (
                        p.property_id().name().to_owned(),
                        Expression::from_property(p),
                    )
                })
                .collect::<Vec<_>>();
            for k in &k.selectors {
                let pos = match k {
                    KeyframeSelector::From => 0.,
                    KeyframeSelector::To => 1.,
                    KeyframeSelector::Percentage(p) => p.0,
                    _ => continue,
                };
                steps.push((pos, props.clone()));
            }
        }
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        (
            name,
            Self {
                layer,
                conditions: conditions.to_vec(),
                steps,
            },
        )
    }
}
/// Pixel and reference-box fractions are kept separately until the element has laid out.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Offset {
    pub px: f32,
    pub fraction: f32,
    pub vw: f32,
    pub vh: f32,
}
impl Offset {
    fn eval(self, base: f32, viewport: [f32; 2]) -> f32 {
        self.px + self.fraction * base + self.vw * viewport[0] + self.vh * viewport[1]
    }
    fn append(&mut self, v: Self) {
        self.px += v.px;
        self.fraction += v.fraction;
        self.vw += v.vw;
        self.vh += v.vh;
    }
}
fn length(v: &LengthPercentage) -> Option<Offset> {
    use lightningcss::values::length::LengthValue as L;
    Some(match v {
        DimensionPercentage::Dimension(L::Vw(x)) => Offset {
            vw: x / 100.,
            ..Default::default()
        },
        DimensionPercentage::Dimension(L::Vh(y)) => Offset {
            vh: y / 100.,
            ..Default::default()
        },
        DimensionPercentage::Dimension(x) => Offset {
            px: x.to_px()?,
            ..Default::default()
        },
        DimensionPercentage::Percentage(x) => Offset {
            fraction: x.0,
            ..Default::default()
        },
        _ => return None,
    })
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub x: Offset,
    pub y: Offset,
    pub scale: [f32; 2],
    pub angle: f32,
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            x: Offset::default(),
            y: Offset::default(),
            scale: [1., 1.],
            angle: 0.,
        }
    }
}
impl Transform {
    pub fn parse(css: &str) -> Option<Self> {
        let mut result = Self::default();
        let mut phase = 0;
        if css.trim() == "none" {
            return Some(result);
        }
        let Property::Transform(list, _) =
            Property::parse_string(PropertyId::from("transform"), css, ParserOptions::default())
                .ok()?
        else {
            return None;
        };
        // This family composes in CSS order T*R*S. Other mixed function orders
        // involve transformed translation vectors and require matrix decomposition.
        for f in list.0 {
            use CssTransform::*;
            match f {
                Translate(x, y) if phase == 0 => {
                    let (x, y) = (length(&x)?, length(&y)?);
                    result.x.append(x);
                    result.y.append(y);
                }
                TranslateX(x) if phase == 0 => {
                    let x = length(&x)?;
                    result.x.append(x);
                }
                TranslateY(y) if phase == 0 => {
                    let y = length(&y)?;
                    result.y.append(y);
                }
                Translate3d(x, y, z) if phase == 0 && z.to_px() == Some(0.) => {
                    let (x, y) = (length(&x)?, length(&y)?);
                    result.x.append(x);
                    result.y.append(y);
                }
                Rotate(v) | RotateZ(v) if phase <= 1 => {
                    result.angle += v.to_degrees();
                    phase = 1;
                }
                Scale(x, y) => {
                    let (x, y): (f32, f32) = ((&x).into(), (&y).into());
                    result.scale[0] *= x;
                    result.scale[1] *= y;
                    phase = 2;
                }
                ScaleX(x) => {
                    result.scale[0] *= Into::<f32>::into(&x);
                    phase = 2;
                }
                ScaleY(y) => {
                    result.scale[1] *= Into::<f32>::into(&y);
                    phase = 2;
                }
                _ => return None,
            }
        }
        Some(result)
    }
    pub fn at(self, size: [f32; 2], viewport: [f32; 2]) -> [f32; 5] {
        [
            self.x.eval(size[0], viewport),
            self.y.eval(size[1], viewport),
            self.scale[0],
            self.scale[1],
            self.angle,
        ]
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ease {
    Linear,
    Cubic([f32; 4]),
    Steps(i32, i32),
}
impl Ease {
    fn parse(css: &str) -> Option<Self> {
        use lightningcss::values::easing::{EasingFunction as E, StepPosition as P};
        Some(match E::parse_string(css).ok()? {
            E::Linear => Self::Linear,
            E::Ease => Self::Cubic([0.25, 0.1, 0.25, 1.]),
            E::EaseIn => Self::Cubic([0.42, 0., 1., 1.]),
            E::EaseOut => Self::Cubic([0., 0., 0.58, 1.]),
            E::EaseInOut => Self::Cubic([0.42, 0., 0.58, 1.]),
            E::CubicBezier { x1, y1, x2, y2 } => Self::Cubic([x1, y1, x2, y2]),
            E::Steps { count, position } => Self::Steps(
                count,
                match position {
                    P::Start => 1,
                    P::End => 0,
                    P::JumpNone => -1,
                    P::JumpBoth => 2,
                },
            ),
        })
    }
    fn at(self, t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        match self {
            Self::Linear => t,
            Self::Steps(n, p) => {
                let n = n.max(1) as f32;
                let v = (t * n).floor() + if p == 1 || p == 2 { 1. } else { 0. };
                (v / (n + if p == -1 {
                    -1.
                } else if p == 2 {
                    1.
                } else {
                    0.
                })
                .max(1.))
                .clamp(0., 1.)
            }
            Self::Cubic([a, b, c, d]) => {
                if t == 0. || t == 1. {
                    return t;
                }
                let cubic = |a: f32, b: f32, x: f32| {
                    3. * (1. - x) * (1. - x) * x * a + 3. * (1. - x) * x * x * b + x * x * x
                };
                let (mut lo, mut hi) = (0., 1.);
                for _ in 0..18 {
                    let m = (lo + hi) * 0.5;
                    if cubic(a, c, m) < t { lo = m } else { hi = m }
                }
                cubic(b, d, (lo + hi) * 0.5)
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Stop<T> {
    position: f32,
    value: T,
    ease: Option<Ease>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub name: String,
    pub duration_ms: f32,
    pub delay_ms: f32,
    pub iterations: f32,
    pub paused: bool,
    pub unsupported: Vec<String>,
    ease: Ease,
    reverse: bool,
    alternate: bool,
    backwards: bool,
    forwards: bool,
    transform: Vec<Stop<Transform>>,
    opacity: Vec<Stop<f32>>,
    blur_px: Vec<Stop<f32>>,
    stroke_offset: Vec<Stop<f32>>,
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Pose {
    pub transform: Option<[f32; 5]>,
    pub opacity: Option<f32>,
    /// Stroke offset in SVG user units; read by path painters, not the rectangle compositor.
    pub stroke_offset: Option<f32>,
}
impl Effect {
    pub fn has_motion(&self) -> bool {
        !self.transform.is_empty() || !self.opacity.is_empty() || !self.stroke_offset.is_empty()
    }
    pub fn is_uniform_layer(&self) -> bool {
        self.transform.iter().all(|s| {
            s.value.angle == 0. && s.value.scale[0] == s.value.scale[1] && s.value.scale[0] >= 0.
        })
    }
    pub fn active_at(&self, ms: f32) -> bool {
        !self.paused
            && self.iterations > 0.
            && self.duration_ms > 0.
            && ms < self.delay_ms + self.duration_ms * self.iterations
    }
    fn progress_at(&self,elapsed:f32)->Option<f32>{
        let time = elapsed - self.delay_ms;
        let before = time < 0.;
        let end = self.duration_ms <= 0.
            || self.iterations == 0.
            || time >= self.duration_ms * self.iterations;
        if (before && !self.backwards) || (!before && end && !self.forwards) {
            return None;
        }
        let (iter, mut p) = if before {
            (0., 0.)
        } else if end {
            let count = if self.iterations.is_finite() {
                self.iterations
            } else {
                1.
            };
            let i = (count.ceil() - 1.).max(0.);
            (i, count - i)
        } else {
            let fraction = time / self.duration_ms;
            (fraction.floor(), fraction.fract())
        };
        if self.reverse ^ (self.alternate && iter.rem_euclid(2.) >= 1.) {
            p = 1. - p
        }
        Some(p)
    }
    /// CSS pixels, for compositors which can sample a filtered layer.
    pub fn blur_at(&self,elapsed:f32)->Option<f32>{
        let p=self.progress_at(elapsed)?;
        segment(&self.blur_px,p,self.ease).map(|(a,b,t)|a+(b-a)*t)
    }
    pub fn sample(&self, elapsed: f32, size: [f32; 2], viewport: [f32; 2]) -> Pose {
        let Some(p)=self.progress_at(elapsed)else{return Pose::default()};
        let opacity = segment(&self.opacity, p, self.ease)
            .map(|(a, b, t)| (*a + (*b - *a) * t).clamp(0., 1.));
        let transform = segment(&self.transform, p, self.ease).map(|(a, b, t)| {
            let a = a.at(size, viewport);
            let b = b.at(size, viewport);
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
        });
        let stroke_offset =
            segment(&self.stroke_offset, p, self.ease).map(|(a, b, t)| *a + (*b - *a) * t);
        Pose {
            transform,
            opacity,
            stroke_offset,
        }
    }
}
fn blur_px(css: &str) -> Option<f32> {
    use lightningcss::properties::effects::{Filter, FilterList};
    let amount = match FilterList::parse_string(css).ok()? {
        FilterList::None => 0.,
        FilterList::Filters(filters) => match &filters[..] {
            [Filter::Blur(length)] => length.to_px()?,
            _ => return None,
        },
    };
    (amount.is_finite() && amount >= 0.).then_some(amount)
}
fn segment<T>(stops: &[Stop<T>], p: f32, ease: Ease) -> Option<(&T, &T, f32)> {
    let last = stops.last()?;
    if p >= 1. {
        return Some((&last.value, &last.value, 1.));
    }
    let right = stops
        .partition_point(|s| s.position <= p)
        .clamp(1, stops.len() - 1);
    let (a, b) = (&stops[right - 1], &stops[right]);
    Some((
        &a.value,
        &b.value,
        a.ease
            .unwrap_or(ease)
            .at((p - a.position) / (b.position - a.position)),
    ))
}
fn entries(s: &str) -> Vec<&str> {
    let mut result = vec![];
    let mut start = 0;
    let mut depth = 0;
    let mut quote = None;
    let mut escape = false;
    for (i, c) in s.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if c == '\\' {
            escape = true;
            continue;
        }
        if let Some(q) = quote {
            if q == c {
                quote = None
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                result.push(s[start..i].trim());
                start = i + 1
            }
            _ => {}
        }
    }
    result.push(s[start..].trim());
    result
}
fn time(s: &str) -> Option<f32> {
    if let Some(v) = s.strip_suffix("ms") {
        v.trim().parse().ok()
    } else {
        s.strip_suffix('s')?
            .trim()
            .parse::<f32>()
            .ok()
            .map(|v| v * 1000.)
    }
}
// A percentage is relative to normalized viewport diagonal and needs a different
// painter contract; do not reinterpret it as document pixels.
fn svg_offset(s: &str) -> Option<f32> {
    let s = s.trim();
    s.strip_suffix("px").unwrap_or(s).parse().ok()
}
fn alpha(s: &str) -> Option<f32> {
    s.strip_suffix('%')
        .map(|n| n.parse::<f32>().ok().map(|v| v / 100.))
        .unwrap_or_else(|| s.parse().ok())
}
fn order(a: &[u32], b: &[u32]) -> Ordering {
    (0..a.len().max(b.len()))
        .map(|i| {
            a.get(i)
                .unwrap_or(&u32::MAX)
                .cmp(b.get(i).unwrap_or(&u32::MAX))
        })
        .find(|v| v.is_ne())
        .unwrap_or(Ordering::Equal)
}
pub(super) fn resolve(
    definitions: &BTreeMap<String, Vec<Definition>>,
    properties: &IndexMap<String, String>,
    vars: &mut Variables,
    matches: impl Fn(&[Condition]) -> bool,
) -> Vec<Effect> {
    let Some(names) = properties.get("animation-name") else {
        return vec![];
    };
    let prop = |key: &str, i: usize, default: &str| {
        let values = entries(properties.get(key).map_or(default, String::as_str));
        values[i % values.len()].to_owned()
    };
    let mut effects = vec![];
    for (i, name) in entries(names).into_iter().enumerate() {
        if name == "none" {
            continue;
        }
        let name = name.trim_matches(['\'', '"']);
        let Some(def) = definitions.get(name).and_then(|v| {
            v.iter()
                .filter(|d| matches(&d.conditions))
                .max_by(|a, b| order(&a.layer, &b.layer))
        }) else {
            continue;
        };
        let duration_ms = time(&prop("animation-duration", i, "0s"))
            .unwrap_or(0.)
            .max(0.);
        let delay_ms = time(&prop("animation-delay", i, "0s")).unwrap_or(0.);
        let amount = prop("animation-iteration-count", i, "1");
        let direction = prop("animation-direction", i, "normal");
        let fill = prop("animation-fill-mode", i, "none");
        let Some(ease) = Ease::parse(&prop("animation-timing-function", i, "ease")) else {
            continue;
        };
        let mut effect = Effect {
            name: name.into(),
            duration_ms,
            delay_ms,
            iterations: if amount == "infinite" {
                f32::INFINITY
            } else {
                amount.parse::<f32>().unwrap_or(1.).max(0.)
            },
            paused: prop("animation-play-state", i, "running") == "paused",
            ease,
            reverse: direction.contains("reverse"),
            alternate: direction.starts_with("alternate"),
            backwards: matches!(fill.as_str(), "both" | "backwards"),
            forwards: matches!(fill.as_str(), "both" | "forwards"),
            transform: vec![],
            opacity: vec![],
            blur_px:vec![],
            stroke_offset: vec![],
            unsupported: vec![],
        };
        if prop("animation-timeline", i, "auto") != "auto" {
            effect.unsupported.push("animation-timeline".into());
            effects.push(effect);
            continue;
        }
        let mut positions: Vec<(f32, IndexMap<String, String>)> = vec![];
        for (pos, steps) in &def.steps {
            if positions.last().is_none_or(|v| v.0 != *pos) {
                positions.push((*pos, IndexMap::new()))
            }
            let declarations = &mut positions.last_mut().unwrap().1;
            for (k, expr) in steps {
                if let Some(v) = vars.resolve(expr) {
                    declarations.insert(k.clone(), v);
                }
            }
        }
        let mut invalid_transform = false;
        let mut invalid_filter=false;
        for (pos, props) in &positions {
            let ease = props
                .get("animation-timing-function")
                .and_then(|v| Ease::parse(v));
            for (k, v) in props {
                match k.as_str() {
                    "transform" => {
                        if let Some(value) = Transform::parse(v) {
                            effect.transform.push(Stop {
                                position: *pos,
                                value,
                                ease,
                            });
                        } else {
                            invalid_transform = true
                        }
                    }
                    "stroke-dashoffset" => {
                        if let Some(value) = svg_offset(v) {
                            effect.stroke_offset.push(Stop {
                                position: *pos,
                                value,
                                ease,
                            })
                        } else {
                            effect.unsupported.push(k.clone());
                        }
                    }
                    "filter"=>{
                        if let Some(value)=blur_px(v){effect.blur_px.push(Stop{position:*pos,value,ease});}
                        else{invalid_filter=true;}
                    }
                    "opacity" => {
                        if let Some(value) = alpha(v) {
                            effect.opacity.push(Stop {
                                position: *pos,
                                value,
                                ease,
                            });
                        }
                    }
                    "animation-timing-function" => {}
                    k => {
                        if !effect.unsupported.iter().any(|s| s == k) {
                            effect.unsupported.push(k.into())
                        }
                    }
                }
            }
        }
        let base = Transform::parse(properties.get("transform").map_or("none", String::as_str));
        if invalid_filter {effect.blur_px.clear();effect.unsupported.push("filter".into());}
        else {endpoints(&mut effect.blur_px,properties.get("filter").and_then(|v|blur_px(v)).unwrap_or(0.));}
        if invalid_transform
            || (!effect.transform.is_empty()
                && base.is_none()
                && (effect.transform.first().unwrap().position > 0.
                    || effect.transform.last().unwrap().position < 1.))
        {
            effect.transform.clear();
            effect.unsupported.push("transform".into())
        }
        fn endpoints<T: Copy>(s: &mut Vec<Stop<T>>, base: T) {
            if s.is_empty() {
                return;
            }
            if s[0].position > 0. {
                s.insert(
                    0,
                    Stop {
                        position: 0.,
                        value: base,
                        ease: None,
                    },
                );
            }
            if s.last().unwrap().position < 1. {
                s.push(Stop {
                    position: 1.,
                    value: base,
                    ease: None,
                })
            }
        }
        endpoints(
            &mut effect.stroke_offset,
            properties
                .get("stroke-dashoffset")
                .and_then(|s| svg_offset(s))
                .unwrap_or(0.),
        );
        endpoints(&mut effect.transform, base.unwrap_or_default());
        endpoints(
            &mut effect.opacity,
            properties
                .get("opacity")
                .and_then(|v| alpha(v))
                .unwrap_or(1.),
        );
        effects.push(effect);
    }
    effects
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_style::{Element, ElementTree, NativeStylesheet};
    fn effects(css: &str) -> Vec<Effect> {
        let sheet = NativeStylesheet::parse(css).unwrap();
        let mut t = ElementTree::default();
        let n = t.push(Element::new("div", &["x"]), None);
        {
            let s = sheet.compute(&t, n, &IndexMap::new());
            s.animations
        }
    }
    #[test]
    fn blur_obeys_the_same_fill_delay_and_easing_as_opacity_without_accepting_compound_filters(){
        let e=effects(".x{animation:rise 100ms linear 20ms backwards}@keyframes rise{from{filter:blur(6px);opacity:0}to{filter:blur(0);opacity:1}}");
        assert_eq!(e[0].blur_at(10.),Some(6.));assert_eq!(e[0].blur_at(70.),Some(3.));assert_eq!(e[0].blur_at(120.),None);
        let e=effects(".x{animation:rise 100ms linear both}@keyframes rise{from{filter:blur(6px) brightness(.8);opacity:0}to{filter:none;opacity:1}}");
        assert_eq!(e[0].blur_at(50.),None);assert_eq!(e[0].sample(50.,[1.;2],[1.;2]).opacity,Some(0.5));assert!(e[0].unsupported.iter().any(|k|k=="filter"));
    }
    #[test]
    fn real_cascade_selects_named_frames_and_resolves_variables_on_the_target() {
        let e = effects(
            r#".x{--shift:-8vw;opacity:.25;animation: cloud 4s linear -1s infinite alternate}
    @keyframes cloud{0%,100%{transform:translate3d(0,0,0) scale(1)}50%{opacity:1;transform:translate3d(var(--shift),2vh,0) scale(1.2)}}"#,
        );
        assert_eq!(e.len(), 1);
        let p = e[0].sample(0., [100., 200.], [1000., 500.]);
        let t = p.transform.unwrap();
        assert_eq!(&t[..2], &[-40., 5.]);
        assert!((t[2] - 1.1).abs() < 0.001);
        assert_eq!(p.opacity, Some(0.625));
        assert!(e[0].active_at(60000.));
    }
    #[test]
    fn frame_order_fractional_iterations_easing_and_fill_obey_the_css_timeline() {
        let e = effects(
            r#"@layer old{@keyframes pulse{to{opacity:0.8}}} @keyframes pulse{from{opacity:0}50%{opacity:.3}50%{opacity:.5}to{opacity:1}}
    .x{animation:pulse 2s linear 1s 1.5 alternate both;animation-timing-function:steps(2,end)}"#,
        );
        let e = &e[0];
        let sample = |t| e.sample(t, [10.; 2], [100.; 2]).opacity.unwrap();
        assert_eq!(sample(0.), 0.);
        assert_eq!(sample(1600.), 0.25);
        assert_eq!(sample(4500.), 0.5);
    }
    #[test]
    fn authored_none_and_unrepresentable_matrices_do_not_claim_motion() {
        assert!(
            effects("@keyframes q{to{opacity:0}}.x{animation:q 1s both;animation:none}").is_empty()
        );
        let e = effects(
            "@keyframes q{from{transform:skewX(8deg)}to{transform:translateX(9px);opacity:0}}.x{animation:q 1s linear both}",
        );
        assert_eq!(e[0].unsupported, ["transform"]);
        assert!(e[0].sample(100., [1.; 2], [1.; 2]).transform.is_none());
    }
    #[test]
    fn svg_dash_uses_its_underlying_offset_until_delay_and_fills_after_drawing() {
        let e = effects("@keyframes drawStroke{to{stroke-dashoffset:0}}.x{stroke-dashoffset:152;animation:drawStroke 700ms linear 100ms forwards}");
        let v = |ms| e[0].sample(ms, [62.; 2], [1056., 728.]).stroke_offset;
        assert_eq!(v(0.), None);
        assert_eq!(v(100.), Some(152.));
        assert_eq!(v(450.), Some(76.));
        assert_eq!(v(1000.), Some(0.));
    }
    #[test]
    fn collage_angle_and_css_percent_are_evaluated_in_the_correct_box() {
        let e = effects(
            "@keyframes sleeve{0%,100%{transform:translateY(-54%) rotate(-3deg)}50%{transform:translateY(-58%) rotate(-2deg)}}.x{animation:sleeve 7s ease-in-out infinite}",
        );
        let t = e[0]
            .sample(3500., [80., 200.], [900., 400.])
            .transform
            .unwrap();
        assert!((t[1] + 116.).abs() < 0.001);
        assert_eq!(t[4], -2.);
        assert!(!e[0].is_uniform_layer());
    }
}
