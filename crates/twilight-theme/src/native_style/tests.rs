use super::*;
use serde_json::Value;

#[test]
fn large_inline_images_stay_in_the_stylesheet_not_in_inherited_properties() {
    let image = format!("data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB{}", "A".repeat(65536));
    let css = format!("html {{ --art: url('{image}'); --small: url('data:image/png;base64,aBC='); }}
        .hero {{ background-image: var(--art); }} /* url('{image}') */");
    let sheet = NativeStylesheet::parse(&css).unwrap();
    assert_eq!(sheet.inline_image("te-inline:0"), Some(image.as_str()));
    assert!(sheet.inline_image("te-inline:1").is_none());
    let mut tree = ElementTree::default();
    let parent = tree.push(Element::new("html", &[]), None);
    let mut cache = ComputedStyleCache::new();
    for _ in 0..100 {
        let child = tree.push(Element::new("div", &["hero"]), Some(parent));
        let style = sheet.compute_shared_with_cache(&tree, child, &IndexMap::new(), None, &mut cache);
        assert!(style.variables["--art"].len() < 64);
        assert!(style.variables["--small"].contains("data:image/png"));
        assert_eq!(style.patch.background_layers.as_ref().unwrap()[0].image,
            BackgroundImage::Url("te-inline:0".into()));
    }
}

#[test]
fn shared_cache_returns_the_same_leaf_and_ancestors_as_the_owned_cascade() {
    use std::sync::Arc;
    let sheet = NativeStylesheet::parse(
        ".panel { --ink: #123456; container-type: inline-size }\
         .panel:has(.chosen) { --ink: #654321 }\
         @container (min-width: 300px) { .chosen { color: var(--ink) } }\
         .chosen::before { content: 'a'; color: inherit }",
    )
    .unwrap();
    let mut tree = ElementTree::default();
    let panel = tree.push(Element::new("div", &["panel"]).content_size(400., 100.), None);
    let chosen = tree.push(Element::new("span", &["chosen"]), Some(panel));
    let pseudo = tree.push(Element::pseudo(PseudoElement::Before), Some(chosen));
    let defaults = IndexMap::from([("--base".into(), "1px".into())]);
    let env = Some(MediaEnvironment::viewport(1280., 720.));
    let mut cache = ComputedStyleCache::new();
    let first = sheet.compute_shared_with_cache(&tree, chosen, &defaults, env, &mut cache);
    assert!(Arc::ptr_eq(&first, &cache[&chosen]));
    assert_eq!(first.patch.color, Color::parse("#654321"));
    let parent = cache[&panel].clone();
    let generated = sheet.compute_shared_with_cache(&tree, pseudo, &defaults, env, &mut cache);
    assert_eq!(generated.patch.color, first.patch.color);
    assert!(Arc::ptr_eq(&parent.variables, &first.variables));
    assert!(Arc::ptr_eq(&first.variables, &generated.variables));
    for (node, expected) in [(panel, parent), (chosen, first), (pseudo, generated)] {
        let hit = sheet.compute_shared_with_cache(&tree, node, &defaults, env, &mut cache);
        assert!(Arc::ptr_eq(&hit, &expected));
        assert_eq!(*hit, sheet.compute_with_environment(&tree, node, &defaults, env));
        let mut owned = sheet.compute_with_cache(&tree, node, &defaults, env, &mut cache);
        assert_eq!(owned, *hit);
        Arc::make_mut(&mut owned.variables).clear();
        assert_eq!(cache[&node].variables["--base"], "1px");
    }
}

#[test]
fn literal_longhands_are_reused_without_freezing_variables_or_inheritance() {
    let sheet = NativeStylesheet::parse(
        ".parent { color: var(--ink) } .child { color: inherit; margin: 1px 2px 3px 4px; width: var(--size) }",
    ).unwrap();
    let cold = sheet.clone();
    let mut tree = ElementTree::default();
    let parent = tree.push(Element::new("div", &["parent"]), None);
    let child = tree.push(Element::new("div", &["child"]), Some(parent));
    for (ink, size) in [("#123456", "10px"), ("#654321", "20px")] {
        let defaults = IndexMap::from([
            ("--ink".into(), ink.into()),
            ("--size".into(), size.into()),
        ]);
        let style = sheet.compute_with_environment(&tree, child, &defaults, None);
        assert_eq!(style.patch.color, Color::parse(ink));
        assert_eq!(style.properties["width"], size);
        for (side, expected) in [("top", "1px"), ("right", "2px"), ("bottom", "3px"), ("left", "4px")] {
            assert_eq!(style.properties[&format!("margin-{side}")], expected);
        }
    }
    assert!(sheet.rules.iter().flat_map(|r| &r.declarations)
        .any(|d| d.property == "margin" && d.targets.iter().all(|t| t.literal.get().is_some())));
    assert_eq!(sheet, cold);
}

#[test]
fn rule_candidates_keep_every_matching_arm_in_source_order() {
    let sheet = NativeStylesheet::parse(
        r#"
        * { --any: yes }
        div { --tag: yes }
        .stack > #anchor, .chip, .tag { --group: win }
        .chip.tag { --group: lose }
        .chip, [data-free] { --fallback: yes }
        :is(.chip, .tag):not(.muted) { --is: yes }
        .stack:has(> .chip) { --has: yes }
        .chip + div { --adjacent: yes }
        .tag::before { content: "" }
        .chip { --order: old }
        .chip { --order: new }
        "#,
    )
    .unwrap();
    let mut tree = ElementTree::default();
    let parent = tree.push(Element::new("section", &["stack"]), None);
    let mut anchor = Element::new("DIV", &["chip", "tag"]);
    anchor.id = "anchor".into();
    let anchor = tree.push(anchor, Some(parent));
    tree.push(Element::new("div", &[]).attribute("data-free", ""), Some(parent));
    tree.push(Element::pseudo(PseudoElement::Before), Some(anchor));
    tree.index_observed_tree();

    for (node, element) in tree.nodes.iter().enumerate() {
        let candidates = sheet.rule_index.candidates(element);
        assert!(candidates.windows(2).all(|pair| pair[0] < pair[1]));
        for (rule_id, rule) in sheet.rules.iter().enumerate() {
            if rule.selectors.iter().any(|s| s.matches(&tree, node)) {
                assert!(candidates.binary_search(&rule_id).is_ok(), "rule {rule_id}, node {node}");
            }
        }
    }
    let style = sheet.compute(&tree, anchor, &IndexMap::new());
    assert_eq!(style.variables["--group"], "win");
    assert_eq!(style.variables["--order"], "new");
    assert_eq!(style.variables["--tag"], "yes");
}

#[test]
fn appending_any_streaming_marker_invalidates_an_inactive_baseline() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let mut before = ElementTree::default();
    let root = before.push(Element::new("html", &[]), None);
    for marker in [
        "data-v-te-streaming-home",
        "data-v-te-streaming-loading-stage",
        "data-v-te-streaming-search",
        "data-v-te-streaming-page",
    ] {
        let mut after = before.clone();
        after.push(Element::new("div", &[]).attribute(marker, ""), Some(root));
        assert!(!sheet.preserves_computed_prefix(&before, &after), "{marker}");
        let mut appended = after.clone();
        appended.push(Element::new("div", &[]).attribute(marker, ""), Some(root));
        assert!(sheet.preserves_computed_prefix(&after, &appended), "{marker}");
    }
}

