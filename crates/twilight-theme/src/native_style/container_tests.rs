use super::*;
fn tree(width: Option<f32>, font: f32) -> (ElementTree, usize, usize, usize) {
    let mut tree = ElementTree::default();
    let root = tree.push(
        Element::new("html", &[]).baseline("font-size", "14px"),
        None,
    );
    let mut dashboard = Element::new("main", &["home-inner"])
        .baseline("container-name", "dashboard")
        .baseline("container-type", "inline-size")
        .baseline("font-size", &format!("{font}px"));
    if let Some(width) = width {
        dashboard = dashboard.content_size(width, 500.);
    }
    let dashboard = tree.push(dashboard, Some(root));
    let card = tree.push(
        Element::new("section", &["feature-card"]).content_size(598., 318.),
        Some(dashboard),
    );
    let title = tree.push(Element::new("h1", &["hero-title"]), Some(card));
    (tree, dashboard, card, title)
}
fn computed(sheet: &NativeStylesheet, tree: &ElementTree, id: usize) -> ComputedStyle {
    sheet.compute_with_environment(
        tree,
        id,
        &IndexMap::new(),
        Some(MediaEnvironment::viewport(1600., 760.)),
    )
}
#[test]
fn container_uses_content_box_without_viewport_or_outer_fallback() {
    let sheet=NativeStylesheet::parse(".feature-card{color:#000}@container dashboard (min-width:1180px){.feature-card{color:#5ab5cb}}@container dashboard (min-width:1200px){.feature-card{color:red}}@container missing (min-width:0px){.feature-card{color:red}}").unwrap();
    let (t, _, card, _) = tree(Some(1184.), 14.);
    assert_eq!(
        computed(&sheet, &t, card).patch.color,
        Some(Color::Rgba([90, 181, 203, 255]))
    );
    let (t, _, card, _) = tree(None, 14.);
    assert_eq!(
        computed(&sheet, &t, card).patch.color,
        Some(Color::Rgba([0, 0, 0, 255]))
    );
}
#[test]
fn container_selects_nearest_eligible_ancestor_and_excludes_self() {
    let sheet=NativeStylesheet::parse(".feature-card{container:card / inline-size;color:#000}@container(max-width:650px){.feature-card,.hero-title{color:#ee7187}}@container dashboard (min-width:800px){.hero-title{background:#5ab5cb}}").unwrap();
    let (t, _, card, title) = tree(Some(1081.76), 14.);
    assert_eq!(
        computed(&sheet, &t, card).patch.color,
        Some(Color::Rgba([0, 0, 0, 255]))
    );
    assert_eq!(
        computed(&sheet, &t, title).patch.color,
        Some(Color::Rgba([238, 113, 135, 255]))
    );
    assert_eq!(
        computed(&sheet, &t, title).patch.background,
        Some(Color::Rgba([90, 181, 203, 255]))
    );
    // An eligible but unmeasured card never falls through to the dashboard.
    let mut t = t;
    t.nodes[card].content_size = None;
    assert_eq!(
        computed(&sheet, &t, title).patch.color,
        Some(Color::Rgba([0, 0, 0, 255]))
    );
}
#[test]
fn container_fonts_use_container_em_and_document_rem() {
    let sheet=NativeStylesheet::parse(".feature-card{color:#000}@container dashboard (max-width:60em){.feature-card{color:#ee7187}}").unwrap();
    for (font, expected) in [(14., [0, 0, 0, 255]), (20., [238, 113, 135, 255])] {
        let (t, _, card, _) = tree(Some(1081.76), font);
        assert_eq!(
            computed(&sheet, &t, card).patch.color,
            Some(Color::Rgba(expected))
        );
    }
    let sheet = NativeStylesheet::parse(
        "html{font-size:10px}@container dashboard (min-width:100rem){.feature-card{color:#5ab5cb}}",
    )
    .unwrap();
    let (t, _, card, _) = tree(Some(1081.76), 14.);
    assert_eq!(
        computed(&sheet, &t, card).patch.color,
        Some(Color::Rgba([90, 181, 203, 255]))
    );
}
#[test]
fn container_axis_eligibility_and_size_height_are_distinct() {
    let sheet=NativeStylesheet::parse(".feature-card{color:#000}@container dashboard (min-height:1px){.feature-card{color:red}}@container dashboard (min-inline-size:1000px){.feature-card{background:#9560d0}}").unwrap();
    let (t, _, card, _) = tree(Some(1081.76), 14.);
    assert_eq!(
        computed(&sheet, &t, card).patch.color,
        Some(Color::Rgba([0, 0, 0, 255]))
    );
    assert_eq!(
        computed(&sheet, &t, card).patch.background,
        Some(Color::Rgba([149, 96, 208, 255]))
    );
    let sheet=NativeStylesheet::parse(".home-inner{container-type:size}@container dashboard (min-height:500px) and (max-height:500px){.feature-card{color:#ee7187}}@container dashboard (min-height:501px){.feature-card{color:red}}").unwrap();
    assert_eq!(
        computed(&sheet, &t, card).patch.color,
        Some(Color::Rgba([238, 113, 135, 255]))
    );
}
#[test]
fn container_nesting_and_custom_style_query_keep_separate_ancestors() {
    let sheet=NativeStylesheet::parse(".home-inner{--container-state:expanded}.feature-card{container:card / inline-size}@media(min-width:1400px){@container dashboard (min-width:1000px){@container card (max-width:650px){.hero-title{color:#ee7187}}}}@container dashboard style(--container-state:expanded){.feature-card{background:#5ab5cb}}").unwrap();
    assert!(sheet.unsupported.is_empty(), "{:?}", sheet.unsupported);
    let (t, _, card, title) = tree(Some(1081.76), 14.);
    assert_eq!(
        computed(&sheet, &t, title).patch.color,
        Some(Color::Rgba([238, 113, 135, 255]))
    );
    assert_eq!(
        computed(&sheet, &t, card).patch.background,
        Some(Color::Rgba([90, 181, 203, 255]))
    );
}
#[test]
fn container_sheet_holds_no_window_measurements() {
    let sheet = NativeStylesheet::parse(
        "@container dashboard (max-width:800px){.feature-card{color:#ee7187}}",
    )
    .unwrap();
    let (small, _, small_card, _) = tree(Some(574.), 14.);
    let (large, _, large_card, _) = tree(Some(1184.), 14.);
    assert!(computed(&sheet, &small, small_card).patch.color.is_some());
    assert!(computed(&sheet, &large, large_card).patch.color.is_none());
    assert!(computed(&sheet, &small, small_card).patch.color.is_some());
}
#[test]
fn missing_viewport_units_stay_unknown_under_negation() {
    let sheet = NativeStylesheet::parse(
        "@container dashboard not (width > 10vw){.feature-card{color:red}}",
    )
    .unwrap();
    let (t, _, card, _) = tree(Some(574.), 14.);
    assert!(
        sheet
            .compute(&t, card, &IndexMap::new())
            .patch
            .color
            .is_none()
    );
}
#[test]
fn explicit_inherit_replaces_native_container_baseline_with_parent_initial() {
    let sheet=NativeStylesheet::parse(".home-inner{container-name:inherit;container-type:inherit}.feature-card{color:#112233}@container dashboard (min-width:0px){.feature-card{color:red}}").unwrap();
    let (mut t, dashboard, card, _) = tree(Some(574.), 14.);
    let inherited = computed(&sheet, &t, dashboard);
    assert_eq!(inherited.properties["container-name"], "none");
    assert_eq!(inherited.properties["container-type"], "normal");
    assert!(inherited.container.names.is_empty() && !inherited.container.inline_size);
    assert_eq!(
        computed(&sheet, &t, card).patch.color,
        Some(Color::Rgba([17, 34, 51, 255]))
    );
    t.nodes[0]
        .baseline
        .insert("container-name".into(), "outer".into());
    t.nodes[0]
        .baseline
        .insert("container-type".into(), "size".into());
    let inherited = computed(&sheet, &t, dashboard);
    assert_eq!(inherited.container.names, vec!["outer"]);
    assert!(inherited.container.size);
}
