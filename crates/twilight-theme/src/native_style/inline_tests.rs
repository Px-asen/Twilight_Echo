use super::*;

#[test]
fn inline_custom_properties_resolve_before_consumers_and_keep_author_importance() {
    for (important, expected, authored) in [("", "#123456", false), ("!important", "#abcdef", true)]
    {
        let sheet = NativeStylesheet::parse(&format!(
            ".row{{--ink:#abcdef{important};color:var(--ink)}}.text{{background:var(--ink)}}"
        ))
        .unwrap();
        let mut tree = ElementTree::default();
        let row = tree.push(
            Element::new("button", &["row"]).inline("--ink", "#123456"),
            None,
        );
        let text = tree.push(Element::new("span", &["text"]), Some(row));
        let parent = sheet.compute(&tree, row, &IndexMap::new());
        let child = sheet.compute(&tree, text, &IndexMap::new());
        assert_eq!(parent.patch.color, Color::parse(expected));
        assert_eq!(child.patch.background, Color::parse(expected));
        assert_eq!(parent.authored_variables.contains("--ink"), authored);
        assert!(!parent.properties.contains_key("--ink"));
    }
}

#[test]
fn inline_custom_aliases_are_frozen_at_the_declaring_element() {
    let sheet = NativeStylesheet::parse(
        ".child{--ink:#654321;color:var(--alias);background:var(--ink)}.sibling{color:var(--ink,#abcdef)}"
    ).unwrap();
    let mut tree = ElementTree::default();
    let root = tree.push(Element::new("div", &[]), None);
    let row = tree.push(
        Element::new("button", &["row"])
            .inline("--ink", "#123456")
            .inline("--alias", "var(--ink)"),
        Some(root),
    );
    let child = tree.push(Element::new("span", &["child"]), Some(row));
    let sibling = tree.push(Element::new("div", &["sibling"]), Some(root));
    let child = sheet.compute(&tree, child, &IndexMap::new());
    assert_eq!(child.patch.color, Color::parse("#123456"));
    assert_eq!(child.patch.background, Color::parse("#654321"));
    assert_eq!(
        sheet.compute(&tree, sibling, &IndexMap::new()).patch.color,
        Color::parse("#abcdef")
    );
}

#[test]
fn inline_custom_cycles_and_keywords_keep_css_fallback_semantics() {
    let sheet = NativeStylesheet::parse(
        ".root{--ink:#123456}.row{color:var(--a,#abcdef);background:var(--ink,#fedcba)}",
    )
    .unwrap();
    for (keyword, expected) in [
        ("inherit", "#123456"),
        ("unset", "#123456"),
        ("initial", "#fedcba"),
    ] {
        let mut tree = ElementTree::default();
        let root = tree.push(Element::new("div", &["root"]), None);
        let row = tree.push(
            Element::new("div", &["row"])
                .inline("--a", "var(--b)")
                .inline("--b", "var(--a)")
                .inline("--ink", keyword),
            Some(root),
        );
        let result = sheet.compute(&tree, row, &IndexMap::new());
        assert_eq!(result.patch.color, Color::parse("#abcdef"));
        assert_eq!(result.patch.background, Color::parse(expected));
        assert!(!result.variables.contains_key("--a") && !result.variables.contains_key("--b"));
    }
}

#[test]
fn inline_custom_native_settings_do_not_repaint_from_a_losing_author_rule() {
    let marker =
        |tag, classes: &[&str]| Element::new(tag, classes).attribute("data-v-te-playing-music", "");
    for (css, patched) in [
        (".cover-meta{--te-playback-track-title:#abcdef}", None),
        (
            ".cover-meta{--te-playback-track-title:#abcdef!important}",
            Color::parse("#abcdef"),
        ),
        (
            ".playing-music{--setting-ink:#abcdef}.cover-meta{--unused:0}",
            Color::parse("#abcdef"),
        ),
    ] {
        let sheet = NativeStylesheet::parse(css).unwrap();
        let mut tree = ElementTree::default();
        let root = tree.push(marker("div", &["playing-music"]), None);
        let value = if css.contains("--setting-ink") {
            "var(--setting-ink)"
        } else {
            "#123456"
        };
        let meta = tree.push(
            marker("div", &["cover-meta"]).inline("--te-playback-track-title", value),
            Some(root),
        );
        let title = tree.push(marker("h1", &["track-title"]), Some(meta));
        let result = sheet.compute(&tree, title, &IndexMap::new());
        assert_eq!(result.patch.color, patched, "{css}");
        assert_eq!(
            Color::parse(&result.properties["color"]),
            patched.or_else(|| Color::parse("#123456"))
        );
    }
}