#[test]
fn radial_backgrounds_keep_origin_shape_repetition_and_all_stops() {
    let patch = StylePatch::background("radial-gradient(at 84% 30%, #3f5d9e, transparent 75%), repeating-radial-gradient(circle, #18202a 0px 3px, #364552 4px 5px)").unwrap();
    let layers = patch.background_layers.unwrap();
    assert_eq!(layers.len(), 2);
    let BackgroundImage::Radial { circle, center, stops, repeating, .. } = &layers[0].image else { panic!("radial layer missing") };
    assert!(!circle && !repeating);
    assert_eq!(center[0].value, Length::Percent(84.));
    assert_eq!(center[1].value, Length::Percent(30.));
    assert_eq!(stops.last().unwrap().position, Some(Length::Percent(75.)));
    let BackgroundImage::Radial { circle, stops, repeating, .. } = &layers[1].image else { panic!("record rings missing") };
    assert!(*circle && *repeating);
    assert_eq!(stops.iter().map(|s|s.position).collect::<Vec<_>>(), vec![Some(Length::Px(0.)),Some(Length::Px(3.)),Some(Length::Px(4.)),Some(Length::Px(5.))]);
}

#[test]
fn saved_live_trial_compiled_css_resolves_root_tokens_with_runtime_defaults() {
    // Exact project persisted by the failed native-r2 run, before trial.
    let project: crate::WorkshopProject =
        serde_json::from_str(include_str!("live_trial_project.json")).unwrap();
    let compiled = crate::compile_workshop_theme(&project).unwrap();
    let sheet = NativeStylesheet::parse(&compiled.css).unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    let root = sheet.root_style(crate::ThemeTone::PureWhite, &defaults, &IndexMap::new());
    assert_eq!(
        root.theme_tokens().get("surface.app").map(String::as_str),
        Some("#123456"),
        "compiled: {}\nroot: {root:?}",
        compiled.css
    );
}

