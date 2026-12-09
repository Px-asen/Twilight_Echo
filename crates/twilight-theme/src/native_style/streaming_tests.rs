use super::*;

#[test]
fn streaming_baseline_uses_real_component_markers_and_keeps_cover_only_tree_inactive() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    let mut base = ElementTree::default();
    let html = base.push(Element::new("html", &[]), None);
    for (marker, class, property, expected) in [
        (
            "data-v-te-streaming-page",
            "streaming-page",
            "position",
            "fixed",
        ),
        (
            "data-v-te-provider-music-home",
            "music-home",
            "padding-bottom",
            "28px",
        ),
        (
            "data-v-te-streaming-detail-stage",
            "detail-stage",
            "row-gap",
            "22px",
        ),
    ] {
        let mut tree = base.clone();
        let node = tree.push(
            Element::new("div", &[class]).attribute(marker, ""),
            Some(html),
        );
        assert!(!sheet.preserves_computed_prefix(&base, &tree));
        assert_eq!(
            sheet
                .compute(&tree, node, &defaults)
                .properties
                .get(property)
                .map(String::as_str),
            Some(expected),
            "{class}"
        );
    }
    let mut cover = base.clone();
    cover.push(Element::new("img", &["cover-img"]), Some(html));
    assert!(sheet.preserves_computed_prefix(&base, &cover));
}

#[test]
fn provider_local_color_and_detail_stage_color_are_independent() {
    let sheet = NativeStylesheet::parse(
        ".music-home[data-v-te-provider-music-home] { --music-hero-text: #d03871 }",
    )
    .unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    let mut tree = ElementTree::default();
    let html = tree.push(Element::new("html", &[]), None);
    let home = tree.push(
        Element::new("div", &["music-home"]).attribute("data-v-te-provider-music-home", ""),
        Some(html),
    );
    let hero = tree.push(
        Element::new("section", &["music-hero"]).attribute("data-v-te-provider-music-home", ""),
        Some(home),
    );
    let detail = tree.push(
        Element::new("section", &["detail-stage"])
            .attribute("data-v-te-streaming-detail-stage", ""),
        Some(html),
    );
    assert_eq!(
        sheet.compute(&tree, hero, &defaults).patch.color,
        Color::parse("#d03871")
    );
    let stage = sheet.compute(&tree, detail, &defaults);
    assert_eq!(
        stage.properties.get("color").and_then(|v| Color::parse(v)),
        Color::parse("#1c1917")
    );
    assert!(!stage.variables.contains_key("--music-hero-text"));
}

#[test]
fn detail_actions_inherit_original_global_control_dimensions() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    let mut tree = ElementTree::default();
    let html = tree.push(Element::new("html", &[]), None);
    let detail = tree.push(
        Element::new("section", &["detail-stage"])
            .attribute("data-v-te-streaming-detail-stage", ""),
        Some(html),
    );
    let button = tree.push(
        Element::new("button", &["stage-btn", "stage-btn-primary"])
            .attribute("data-v-te-streaming-detail-stage", ""),
        Some(detail),
    );
    let style = sheet.compute(&tree, button, &defaults);
    for (property, expected) in [
        ("min-height", "40px"),
        ("padding-left", "18px"),
        ("padding-right", "18px"),
        ("column-gap", "8px"),
        ("border-top-left-radius", "999px"),
        ("font-weight", "700"),
        ("border-top-width", "1px"),
        ("border-top-style", "solid"),
    ] {
        assert_eq!(
            style.properties.get(property).map(String::as_str),
            Some(expected),
            "{property}: original global controls must reach both live and workshop buttons"
        );
    }
}
