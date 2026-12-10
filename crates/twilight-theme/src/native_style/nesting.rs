//! Keep author CSS in its original spelling in the project. Lower only native
//! nesting for the selector engine, with the same CSS AST already used for parsing.
use lightningcss::{
    rules::CssRule,
    stylesheet::{PrinterOptions, StyleSheet},
    targets::{Features, Targets},
};

fn has_nested(rules: &[CssRule<'_>]) -> bool {
    rules.iter().any(|r| match r {
        CssRule::Style(s) => !s.rules.0.is_empty(),
        CssRule::LayerBlock(b) => has_nested(&b.rules.0),
        CssRule::Media(m) => has_nested(&m.rules.0),
        CssRule::Supports(s) => has_nested(&s.rules.0),
        CssRule::Container(c) => has_nested(&c.rules.0),
        _ => false,
    })
}
pub(super) fn lower(sheet: &StyleSheet<'_>) -> Result<Option<String>, String> {
    if !has_nested(&sheet.rules.0) {
        return Ok(None);
    }
    // The standard lowering encodes the maximum specificity of parent lists
    // with :is(), expands implicit descendants/combinators and preserves the
    // order of declarations that occur after nested conditions.
    sheet
        .to_css(PrinterOptions {
            targets: Targets {
                include: Features::Nesting,
                ..Default::default()
            },
            ..Default::default()
        })
        .map(|s| Some(s.code))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use crate::native_style::{Color, Element, ElementTree, MediaEnvironment, NativeStylesheet};
    use indexmap::IndexMap;
    fn tree(hover: bool) -> (ElementTree, usize) {
        let mut t = ElementTree::default();
        let h = t.push(Element::new("html", &[]), None);
        let p = t.push(Element::new("nav", &["tools"]), Some(h));
        let mut b = Element::new("button", &["item"]);
        b.state.hover = hover;
        let b = t.push(b, Some(p));
        (t, b)
    }
    #[test]
    fn nesting_parent_list_preserves_max_specificity_across_hover_states() {
        let s=NativeStylesheet::parse(".tools,#not-present{& > .item{color:#112233} & > .item:hover{color:#123456}} .tools .item:hover{color:red}").unwrap();
        assert!(!s.unsupported.contains("nested-style-rule"));
        let (t, b) = tree(false);
        assert_eq!(
            s.compute(&t, b, &IndexMap::new()).patch.color,
            Color::parse("#112233")
        );
        let (t, b) = tree(true);
        assert_eq!(
            s.compute(&t, b, &IndexMap::new()).patch.color,
            Color::parse("#123456")
        );
    }
    #[test]
    fn nesting_conditional_declarations_keep_order_layers_and_target() {
        let s=NativeStylesheet::parse("@layer author{.tools{.item{color:red; @media (max-width:800px){color:blue; &.item{opacity:.45}} color:green;}}} .other {opacity:.2}").unwrap();
        let (t, b) = tree(false);
        for (w, small) in [(760., true), (1000., false)] {
            let a = s.compute_with_environment(
                &t,
                b,
                &IndexMap::new(),
                Some(MediaEnvironment::viewport(w, 720.)),
            );
            assert_eq!(a.patch.color, Color::parse("green"));
            assert_eq!(a.patch.opacity, small.then_some(0.45));
        }
        let mut t = ElementTree::default();
        let b = t.push(Element::new("button", &["item"]), None);
        let a = s.compute(&t, b, &IndexMap::new());
        assert!(a.patch.opacity.is_none());
    }
    #[test]
    fn nesting_relative_sibling_subjects_and_keyframe_lookup() {
        let s=NativeStylesheet::parse(".item{& + &{animation:flash 250ms linear both; & > span{color:#123456}}}@keyframes flash{from{opacity:.25}to{opacity:.75}}").unwrap();
        let mut t = ElementTree::default();
        let p = t.push(Element::new("div", &[]), None);
        let a = t.push(Element::new("button", &["item"]), Some(p));
        let b = t.push(Element::new("button", &["item"]), Some(p));
        let n = t.push(Element::new("span", &[]), Some(b));
        assert!(s.compute(&t, a, &IndexMap::new()).animations.is_empty());
        let v = s.compute(&t, b, &IndexMap::new());
        assert_eq!(v.animations.len(), 1);
        assert_eq!(
            v.animations[0].sample(125., [1.; 2], [800., 600.]).opacity,
            Some(0.5)
        );
        assert_eq!(
            s.compute(&t, n, &IndexMap::new()).patch.color,
            Color::parse("#123456")
        );
    }
}