#[test]
fn only_authored_root_winners_update_palette_tokens() {
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
        crate::ThemeTone::PureWhite,
    ));
    for css in [
        ":root{--te-primary-500:#123456}",
        ":root{--te-accent:#123456}",
    ] {
        let root = NativeStylesheet::parse(css).unwrap().root_style(
            crate::ThemeTone::PureWhite,
            &defaults,
            &IndexMap::new(),
        );
        assert_eq!(
            root.theme_tokens(),
            IndexMap::<String, String>::from([("color.primary.500".into(), "#123456".into())])
        );
    }
}

#[test]
fn token_boundaries_remain_separate_and_quoted_literals_remain_intact() {
    assert_eq!(
        value::without_substitution_boundaries("/**//**/#123456/**//**/"),
        "  #123456  "
    );
    assert_eq!(
        value::without_substitution_boundaries("/**/10/**/px"),
        " 10 px"
    );
    assert_eq!(
        value::without_substitution_boundaries("'A/**/B'"),
        "'A/**/B'"
    );
    assert_eq!(
        value::without_substitution_boundaries("\"A\\\"/**/B\""),
        "\"A\\\"/**/B\""
    );
    let sheet = NativeStylesheet::parse(":root{--n:10;--te-card-radius:var(--n)px}").unwrap();
    assert!(
        sheet
            .root_style(
                crate::ThemeTone::PureWhite,
                &IndexMap::new(),
                &IndexMap::new()
            )
            .theme_tokens()
            .is_empty()
    );
}

fn tree(tone: &str) -> (ElementTree, BTreeMap<&'static str, usize>) {
    let mut tree = ElementTree::default();
    let mut nodes = BTreeMap::new();
    let html = tree.push(
        Element::new("html", &[]).attribute("data-theme", tone),
        None,
    );
    let body = tree.push(Element::new("body", &[]), Some(html));
    let shell = tree.push(Element::new("div", &["app-shell"]), Some(body));
    let page = tree.push(Element::new("section", &["settings-page"]), Some(shell));
    let card = tree.push(Element::new("div", &["settings-section"]), Some(page));
    let primary = tree.push(Element::new("button", &["primary-button"]), Some(card));
    let disabled = tree.push(Element::new("button", &[]), Some(card));
    tree.nodes[disabled].state.disabled = true;
    let input = tree.push(Element::new("input", &[]), Some(card));
    let sibling = tree.push(Element::new("section", &["song-list"]), Some(shell));
    let player = tree.push(Element::new("div", &["player-bar"]), Some(shell));
    nodes.extend([
        ("root", html),
        ("shell", shell),
        ("card", card),
        ("primary", primary),
        ("disabled", disabled),
        ("input", input),
        ("sibling", sibling),
        ("player", player),
    ]);
    (tree, nodes)
}

