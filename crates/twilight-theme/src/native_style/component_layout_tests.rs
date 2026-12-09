use super::*;

#[test]
fn component_layout_keeps_cascade_variables_and_shorthand_longhands() {
    let sheet = NativeStylesheet::parse(
        ".home{--columns:repeat(3,minmax(0,1fr));--row:230px;--flow:column}.fresh-grid{grid-template-columns:var(--columns);grid-auto-rows:var(--row);grid-auto-flow:row;aspect-ratio:4/3;flex-flow:var(--flow) wrap;align-items:center;justify-content:space-between;align-self:end;flex:2 0 140px;overflow:hidden auto;object-fit:cover;white-space:pre-line}.home .fresh-grid{grid-auto-flow:column!important}",
    ).unwrap();
    let mut tree = ElementTree::default();
    let home = tree.push(Element::new("main", &["home"]), None);
    let grid = tree.push(Element::new("section", &["fresh-grid"]), Some(home));
    let style = sheet.compute(&tree, grid, &IndexMap::new());
    for (property, expected) in [
        ("grid-template-columns", "repeat(3,minmax(0,1fr))"),
        ("grid-auto-rows", "230px"),
        ("grid-auto-flow", "column"), ("aspect-ratio", "4/3"),
        ("flex-direction", "column"), ("flex-wrap", "wrap"),
        ("align-items", "center"), ("justify-content", "space-between"),
        ("align-self", "end"), ("flex-grow", "2"), ("flex-shrink", "0"),
        ("flex-basis", "140px"), ("overflow-x", "hidden"),
        ("overflow-y", "auto"), ("object-fit", "cover"), ("white-space", "pre-line"),
    ] {
        let actual = style.authored_property(property).unwrap_or_else(|| panic!("missing {property}"));
        assert_eq!(actual.replace(' ', ""), expected.replace(' ', ""), "{property}");
    }
    assert_eq!(style.patch.layout.css["grid-template-columns"].replace(' ',""),"repeat(3,minmax(0,1fr))");
    assert!(!style.patch.unsupported_values.iter().any(|(name, _)| name == "grid-template-columns"));
}

#[test]
fn component_layout_reset_uses_css_initials_and_inherits_text_whitespace() {
    let sheet = NativeStylesheet::parse(
        ".home{white-space:pre-line;object-fit:cover;flex-direction:column}.child{grid-template-columns:initial;aspect-ratio:unset;flex-direction:unset;flex-wrap:initial;align-items:initial;align-self:unset;flex-grow:initial;flex-shrink:unset;overflow:initial;object-fit:unset;white-space:unset}",
    ).unwrap();
    let mut tree = ElementTree::default();
    let home = tree.push(Element::new("main", &["home"]), None);
    let child = tree.push(Element::new("div", &["child"]), Some(home));
    let style = sheet.compute(&tree, child, &IndexMap::new());
    for (name, value) in [
        ("grid-template-columns", "none"), ("aspect-ratio", "auto"),
        ("flex-direction", "row"), ("flex-wrap", "nowrap"),
        ("align-items", "normal"), ("align-self", "auto"),
        ("flex-grow", "0"), ("flex-shrink", "1"),
        ("overflow-x", "visible"), ("overflow-y", "visible"),
        ("object-fit", "fill"), ("white-space", "pre-line"),
    ] { assert_eq!(style.properties.get(name).map(String::as_str), Some(value), "{name}"); }
}
