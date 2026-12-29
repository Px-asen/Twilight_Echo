use super::*;

fn computed(css: &str, inline: &[(&str, &str)]) -> ComputedStyle {
    let sheet = NativeStylesheet::parse(css).unwrap();
    let mut tree = ElementTree::default();
    let mut node = Element::new("div", &["control"]);
    for (name, value) in inline { node = node.inline(name, value); }
    let id = tree.push(node, None);
    sheet.compute(&tree, id, &IndexMap::new())
}

#[test]
fn logical_lifecycle_spacing_border_and_joined_export_use_physical_paint_edges() {
    let result = computed(".control{padding-inline-start:8px;border-inline-start:1px solid #739b89;margin-inline-start:-1px}", &[]);
    assert_eq!(result.patch.padding[3], Some(Length::Px(8.)));
    assert_eq!(result.patch.border_widths[3], Some(Length::Px(1.)));
    assert_eq!(result.patch.border_colors[3], Color::parse("#739b89"));
    assert_eq!(result.patch.margin[3], Some(Length::Px(-1.)));
    assert!(!result.patch.unsupported_values.iter().any(|(name, _)| logical::supported(name)));
}

#[test]
fn logical_and_physical_declarations_share_priority_and_inline_shorthands() {
    for (css, expected) in [
        (".control{padding-left:2px;padding-inline-start:14px}", 14.),
        (".control{padding-inline-start:14px;padding-left:2px}", 2.),
        (".control{padding-inline-start:14px!important;padding-left:2px}", 14.),
        (".control{padding-inline-start:14px;padding-left:2px!important}", 2.),
    ] {
        assert_eq!(computed(css, &[]).patch.padding[3], Some(Length::Px(expected)), "{css}");
    }
    let result = computed(".control{padding-inline-start:14px!important}", &[("padding", "3px 6px")]);
    assert_eq!(result.properties["padding-left"], "14px");
    assert_eq!(result.properties["padding-right"], "6px");
    let result = computed(".control{padding-left:14px!important}", &[("padding-inline", "3px 6px")]);
    assert_eq!(result.properties["padding-inline-start"], "14px");
    assert_eq!(result.properties["padding-right"], "6px");
    let result = computed(".control{padding-inline-start:14px}", &[("padding-left", "6px")]);
    assert_eq!(result.properties["padding-inline-start"], "6px");
    assert!(result.patch.padding[3].is_none(), "inline stays in the native component baseline");
}

#[test]
fn physical_and_mapped_cascades_preserve_layers_custom_properties_and_inline_priority() {
    for edge in ["padding-right", "padding-inline-start"] {
        let style = computed(
            &format!(
                "@layer first, second;
                 @layer first {{ .control {{ {edge}:var(--gap)!important }} }}
                 @layer second {{ .control {{ padding-right:2px!important }} }}
                 .control {{ direction:rtl; --gap:9px; --ink:#739b89; color:var(--ink) }}"
            ),
            &[("padding", "1px 4px")],
        );
        assert_eq!(style.properties["padding-right"], "9px");
        assert_eq!(style.properties["padding-left"], "4px");
        assert_eq!(style.patch.color, Color::parse("#739b89"));
        assert_eq!(style.variables["--gap"], "9px");
        assert!(!style.properties.contains_key("--gap"));
    }
}

#[test]
fn logical_geometry_follows_inherited_flow_and_explicit_parent_property() {
    let sheet = NativeStylesheet::parse(".parent{direction:rtl;padding-right:11px}.control{writing-mode:vertical-rl;padding-inline-start:inherit;inline-size:90px;block-size:40px;border-start-start-radius:7px}").unwrap();
    let mut tree = ElementTree::default();
    let parent = tree.push(Element::new("div", &["parent"]), None);
    let child = tree.push(Element::new("div", &["control"]), Some(parent));
    let result = sheet.compute(&tree, child, &IndexMap::new());
    assert_eq!(result.properties["direction"], "rtl");
    assert_eq!(result.patch.padding[2], Some(Length::Px(11.)), "properties={:?}, authored={:?}", result.properties, result.authored);
    assert_eq!(result.patch.height, Some(Length::Px(90.)));
    assert_eq!(result.patch.width, Some(Length::Px(40.)));
    assert_eq!(result.patch.radii[2], Some(Length::Px(7.)));
    let upright = computed(".control{direction:rtl;writing-mode:vertical-lr;text-orientation:upright;padding-inline-start:9px}", &[]);
    assert_eq!(upright.patch.padding[0], Some(Length::Px(9.)));
}

#[test]
fn logical_shorthands_keep_variable_values_and_the_winning_flow() {
    let result = computed(".control{--space:12px;direction:rtl!important;padding-inline:var(--space) 4px;margin-block:2px 6px;inset-inline:0;min-inline-size:80px}", &[("direction", "ltr")]);
    assert_eq!(result.patch.padding[1], Some(Length::Px(12.)));
    assert_eq!(result.patch.padding[3], Some(Length::Px(4.)));
    assert_eq!(result.patch.margin[0], Some(Length::Px(2.)));
    assert_eq!(result.patch.margin[2], Some(Length::Px(6.)));
    assert_eq!(result.properties["left"], "0");
    assert_eq!(result.properties["right"], "0");
    assert_eq!(result.properties["min-width"], "80px");
}