#[test]
fn original_compiler_and_chromium_computed_values_are_native_inputs() {
    // Captured by gpui-native-css-reference.cjs with the original compiler and
    // original settings markup in hidden Electron, never authored native outputs.
    let cases: Vec<Value> = serde_json::from_str(include_str!("reference_cases.json")).unwrap();
    let (tree, nodes) = tree("dark");
    let defaults = IndexMap::new();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let project: crate::WorkshopProject =
            serde_json::from_value(case["project"].clone()).unwrap();
        let compiled = crate::compile_workshop_theme(&project).unwrap();
        // Both compiler outputs should produce the original browser result.
        for css in [
            case["compiled"]["css"].as_str().unwrap(),
            compiled.css.as_str(),
        ] {
            let sheet = NativeStylesheet::parse(css).unwrap();
            for (key, expectations) in case["expected"].as_object().unwrap() {
                let style = sheet.compute(&tree, nodes[key.as_str()], &defaults);
                for (property, expected) in expectations.as_object().unwrap() {
                    let expected = expected.as_str().unwrap();
                    let css_name = match property.as_str() {
                        "backgroundColor" => "background-color",
                        "borderTopWidth" => "border-top-width",
                        "borderTopLeftRadius" => "border-top-left-radius",
                        "paddingTop" => "padding-top",
                        value => value,
                    };
                    let actual = style
                        .properties
                        .get(css_name)
                        .unwrap_or_else(|| panic!("{name} {key}.{property} missing: {style:?}"));
                    if property.to_ascii_lowercase().ends_with("color") {
                        assert_eq!(
                            Color::parse(actual),
                            Color::parse(expected),
                            "{name} {key}.{property}: {actual} vs {expected}"
                        );
                    } else if property == "opacity" {
                        assert_eq!(
                            actual.parse::<f32>().unwrap(),
                            expected.parse::<f32>().unwrap(),
                            "{name} {key}.{property}"
                        );
                    } else {
                        assert_eq!(
                            Length::parse(actual),
                            Length::parse(expected),
                            "{name} {key}.{property}: {actual}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn invalid_winner_does_not_restore_old_declaration_or_inherit_cycle() {
    let sheet = NativeStylesheet::parse(":root{--a:var(--b,red);--b:var(--a,blue);--te-app-bg:red;--te-app-bg:var(--missing);--n:10}.settings-section{background:red;background:var(--te-app-bg,#abcdef);width:var(--n)px}").unwrap();
    let (tree, nodes) = tree("dark");
    let mut defaults = IndexMap::new();
    defaults.insert("--a".into(), "green".into());
    let root = sheet.compute(&tree, nodes["root"], &defaults);
    assert!(!root.variables.contains_key("--a"));
    assert!(!root.variables.contains_key("--b"));
    assert!(!root.variables.contains_key("--te-app-bg"));
    let card = sheet.compute(&tree, nodes["card"], &defaults);
    assert_eq!(
        card.patch.background,
        Some(Color::Rgba([171, 205, 239, 255]))
    );
    assert_eq!(card.patch.width, Some(Length::Auto));
}

#[test]
fn descendant_variables_are_local_and_inherited_values_remain_computed() {
    let sheet = NativeStylesheet::parse(":root{--a:#112233;--b:var(--a)}.settings-section{--a:#445566;background:var(--b);color:var(--a)}.song-list{background:var(--a)}").unwrap();
    let (tree, nodes) = tree("dark");
    let card = sheet.compute(&tree, nodes["card"], &IndexMap::new());
    let sibling = sheet.compute(&tree, nodes["sibling"], &IndexMap::new());
    assert_eq!(card.patch.background, Some(Color::Rgba([17, 34, 51, 255])));
    assert_eq!(card.patch.color, Some(Color::Rgba([68, 85, 102, 255])));
    assert_eq!(
        sibling.patch.background,
        Some(Color::Rgba([17, 34, 51, 255]))
    );
}

#[test]
fn classes_child_is_where_has_and_actual_states_do_not_leak() {
    let sheet = NativeStylesheet::parse("body:has(.app-shell){--body:#123456}.settings-page > :is(.settings-section,.other){background:var(--body)} :where(.settings-page) button{color:red}button{color:blue}button:not(:disabled):hover{background:#7152a3}button:disabled{opacity:.35}").unwrap();
    let (mut tree, nodes) = tree("dark");
    let defaults = IndexMap::new();
    let card = sheet.compute(&tree, nodes["card"], &defaults);
    assert_eq!(card.patch.background, Some(Color::Rgba([18, 52, 86, 255])));
    tree.nodes[nodes["primary"]].state.hover = true;
    let button = sheet.compute(&tree, nodes["primary"], &defaults);
    assert_eq!(
        button.patch.background,
        Some(Color::Rgba([113, 82, 163, 255]))
    );
    assert_eq!(button.patch.color, Some(Color::Rgba([0, 0, 255, 255])));
    let disabled = sheet.compute(&tree, nodes["disabled"], &defaults);
    assert_eq!(disabled.patch.opacity, Some(0.35));
    assert_eq!(disabled.patch.background, None);
}

#[test]
fn shorthand_order_and_invalid_specified_values_follow_css() {
    let sheet = NativeStylesheet::parse(".settings-section{border:3px solid #123456;border-left-color:#abcdef;padding:4px 8px;padding-left:12px;background:#112233;background:nonsense}").unwrap();
    let (tree, nodes) = tree("dark");
    let card = sheet.compute(&tree, nodes["card"], &IndexMap::new());
    assert_eq!(
        card.patch.border_colors[0],
        Some(Color::Rgba([18, 52, 86, 255]))
    );
    assert_eq!(
        card.patch.border_colors[3],
        Some(Color::Rgba([171, 205, 239, 255]))
    );
    assert_eq!(card.patch.border_widths, [Some(Length::Px(3.)); 4]);
    assert_eq!(
        card.patch.padding,
        [
            Some(Length::Px(4.)),
            Some(Length::Px(8.)),
            Some(Length::Px(4.)),
            Some(Length::Px(12.))
        ]
    );
    assert_eq!(card.patch.background, Some(Color::Rgba([17, 34, 51, 255])));
}

#[test]
fn original_browser_does_not_evaluate_an_unused_fallback() {
    let sheet = NativeStylesheet::parse(":root{--good:red;--a:var(--good,var(--b));--b:var(--a)}.settings-section{color:var(--a,#123456)}").unwrap();
    let (tree, nodes) = tree("dark");
    let card = sheet.compute(&tree, nodes["card"], &IndexMap::new());
    assert_eq!(card.patch.color, Some(Color::Rgba([255, 0, 0, 255])));
}

#[test]
fn original_browser_allows_fallback_after_the_referenced_cycle_is_invalid() {
    let sheet = NativeStylesheet::parse(":root{--a:var(--b) var(--c);--b:var(--a);--c:var(--b,red)}.settings-section{color:var(--c,#123456)}").unwrap();
    let (tree, nodes) = tree("dark");
    let card = sheet.compute(&tree, nodes["card"], &IndexMap::new());
    assert_eq!(card.patch.color, Some(Color::Rgba([255, 0, 0, 255])));
    for name in ["--a", "--b"] {
        assert!(!card.variables.contains_key(name), "{name} must be invalid");
    }
}

#[test]
fn background_color_and_image_are_separate_computed_longhands() {
    let sheet = NativeStylesheet::parse(
        ".settings-section{background-image:linear-gradient(red,blue);background-color:#123456}",
    )
    .unwrap();
    let (tree, nodes) = tree("dark");
    let card = sheet.compute(&tree, nodes["card"], &IndexMap::new());
    assert_eq!(card.patch.background, Some(Color::Rgba([18, 52, 86, 255])));
    assert!(
        card.patch
            .background_image
            .as_deref()
            .is_some_and(|v| v.starts_with("linear-gradient("))
    );
}

#[test]
fn computed_values_outside_typed_geometry_remain_visible_to_the_author() {
    let sheet = NativeStylesheet::parse(
        ".settings-section{width:calc(100% - 2rem);border-top-left-radius:12px 24px}",
    )
    .unwrap();
    let (tree, nodes) = tree("dark");
    let card = sheet.compute(&tree, nodes["card"], &IndexMap::new());
    assert_eq!(card.patch.width, None);
    assert!(
        card.patch
            .unsupported_values
            .iter()
            .any(|(name, _)| name == "width")
    );
    assert!(
        card.patch
            .unsupported_values
            .iter()
            .any(|(name, _)| name == "border-top-left-radius")
    );
}

#[test]
fn original_settings_base_specificity_blocks_normal_select_but_important_wins() {
    // Paired original mounted SettingsPage computed values and PNGs:
    // .cache/parity/batch69-css-production-reference-r2/receipt.json
    let mut tree = ElementTree::default();
    let root = tree.push(
        Element::new("html", &[]).attribute("data-theme", "pureWhite"),
        None,
    );
    let body = tree.push(Element::new("body", &[]), Some(root));
    let page = tree.push(
        Element::new("main", &["settings-preview-page"])
            .attribute("data-settings-layout", "categories"),
        Some(body),
    );
    let mut card = Element::new("section", &["glass-card", "preview-section"]);
    card.id = "general".into();
    let card = tree.push(card, Some(page));
    let select = tree.push(Element::new("select", &["preview-select"]), Some(card));
    let button = tree.push(Element::new("button", &["soft-button"]), Some(card));
    let defaults = IndexMap::from([
        ("--te-settings-control-bg".into(), "#ffffff".into()),
        ("--te-settings-text".into(), "#1a1a1a".into()),
        ("--te-settings-control-border".into(), "#cccccc".into()),
    ]);
    let normal = ".settings-preview-page #general{background:#2c5044;border:3px solid #92bd76;border-radius:17px;padding:20px}.settings-preview-page #general select{background:#263b55;color:#e4edf7;border-radius:7px;padding:9px}.settings-preview-page #general .soft-button{background:#445566;color:white}";
    let sheet = NativeStylesheet::parse(normal).unwrap();
    let card_style = sheet.compute(&tree, card, &defaults);
    assert_eq!(
        card_style.patch.background,
        Some(Color::Rgba([44, 80, 68, 255]))
    );
    assert_eq!(card_style.patch.radii, [Some(Length::Px(17.)); 4]);
    let select_style = sheet.compute(&tree, select, &defaults);
    assert_eq!(
        Color::parse(&select_style.properties["background-color"]),
        Some(Color::Rgba([255, 255, 255, 255]))
    );
    assert_eq!(select_style.properties["padding-top"], "0");
    assert_eq!(
        select_style.patch.background, None,
        "losing authored CSS must preserve existing native defaults"
    );
    assert_eq!(
        sheet.compute(&tree, button, &defaults).patch.background,
        Some(Color::Rgba([68, 85, 102, 255]))
    );
    let sheet=NativeStylesheet::parse(&format!("{normal}.settings-preview-page #general select{{background:#263b55!important;color:#e4edf7!important;padding:9px!important;border-radius:7px!important}}")).unwrap();
    let important = sheet.compute(&tree, select, &defaults);
    assert_eq!(
        important.patch.background,
        Some(Color::Rgba([38, 59, 85, 255]))
    );
    assert_eq!(important.patch.padding, [Some(Length::Px(9.)); 4]);
}

#[test]
fn compiled_image_and_material_controls_resolve_on_their_local_surfaces() {
    let sheet=NativeStylesheet::parse("html{--image:url(\"data:image/png;base64,aBC=\")!important;--material:blur(12px)!important}.main-content{background-color:rgba(52,86,120,.6)!important;background-image:var(--image)!important;background-size:cover!important}.feature-card{background-color:#f8fcfa!important;backdrop-filter:var(--material)!important}").unwrap();
    let mut tree = ElementTree::default();
    let root = tree.push(Element::new("html", &[]), None);
    let main = tree.push(Element::new("main", &["main-content"]), Some(root));
    let card = tree.push(Element::new("section", &["feature-card"]), Some(main));
    let main = sheet.compute(&tree, main, &IndexMap::new());
    assert!(
        main.patch
            .background_image
            .unwrap()
            .contains("data:image/png;base64,aBC=")
    );
    assert_eq!(main.patch.background_size.as_deref(), Some("cover"));
    assert_eq!(main.patch.background, Some(Color::Rgba([52, 86, 120, 153])));
    let card = sheet.compute(&tree, card, &IndexMap::new());
    assert_eq!(card.patch.backdrop_filter.as_deref(), Some("blur(12px)"));
    assert_eq!(
        card.patch.background,
        Some(Color::Rgba([248, 252, 250, 255]))
    );
}

#[test]
fn background_position_shorthand_and_axis_override_keep_css_alignment() {
    let sheet = NativeStylesheet::parse(
        ".settings-section{background-position:25% 12px;background-position-y:80%}",
    )
    .unwrap();
    let (tree, nodes) = tree("dark");
    let card = sheet.compute(&tree, nodes["card"], &IndexMap::new());
    assert_eq!(
        card.patch.background_position,
        [Some(Length::Percent(25.)), Some(Length::Percent(80.))]
    );
}

#[test]
fn background_lists_keep_layer_order_independent_geometry_and_color_mix() {
    use super::{BackgroundAttachment, BackgroundImage, BackgroundRepeat, BackgroundSize};
    let sheet=NativeStylesheet::parse("html{--paper:#edf5f5;--wash:55%;--image:url(\"data:image/png;base64,aBC=\")} .settings-section{background:linear-gradient(color-mix(in srgb,var(--paper) var(--wash),transparent),color-mix(in srgb,var(--paper) var(--wash),transparent)),var(--image) center/contain fixed,var(--paper)!important;background-position-x:25%,right!important;background-repeat:no-repeat,repeat-x!important}").unwrap();
    let (tree, nodes) = tree("pureWhite");
    let patch = sheet.compute(&tree, nodes["card"], &IndexMap::new()).patch;
    assert_eq!(patch.background, Some(Color::Rgba([237, 245, 245, 255])));
    assert!(
        patch.unsupported_values.is_empty(),
        "{:?}",
        patch.unsupported_values
    );
    let layers = patch.background_layers.unwrap();
    assert_eq!(layers.len(), 3);
    let BackgroundImage::Linear { stops, .. } = &layers[0].image else {
        panic!("wash layer missing")
    };
    assert_eq!(stops[0].color, Color::Rgba([237, 245, 245, 140]));
    assert_eq!(stops[1].color, stops[0].color);
    assert_eq!(
        layers[1].image,
        BackgroundImage::Url("data:image/png;base64,aBC=".into())
    );
    assert_eq!(layers[1].size, BackgroundSize::Contain);
    assert_eq!(
        layers[1].position,
        [Length::Percent(100.), Length::Percent(50.)]
    );
    assert_eq!(
        layers[1].repeat,
        [BackgroundRepeat::Repeat, BackgroundRepeat::NoRepeat]
    );
    assert_eq!(layers[1].attachment, BackgroundAttachment::Fixed);
    assert_eq!(layers[2].position[0], Length::Percent(25.));
    assert!(matches!(
        layers[2].position[1],
        Length::Px(0.) | Length::Percent(0.)
    ));
    assert_eq!(layers[2].repeat, [BackgroundRepeat::NoRepeat; 2]);
    assert_eq!(layers[2].image, BackgroundImage::None);
}

#[test]
fn background_axis_override_does_not_erase_other_image_layers() {
    use super::{BackgroundImage, BackgroundSize};
    let sheet=NativeStylesheet::parse(".settings-section{background:url('data:image/png;base64,a,b') left top/100% auto no-repeat,url('second.png') right bottom/auto 100%;background-position-y:20px}").unwrap();
    let (tree, nodes) = tree("pureWhite");
    let patch = sheet.compute(&tree, nodes["card"], &IndexMap::new()).patch;
    let layers = patch.background_layers.unwrap();
    assert_eq!(layers.len(), 2);
    assert_eq!(
        layers[0].image,
        BackgroundImage::Url("data:image/png;base64,a,b".into())
    );
    assert_eq!(
        layers[0].size,
        BackgroundSize::Explicit([Length::Percent(100.), Length::Auto])
    );
    assert_eq!(
        layers[1].size,
        BackgroundSize::Explicit([Length::Auto, Length::Percent(100.)])
    );
    assert!(matches!(
        layers[0].position[0],
        Length::Px(0.) | Length::Percent(0.)
    ));
    assert_eq!(layers[0].position[1], Length::Px(20.));
    assert_eq!(layers[1].position, [Length::Percent(100.), Length::Px(20.)]);
}

#[test]
fn authored_image_preserves_original_component_background_geometry() {
    use super::{BackgroundImage, BackgroundRepeat, BackgroundSize};
    let mut tree = ElementTree::default();
    let html = tree.push(
        Element::new("html", &[]).attribute("data-theme", "pureWhite"),
        None,
    );
    let body = tree.push(Element::new("body", &[]), Some(html));
    let page = tree.push(
        Element::new("main", &["settings-preview-page"])
            .attribute("data-settings-layout", "categories"),
        Some(body),
    );
    let image = tree.push(
        Element::new("div", &["background-image-preview"]),
        Some(page),
    );
    let defaults = IndexMap::from([("--te-subtle-bg".into(), "#eef0f2".into())]);
    let before = NativeStylesheet::parse("")
        .unwrap()
        .compute(&tree, image, &defaults);
    assert_eq!(before.properties["background-size"], "cover");
    assert!(before.patch.background_layers.is_none());
    let sheet =
        NativeStylesheet::parse(".background-image-preview{background-image:url('paper.png')}")
            .unwrap();
    let applied = sheet.compute(&tree, image, &defaults);
    assert!(
        applied.patch.background.is_none(),
        "baseline color keeps the native default"
    );
    let layer = &applied.patch.background_layers.as_ref().unwrap()[0];
    assert_eq!(layer.image, BackgroundImage::Url("paper.png".into()));
    assert_eq!(layer.size, BackgroundSize::Cover);
    assert_eq!(layer.position, [Length::Percent(50.); 2]);
    assert_eq!(layer.repeat, [BackgroundRepeat::NoRepeat; 2]);
    let sheet=NativeStylesheet::parse(".background-image-preview{background-image:url('paper.png');background-size:contain;background-position-x:25%}").unwrap();
    let applied = sheet.compute(&tree, image, &defaults);
    let layer = &applied.patch.background_layers.as_ref().unwrap()[0];
    assert_eq!(layer.size, BackgroundSize::Contain);
    assert_eq!(layer.position, [Length::Percent(25.), Length::Percent(50.)]);
    assert_eq!(layer.repeat, [BackgroundRepeat::NoRepeat; 2]);
}

#[test]
fn explicit_native_background_image_survives_color_only_and_geometry_overrides() {
    let mut tree = ElementTree::default();
    let root = tree.push(Element::new("html", &[]), None);
    let card = tree.push(Element::new("section", &["feature-card"]), Some(root));
    let baseline = StylePatch::background("linear-gradient(115deg,transparent,#2563eb17)")
        .unwrap()
        .background_layers
        .unwrap()
        .remove(0);
    for (css, image) in [
        ("background-color:#345678", baseline.image.clone()),
        (
            "background-color:#345678;background-image:none",
            BackgroundImage::None,
        ),
        ("background:#345678", BackgroundImage::None),
        (
            "background-image:url('replacement.png')",
            BackgroundImage::Url("replacement.png".into()),
        ),
    ] {
        let sheet = NativeStylesheet::parse(&format!(".feature-card{{{css}}}")).unwrap();
        let computed = sheet
            .compute(&tree, card, &IndexMap::new())
            .with_background_image(baseline.clone());
        assert_eq!(
            computed.patch.background_layers.unwrap()[0].image,
            image,
            "{css}"
        );
    }
    let sheet = NativeStylesheet::parse(".feature-card{background-size:50% auto;background-position:center;background-repeat:no-repeat}").unwrap();
    let computed = sheet
        .compute(&tree, card, &IndexMap::new())
        .with_background_image(baseline.clone());
    let layer = &computed.patch.background_layers.unwrap()[0];
    assert_eq!(layer.image, baseline.image);
    assert_eq!(
        layer.size,
        BackgroundSize::Explicit([Length::Percent(50.), Length::Auto])
    );
    assert_eq!(layer.position, [Length::Percent(50.); 2]);
    assert_eq!(layer.repeat, [BackgroundRepeat::NoRepeat; 2]);
}
