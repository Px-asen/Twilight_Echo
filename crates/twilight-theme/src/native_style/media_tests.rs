use super::*;

#[test]
fn media_preferences_select_root_tokens_and_descendants_without_guessing_unknowns() {
    let sheet = NativeStylesheet::parse(r#"
        :root { --ink:#112233; --duration:2s }
        @media (prefers-color-scheme:dark) { :root { --ink:#aabbcc } }
        @media (prefers-reduced-motion:reduce) { :root { --duration:0s } }
        @media not (prefers-reduced-motion:reduce) { :root { --animated:yes } }
        @media (prefers-reduced-motion:no-preference) and (prefers-color-scheme:light) { :root { --ordinary:yes } }
        button { color:var(--ink); transition-duration:var(--duration) }
    "#).unwrap();
    assert!(sheet.unsupported.is_empty(), "{:?}", sheet.unsupported);
    let mut tree = ElementTree::default();
    let html = tree.push(Element::new("html", &[]), None);
    let button = tree.push(Element::new("button", &[]), Some(html));
    let viewport = MediaEnvironment::viewport(800., 600.);
    for (environment, ink, duration, animated, ordinary) in [
        (viewport, [17,34,51,255], "2s", false, false),
        (viewport.with_preferences(false,false), [17,34,51,255], "2s", true, true),
        (viewport.with_preferences(true,true), [170,187,204,255], "0s", false, false),
        (viewport.with_preferences(false,true), [170,187,204,255], "2s", true, false),
    ] {
        let root = sheet.root_style_with_environment(crate::ThemeTone::PureWhite, &IndexMap::new(), &IndexMap::new(), Some(environment));
        assert_eq!(root.variables.contains_key("--animated"), animated);
        assert_eq!(root.variables.contains_key("--ordinary"), ordinary);
        let child = sheet.compute_with_environment(&tree, button, &IndexMap::new(), Some(environment));
        assert_eq!(child.patch.color, Some(Color::Rgba(ink)));
        assert_eq!(child.properties["transition-duration"], duration);
    }
}

#[test]
fn primary_pointer_rules_require_the_supplied_document_capabilities() {
    let sheet = NativeStylesheet::parse("@media(hover:hover) and (pointer:fine){:root{--mouse:yes}}@media(hover:none) and (pointer:coarse){:root{--touch:yes}}").unwrap();
    for (environment, mouse, touch) in [
        (MediaEnvironment::viewport(640., 760.), false, false),
        (MediaEnvironment::viewport(640., 760.).with_pointer(true, true), true, false),
        (MediaEnvironment::viewport(640., 760.).with_pointer(false, false), false, true),
    ] {
        let root = sheet.root_style_with_environment(crate::ThemeTone::PureWhite, &IndexMap::new(), &IndexMap::new(), Some(environment));
        assert_eq!(root.variables.contains_key("--mouse"), mouse);
        assert_eq!(root.variables.contains_key("--touch"), touch);
    }
}

fn root(sheet: &NativeStylesheet, width: f32, height: f32) -> ComputedStyle {
    sheet.root_style_with_environment(
        crate::ThemeTone::PureWhite,
        &IndexMap::new(),
        &IndexMap::new(),
        Some(MediaEnvironment::viewport(width, height)),
    )
}
fn matches(query: &str, width: f32, height: f32) -> bool {
    let sheet = NativeStylesheet::parse(&format!("@media {query}{{:root{{--hit:yes}}}}")).unwrap();
    root(&sheet, width, height).variables.contains_key("--hit")
}

#[test]
fn media_width_height_ranges_include_only_their_declared_endpoints() {
    for (query, width, height, expected) in [
        ("(max-width:800px)", 800., 760., true),
        ("(max-width:800px)", 800.25, 760., false),
        ("(min-width:800px)", 800., 760., true),
        ("(width:800px)", 800., 760., true),
        ("(width:800px)", 801., 760., false),
        ("(800px > width)", 799., 760., true),
        ("(600px < width <= 800px)", 600., 760., false),
        ("(600px < width <= 800px)", 800., 760., true),
        ("(800px >= width > 600px)", 800., 760., true),
        ("(800px >= width > 600px)", 600., 760., false),
        ("(min-height:760px)", 800., 760., true),
        ("(max-height:760px)", 800., 761., false),
        ("(height)", 800., 0., false),
        ("(width)", 1., 760., true),
    ] {
        assert_eq!(
            matches(query, width, height),
            expected,
            "{query} at {width}x{height}"
        );
    }
}

#[test]
fn media_orientation_aspect_ratio_and_boolean_logic_follow_source_viewport() {
    for (query, width, height, expected) in [
        ("(orientation:portrait)", 640., 760., true),
        ("(orientation:portrait)", 760., 760., true),
        ("(orientation:landscape)", 760., 760., false),
        ("(orientation:landscape)", 1180., 760., true),
        ("(aspect-ratio:16/9)", 1600., 900., true),
        ("(min-aspect-ratio:16/9)", 1600., 1000., false),
        ("screen and (width < 800px)", 640., 760., true),
        ("only screen and (width < 800px)", 640., 760., true),
        ("print", 640., 760., false),
        ("not print", 640., 760., true),
        ("not screen and (width < 800px)", 640., 760., false),
        ("not screen and (width < 800px)", 1180., 760., true),
        ("(width < 800px), (width >= 1400px)", 1600., 760., true),
        ("(width < 800px) or (height > 900px)", 1180., 1000., true),
        (
            "((width < 800px) or (width >= 1400px)) and (height >= 760px)",
            1600.,
            760.,
            true,
        ),
        (
            "not ((width < 800px) or (height > 900px))",
            1180.,
            760.,
            true,
        ),
    ] {
        assert_eq!(
            matches(query, width, height),
            expected,
            "{query} at {width}x{height}"
        );
    }
}

#[test]
fn media_relative_units_use_initial_font_and_dimension_math() {
    for query in [
        "(width >= 50em)",
        "(width >= 50rem)",
        "(width >= 8.333333in)",
        "(width >= calc(40rem + 160px))",
        "(width >= min(900px, 50em))",
    ] {
        let sheet = NativeStylesheet::parse(&format!(
            ":root{{font-size:80px}}@media {query}{{:root{{--hit:yes}}}}"
        ))
        .unwrap();
        assert!(
            root(&sheet, 800., 760.).variables.contains_key("--hit"),
            "{query}"
        );
        assert!(
            !root(&sheet, 799., 760.).variables.contains_key("--hit"),
            "{query}"
        );
    }
    assert!(matches("(width >= 100vh)", 800., 760.));
    assert!(!matches("(width >= 100vh)", 640., 760.));
}

#[test]
fn media_nesting_layers_source_order_and_root_inheritance_are_preserved() {
    let css = r#"
      @layer early,late;
      :root{--tone:#112233}
      @media (width < 800px) {
        @media (height >= 760px) {:root{--tone:#445566}}
      }
      @layer early { @media screen {button{color:red!important;background-color:red}} }
      @media screen { @layer late {button{color:blue!important;background-color:blue}} }
      button{border-color:var(--tone)}
      @media (width >= 1400px){button{background-color:green}}
      @media (width >= 1400px){button{background-color:yellow}}
    "#;
    let sheet = NativeStylesheet::parse(css).unwrap();
    let mut tree = ElementTree::default();
    let html = tree.push(Element::new("html", &[]), None);
    let button = tree.push(Element::new("button", &[]), Some(html));
    let compute = |width, height| {
        sheet.compute_with_environment(
            &tree,
            button,
            &IndexMap::new(),
            Some(MediaEnvironment::viewport(width, height)),
        )
    };
    let narrow = compute(640., 760.);
    assert_eq!(narrow.patch.color, Some(Color::Rgba([255, 0, 0, 255])));
    assert_eq!(narrow.patch.background, Some(Color::Rgba([0, 0, 255, 255])));
    assert_eq!(narrow.variables["--tone"], "#456");
    assert_eq!(compute(640., 700.).variables["--tone"], "#123");
    assert_eq!(
        compute(1600., 760.).patch.background,
        Some(Color::Rgba([255, 255, 0, 255]))
    );
    assert_eq!(
        compute(640., 760.),
        narrow,
        "resizing back must recompute the same cascade"
    );
}

#[test]
fn media_unknown_capabilities_are_diagnosed_and_do_not_become_true_by_negation() {
    let sheet=NativeStylesheet::parse("@media not (prefers-color-scheme:dark){:root{--bad:yes}} @media (width>900px) or (made-up:yes){:root{--good:yes}}").unwrap();
    assert!(
        sheet
            .unsupported
            .iter()
            .any(|v| v.starts_with("media-feature:"))
    );
    let wide = root(&sheet, 1180., 760.);
    assert!(!wide.variables.contains_key("--bad"));
    assert!(wide.variables.contains_key("--good"));
    let narrow = root(&sheet, 640., 760.);
    assert!(!narrow.variables.contains_key("--good"));
    assert!(
        sheet
            .root_style(
                crate::ThemeTone::PureWhite,
                &IndexMap::new(),
                &IndexMap::new()
            )
            .variables
            .is_empty(),
        "absent viewport must not become a fictitious zero-width window"
    );
}
