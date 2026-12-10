//! Compile-time capabilities of Workshop's mapped native surfaces. Component-only
//! semantic longhands are not general paint support simply because they parse.
use super::{Length, Selector, StylePatch, computed_longhand, properties};
use indexmap::IndexMap;
use lightningcss::{
    properties::{
        Property, PropertyId,
        effects::{Filter, FilterList},
    },
    rules::supports::SupportsCondition as C,
    selector::SelectorList as CssSelectors,
    stylesheet::ParserOptions,
    traits::{Parse, ParseWithOptions},
};

/// The single-pass native backdrop shader's supported CSS order and channels.
/// Complex stacks can still be retained in a project, without claiming they
/// implement a queried feature. The renderer consumes this same conversion.
pub fn native_backdrop_channels(css: &str) -> Option<[f32; 3]> {
    let mut v = [0., 1., 1.];
    let mut last = None;
    match FilterList::parse_string(css).ok()? {
        FilterList::None => return Some(v),
        FilterList::Filters(list) => {
            if list.is_empty() {
                return None;
            }
            for f in &list {
                let (i, x) = match f {
                    Filter::Blur(l) => (0, l.to_px()?),
                    Filter::Saturate(n) => (1, Into::<f32>::into(n)),
                    Filter::Brightness(n) => (2, Into::<f32>::into(n)),
                    _ => return None,
                };
                if !x.is_finite() || x < 0. || last.is_some_and(|p| p >= i) {
                    return None;
                }
                v[i] = x;
                last = Some(i);
            }
        }
    }
    Some(v)
}
pub(super) fn matches(q: &C<'_>) -> bool {
    match q {
        C::Not(q) => !matches(q),
        C::And(q) => q.iter().all(matches),
        C::Or(q) => q.iter().any(matches),
        C::Unknown(_) => false,
        C::Selector(s) => CssSelectors::parse_string_with_options(s, ParserOptions::default())
            .ok()
            .and_then(|s| match &s.0[..] {
                [one] => Selector::from_css(one).ok(),
                _ => None,
            })
            .is_some(),
        C::Declaration { property_id, value } => declaration(property_id, value),
    }
}
fn atom(name: &str) -> bool {
    properties::grid_property(name) || matches!(
        name,
        "backdrop-filter"
            | "color"
            | "background-color"
            | "background-image"
            | "background-size"
            | "background-position-x"
            | "background-position-y"
            | "background-attachment"
            | "background-repeat"
            | "opacity"
            | "pointer-events"
            | "visibility"
            | "display"
            | "z-index" | "isolation"
            | "vertical-align"
            | "position" | "top" | "right" | "bottom" | "left"
            | "box-sizing"
            | "width"
            | "height"
            | "row-gap"
            | "column-gap"
            | "font-size"
            | "font-weight"
            | "font-family"
            | "font-style"
            | "text-align"
            | "white-space" | "text-transform" | "word-break" | "overflow-wrap" | "tab-size"
            | "text-decoration-line" | "text-decoration-style" | "text-decoration-color" | "text-decoration-thickness" | "text-underline-offset"
            | "font-kerning"
            | "font-variant-numeric"
            | "font-feature-settings"
            | "caret-color"
            | "line-height"
    ) || properties::supported(name)
        && (name.starts_with("margin-")
            || name.starts_with("padding-")
            || name.starts_with("border-"))
        && !super::logical::supported(name)
}
fn declaration(id: &PropertyId<'_>, raw: &str) -> bool {
    let name = id.name();
    let (explicit, normalized);
    let Ok(raw_prop) = Property::parse_string(id.clone(), raw, ParserOptions::default()) else {
        return false;
    };
    explicit = super::gradient_interpolation::explicit(&raw_prop);
    let raw_prop = if let Some(x) = &explicit {
        let Ok(clean) = Property::parse_string(id.clone(), &x.clean, ParserOptions::default())
        else {
            return false;
        };
        clean
    } else {
        raw_prop
    };
    normalized = super::background::angular_zeros(&raw_prop);
    let p = if let Some(css) = normalized.as_deref() {
        let Ok(parsed) = Property::parse_string(id.clone(), css, ParserOptions::default()) else {
            return false;
        };
        parsed
    } else {
        raw_prop
    };
    if name.starts_with("--") {
        return true;
    }
    // GPUI paints a shared stroke color/style, though individual edge widths can
    // be set (and none/hidden zero an edge). Do not promise four independent inks.
    let sides = ["top", "right", "bottom", "left"];
    if sides
        .iter()
        .any(|side| name == format!("border-{side}-color") || name == format!("border-{side}"))
    {
        return false;
    }
    if sides
        .iter()
        .any(|side| name == format!("border-{side}-style"))
        && !matches!(raw.trim(), "none" | "hidden")
    {
        return false;
    }
    let ids = id.longhands();
    let names = if let Some(ids) = &ids {
        if !matches!(
            name,
            "background"
                | "background-position"
                | "gap"
                | "padding"
                | "margin"
                | "border"
                | "border-top"
                | "border-right"
                | "border-bottom"
                | "border-left"
                | "border-color"
                | "border-width"
                | "border-style"
                | "border-radius"
                | "grid" | "grid-template" | "grid-area" | "grid-row" | "grid-column"
                | "text-decoration"
        ) {
            return false;
        }
        ids.iter().map(|i| i.name()).collect::<Vec<_>>()
    } else {
        if !atom(name) {
            return false;
        }
        vec![name]
    };
    if super::Expression::from_property(&p).has_variables() {
        return true;
    }
    if matches!(raw.trim(), "inherit" | "initial" | "unset") {
        return true;
    }
    if matches!(p, Property::Unparsed(_) | Property::Custom(_))
        && !matches!(name, "font-kerning" | "font-variant-numeric" | "font-feature-settings" | "caret-color" | "pointer-events") {
        return false;
    }
    let mut values = IndexMap::new();
    for n in names {
        let Some(v) = computed_longhand(name, n, raw) else {
            return false;
        };
        if !atom(n) {
            // Background's default box contracts are implemented. Text clipping,
            // non-default origins and other projection-only declarations are not.
            if name == "background"
                && matches!(n, "background-clip" | "background-origin")
                && v.split(',').all(|s| {
                    s.trim()
                        == if n == "background-clip" {
                            "border-box"
                        } else {
                            "padding-box"
                        }
                })
            {
                continue;
            }
            return false;
        }
        if n == "backdrop-filter" {
            return native_backdrop_channels(&v).is_some();
        }
        if n == "line-height" && !(v.parse::<f32>().is_ok() || Length::parse(&v).is_some()) {
            return false;
        }
        if n.starts_with("border-") && n.ends_with("-style") && !matches!(v.as_str(), "none" | "hidden" | "solid" | "dashed") {
            return false;
        }
        values.insert(n.to_string(), v);
    }
    // Independently authored geometry can affect an existing image even without an image
    // in this declaration. Validate it using the real multi-layer geometry mapper.
    if values.keys().any(|k| k.starts_with("background-"))
        && !values.contains_key("background-image")
    {
        values.insert("background-image".into(), "none".into());
    }
    let patch = StylePatch::from_properties(&values);
    if patch.background_layers.as_ref().is_some_and(|layers| {
        layers
            .iter()
            .any(|l| matches!(l.image, super::BackgroundImage::Unsupported(_)))
    }) {
        return false;
    }
    if patch
        .border_colors
        .iter()
        .flatten()
        .collect::<Vec<_>>()
        .windows(2)
        .any(|p| p[0] != p[1])
    {
        return false;
    }
    if patch
        .border_styles
        .iter()
        .flatten()
        .filter(|s| !matches!(s.as_str(), "none" | "hidden"))
        .collect::<Vec<_>>()
        .windows(2)
        .any(|s| s[0] != s[1])
    {
        return false;
    }
    patch.unsupported_values.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_style::{Color, Element, ElementTree, MediaEnvironment, NativeStylesheet};
    fn selected(cond: &str) -> bool {
        let css = format!(".test{{--picked:no}} @supports {cond} {{.test{{--picked:yes}}}}");
        let s = NativeStylesheet::parse(&css).unwrap();
        let mut t = ElementTree::default();
        let b = t.push(Element::new("div", &["test"]), None);
        s.compute(&t, b, &IndexMap::new()).variables["--picked"] == "yes"
    }
    #[test]
    fn supports_accepts_native_paint_not_merely_css_grammar() {
        for q in [
            "(backdrop-filter: blur(1px))",
            "(backdrop-filter: blur(12px) saturate(1.4))",
            "(background-color:#1655bb)",
            "(background:red)",
            "(background-image:linear-gradient(red,blue))",
            "(background-image:repeating-linear-gradient(90deg,#18202a 0 8px,#586b83 8px 16px))",
            "(background-image:linear-gradient(90deg,color(srgb 1 0 0),blue))",
            "(background-image:radial-gradient(circle at left center,color(srgb 1 0 0),blue))",
            "(background-image:conic-gradient(red,blue))",
            "(background:repeating-conic-gradient(from 0.25turn at 35% center,currentColor 0 45deg, transparent 45deg 25%))",
            "(background:linear-gradient(90deg in srgb-linear,red,blue) repeat-x)",
            "(background-image:conic-gradient(in hsl longer hue,red 0,blue))",
            "(background-image:radial-gradient(in oklch increasing hue at 10% 20%,red,blue))",
            "(background-image:linear-gradient(in display-p3,red,blue))",
            "(background-image:linear-gradient(in a98-rgb,red,blue))",
            "(background-image:radial-gradient(in prophoto-rgb,red,blue))",
            "(background-image:conic-gradient(in rec2020,red,blue))",
            "(background-image:linear-gradient(red,20%,blue))",
            "(background-image:repeating-linear-gradient(red,12px,blue 40px))",
            "(background-image:radial-gradient(in srgb-linear,red,25%,blue))",
            "(background-image:conic-gradient(red 0deg, 15deg, blue 90deg))",
            "(gap:4px 8px)",
            "(border:2px solid #1681a8)",
            "(border-radius:8px)",
            "(width:20vw)",
            "(display:grid)",
            "(grid-template-columns:repeat(3,minmax(0,1fr)))",
            "(opacity:.7)",
            "(color:var(--x))",
            "(--theme-knob:test)",
        ] {
            assert!(selected(q), "expected {q}")
        }
        for q in [
            "(backdrop-filter:hue-rotate(32deg))",
            "(backdrop-filter:blur(1px) blur(2px))",
            "(backdrop-filter:blur(1em))",
            "(color:absolutely-not-a-color)",
            "(grid-template-columns:subgrid)",
            "(border-top-style:groove)",
            "(border-top-color:red)",
            "(border-style:dashed solid)",
            "(background-clip:text)",
            "(background-image:linear-gradient(red,20%,30%,blue))",
            "(background-image:linear-gradient(20%,red,blue))",
            "(background-image:linear-gradient(red,blue,20%))",
            "(background-image:conic-gradient(in srgb longer hue,red,blue))",
            "(background-image:linear-gradient(in srgb red,blue))",
            "(background-image:linear-gradient(red in oklab,blue))",
            "(background-image:linear-gradient(in srgb in hsl,red,blue))",
            "(background-image:linear-gradient(in --custom-profile,red,blue))",
            "(unknown-widget:solid)",
        ] {
            assert!(!selected(q), "unexpected {q}")
        }
    }
    #[test]
    fn supports_selector_requires_a_single_native_matchable_selector_and_preserves_unknown_logic() {
        for q in [
            "selector(.a > button:hover::before)",
            "selector(:has(> .b))",
            "not future-func(unknown)",
            "(future-func(x)) or (opacity:.4)",
            "not ((color:red) and (unknown:one))",
        ] {
            assert!(selected(q), "expected {q}")
        }
        for q in [
            "selector(::-webkit-scrollbar)",
            "selector(.a, .b)",
            "selector(:is(.a,:no-such-pseudoclass))",
            "not (backdrop-filter:blur(1px))",
            "(color:red) and (unknown:one)",
        ] {
            assert!(!selected(q), "unexpected {q}")
        }
    }
    #[test]
    fn supports_preserves_rule_order_layer_media_and_nested_declaration_specificity() {
        let s=NativeStylesheet::parse("@layer lo,hi;@layer hi{@supports (backdrop-filter:blur(1px)) and selector(button:hover){.parent,#never{& > button{color:#234567;@media(max-width:800px){color:#542310}}}}} @layer lo{@supports not (unknown:yes){button{color:red}}}").unwrap();
        let mut t = ElementTree::default();
        let p = t.push(Element::new("div", &["parent"]), None);
        let b = t.push(Element::new("button", &[]), Some(p));
        for (w, want) in [(820., "#234567"), (760., "#542310")] {
            assert_eq!(
                s.compute_with_environment(
                    &t,
                    b,
                    &IndexMap::new(),
                    Some(MediaEnvironment::viewport(w, 720.))
                )
                .patch
                .color,
                Color::parse(want)
            )
        }
    }
}
