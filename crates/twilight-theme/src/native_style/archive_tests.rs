use super::*;

#[test]
fn archive_titles_retain_source_clamp_at_both_container_widths() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    for (width, album_limit) in [(1162., "2"), (622., "1")] {
        let mut tree = ElementTree::default();
        let html = tree.push(Element::new("html", &[]), None);
        let archive = tree.push(
            Element::new("main", &["archive-home"])
                .attribute("data-v-te-archive-home", "").content_size(width, 800.),
            Some(html),
        );
        for (parent_class, tag, expected) in [
            ("archive-resume-copy", "h3", "2"),
            ("archive-album", "strong", album_limit),
        ] {
            let parent = tree.push(Element::new("div", &[parent_class]), Some(archive));
            let node = tree.push(
                Element::new(tag, &[]).attribute("data-v-te-archive-home", ""),
                Some(parent),
            );
            let style = sheet.compute(&tree, node, &defaults);
            assert_eq!(style.properties.get("display").map(String::as_str), Some("-webkit-box"));
            assert_eq!(style.properties.get("-webkit-line-clamp").map(String::as_str), Some(expected));
        }
    }
}

#[test]
fn authored_archive_clamp_accepts_valid_values_and_ignores_invalid_overrides() {
    let sheet = NativeStylesheet::parse(
        ".title{-webkit-line-clamp:var(--count);--count:3}\n\
         .invalid{-webkit-line-clamp:0}\n\
         .unlimited{-webkit-line-clamp:none}",
    ).unwrap();
    let mut tree = ElementTree::default();
    for (class, expected) in [("invalid", "3"), ("unlimited", "none")] {
        let node = tree.push(Element::new("h3", &["title", class]), None);
        let style = sheet.compute(&tree, node, &IndexMap::new());
        assert_eq!(style.authored_property("-webkit-line-clamp"), Some(expected));
    }
}

#[test]
fn archive_component_activation_invalidates_prefix_without_activating_home() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    let mut base = ElementTree::default();
    let html = base.push(Element::new("html", &[]), None);
    for (marker, class, property, expected) in [
        (
            "data-v-te-archive-home",
            "archive-home",
            "container-type",
            "inline-size",
        ),
        (
            "data-v-te-archive-artwork",
            "archive-artwork",
            "position",
            "relative",
        ),
    ] {
        let mut tree = base.clone();
        let node = tree.push(
            Element::new("div", &[class]).attribute(marker, ""),
            Some(html),
        );
        assert!(!sheet.preserves_computed_prefix(&base, &tree));
        let computed = sheet.compute(&tree, node, &defaults);
        assert_eq!(
            computed.properties.get(property).map(String::as_str),
            Some(expected)
        );
        assert!(!computed.variables.contains_key("--home-ink"));
        let mut unscoped = base.clone();
        let plain = unscoped.push(Element::new("div", &[class]), Some(html));
        assert!(sheet.preserves_computed_prefix(&base, &unscoped));
        assert!(
            !sheet
                .compute(&unscoped, plain, &defaults)
                .properties
                .contains_key(property)
        );
    }
}

#[test]
fn archive_local_variable_override_reaches_baseline_paint() {
    let sheet =
        NativeStylesheet::parse(".archive-home[data-v-te-archive-home] { --archive-ink: #b53a71 }")
            .unwrap();
    let mut tree = ElementTree::default();
    let html = tree.push(Element::new("html", &[]), None);
    let node = tree.push(
        Element::new("div", &["archive-home"]).attribute("data-v-te-archive-home", ""),
        Some(html),
    );
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    let computed = sheet.compute(&tree, node, &defaults);
    assert_eq!(computed.patch.color, Color::parse("#b53a71"));
}
