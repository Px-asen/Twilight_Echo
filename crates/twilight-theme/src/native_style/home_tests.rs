use super::*;

fn home_tree() -> (ElementTree, usize, usize, usize) {
    let semantic = |tag: &str, classes: &[&str]| {
        Element::new(tag, classes).attribute("data-v-te-local-dashboard", "")
    };
    let mut tree = ElementTree::default();
    let html = tree.push(Element::new("html", &[]), None);
    let body = tree.push(Element::new("body", &[]), Some(html));
    let home = tree.push(semantic("div", &["home", "dashboard-wrapper"]), Some(body));
    let inner = tree.push(
        semantic("main", &["home-inner"]).content_size(1081.78125, 900.),
        Some(home),
    );
    let card = tree.push(semantic("section", &["feature-card"]), Some(inner));
    let hero = tree.push(semantic("div", &["hero-inner"]), Some(card));
    let copy = tree.push(semantic("div", &["hero-copy"]), Some(hero));
    let info = tree.push(semantic("div", &["hero-track-info"]), Some(copy));
    let title = tree.push(semantic("h2", &["hero-title"]), Some(info));
    (tree, card, copy, title)
}

#[test]
fn home_original_scoped_cascade_and_local_variables_reach_actual_patches() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("home_reference.json")).unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    for case in fixture.as_array().unwrap() {
        let sheet = NativeStylesheet::parse(case["css"].as_str().unwrap()).unwrap();
        let (mut tree, card, _, title) = home_tree();
        let inner=tree.nodes.iter_mut().find(|n|n.classes.iter().any(|v|v=="home-inner")).unwrap();
        inner.content_size=Some(ContainerSize {width:if case["name"]=="narrow-ancestry"{574.}else{1081.78125},height:900.});
        for (id, name) in [(card, "feature-card"), (title, "hero-title")] {
            let result = sheet.compute_with_environment(
                &tree,
                id,
                &defaults,
                Some(MediaEnvironment::viewport(1180., 760.)),
            );
            let expected = Color::parse(case["nodes"][name]["color"].as_str().unwrap()).unwrap();
            assert_eq!(
                result.properties.get("color").and_then(|v| Color::parse(v)),
                Some(expected),
                "{} {name}",
                case["name"]
            );
            if [
                "ancestor-and-tag",
                "variables",
                "local-variable",
                "narrow-ancestry",
            ]
            .contains(&case["name"].as_str().unwrap())
                && name == "hero-title"
            {
                assert_eq!(
                    result.patch.color,
                    Some(expected),
                    "local variables must paint, not only compute"
                );
            }
            if case["name"] == "normal-loses" {
                assert!(result.patch.color.is_none());
                assert!(result.patch.background.is_none());
            }
            if name == "feature-card" && case["name"] == "variables" {
                assert_eq!(result.patch.background, Color::parse("#e4eee8"));
                assert_eq!(result.patch.radii[0], Some(Length::Px(12.)));
                assert!(result.patch.background_image.is_some());
            }
            if name=="hero-title" {
                let font=case["nodes"][name]["font"].as_str().unwrap().trim_end_matches("px").parse::<f32>().unwrap();
                assert!((result.font_px-font).abs()<0.002,"{} sourcefont={font} native={}",case["name"],result.font_px);
                if case["name"]=="type-and-spacing" {
                    assert_eq!(result.patch.letter_spacing,Some(Length::Px(1.)));
                    assert_eq!(result.patch.line_height.as_deref(),Some("1.4"));
                }
            }
        }
    }
}

#[test]
fn component_variable_aliases_are_computed_where_declared() {
    let (tree, _, _, title) = home_tree();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    let sheet=NativeStylesheet::parse(".home{--home-ink:var(--local-ink)!important;--local-ink:#123456}.hero-copy{--local-ink:#654321}").unwrap();
    assert_eq!(
        sheet.compute(&tree, title, &defaults).patch.color,
        Color::parse("#123456")
    );
    let sheet = NativeStylesheet::parse(
        ".home{--home-ink:#123456!important}.hero-copy{--home-ink:inherit}",
    )
    .unwrap();
    assert_eq!(
        sheet.compute(&tree, title, &defaults).patch.color,
        Color::parse("#123456")
    );
}

#[test]
fn preview_reference_masks_keep_original_specificity_against_authored_colors() {
    let (mut tree,_,copy,_)=home_tree();
    tree.nodes.iter_mut().find(|e|e.classes.iter().any(|v|v=="home")).unwrap().attributes.insert("data-home-preview".into(),String::new());
    let metadata=tree.push(Element::new("p",&["hero-meta"]).attribute("data-v-te-local-dashboard",""),Some(copy));
    let mask=|class:&str|Element::new("span",&[class,"appearance-reference-masked"]).attribute("data-v-te-local-dashboard","");
    let audio=tree.push(mask("hero-audio-meta"),Some(metadata));
    let album=tree.push(mask("hero-album"),Some(metadata));
    let sheet=NativeStylesheet::parse(".home{--home-muted:#864467!important}.hero-audio-meta{color:#476591!important}.hero-meta .hero-album{color:#a06632!important}").unwrap();
    let defaults=crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    assert_eq!(sheet.compute(&tree,audio,&defaults).properties["color"],"#0000");
    assert_eq!(sheet.compute(&tree,album,&defaults).patch.color,Color::parse("#a06632"));
}

#[test]
fn home_controls_keep_root_action_palette_and_authored_layout() {
    let (mut tree, _, copy, _) = home_tree();
    let semantic = |tag, classes: &[&str]| Element::new(tag, classes).attribute("data-v-te-local-dashboard", "");
    let actions = tree.push(semantic("div", &["hero-actions"]), Some(copy));
    let play = tree.push(semantic("button", &["transport-button", "transport-play", "is-labelled"]), Some(actions));
    let title = tree.push(semantic("h2", &["empty-title"]).baseline("line-height", "1.18"), Some(copy));
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    let sheet = NativeStylesheet::parse(".home{--home-ink:#28564e!important;--home-card:#e4eee8!important}.home .hero-actions{gap:24px 18px!important}.home .empty-title{font-size:34px!important}").unwrap();
    let button = sheet.compute(&tree, play, &defaults);
    assert_eq!(Color::parse(&button.properties["background-color"]), Color::parse(&defaults["--te-neutral-900"]));
    assert_eq!(Color::parse(&button.properties["color"]), Color::parse(&defaults["--te-neutral-50"]));
    assert_eq!(sheet.compute(&tree, actions, &defaults).patch.gap, [Some(Length::Px(24.)), Some(Length::Px(18.))]);
    assert_eq!(sheet.compute(&tree, title, &defaults).patch.line_height.as_deref(), Some("1.18"));
    let sheet = NativeStylesheet::parse(":root{--te-home-action-surface:#365e75}.home{--home-ink:#28564e!important}").unwrap();
    assert_eq!(Color::parse(&sheet.compute(&tree, play, &defaults).properties["background-color"]), Color::parse("#365e75"));
}
