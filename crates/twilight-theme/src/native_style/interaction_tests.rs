use super::*;

#[test]
fn pointer_targeting_inherits_overrides_and_rejects_invalid_declarations() {
    let sheet=NativeStylesheet::parse(".parent{pointer-events:none}.child{pointer-events:inherit}.auto{pointer-events:auto}.reset{pointer-events:initial}.invalid{pointer-events:none;pointer-events:banana}@supports(pointer-events:auto){.supported{pointer-events:auto}}@supports(pointer-events:visibleFill){.parent{pointer-events:auto}}").unwrap();
    let mut tree=ElementTree::default();
    let parent=tree.push(Element::new("div", &["parent"]),None);
    let baseline=tree.push(Element::new("button", &[]).baseline("pointer-events","auto"),Some(parent));
    assert_eq!(sheet.compute(&tree,baseline,&IndexMap::new()).patch.pointer_events,Some(true));
    for (class,expected) in [("child",false),("auto",true),("reset",true),("invalid",false),("supported",true)] {
        let id=tree.push(Element::new("button", &[class]),Some(parent));
        assert_eq!(sheet.compute(&tree,id,&IndexMap::new()).patch.pointer_events,Some(expected),"{class}");
    }
}

#[test]
fn display_none_is_not_inherited_and_inline_layout_maps_supported_values() {
    let sheet=NativeStylesheet::parse(".hidden{display:none}.inline{display:inline-flex}.table{display:inline-table}").unwrap();
    let mut tree=ElementTree::default();
    let parent=tree.push(Element::new("div", &["hidden"]),None);
    let child=tree.push(Element::new("button", &[]),Some(parent));
    let inline=tree.push(Element::new("span", &["inline"]),None);
    assert_eq!(sheet.compute(&tree,parent,&IndexMap::new()).patch.display.as_deref(),Some("none"));
    assert_eq!(sheet.compute(&tree,child,&IndexMap::new()).patch.display,None);
    let mapped=sheet.compute(&tree,inline,&IndexMap::new());
    assert_eq!(mapped.patch.display.as_deref(),Some("inline-flex"));
    assert_eq!(mapped.patch.layout.css["display"],"inline-flex");
    assert!(!mapped.patch.unsupported_values.iter().any(|(name,_)|name=="display"));
    let table=tree.push(Element::new("span", &["table"]),None);
    assert!(sheet.compute(&tree,table,&IndexMap::new()).patch.unsupported_values.iter().any(|(name,_)|name=="display"));
}

#[test]
fn box_sizing_is_local_and_initial_restores_the_css_content_box() {
    let sheet=NativeStylesheet::parse(".parent{box-sizing:border-box}.initial{box-sizing:initial}@supports(box-sizing:content-box){.content{box-sizing:content-box}}").unwrap();
    let mut tree=ElementTree::default();
    let parent=tree.push(Element::new("div", &["parent"]),None);
    let child=tree.push(Element::new("div", &[]),Some(parent));
    assert_eq!(sheet.compute(&tree,parent,&IndexMap::new()).patch.layout.box_sizing.as_deref(),Some("border-box"));
    assert_eq!(sheet.compute(&tree,child,&IndexMap::new()).patch.layout.box_sizing,None);
    for class in ["initial","content"] {
        let id=tree.push(Element::new("div", &[class]),Some(parent));
        assert_eq!(sheet.compute(&tree,id,&IndexMap::new()).patch.layout.box_sizing.as_deref(),Some("content-box"));
    }
}

#[test]
fn visibility_inherits_but_visible_children_override_hidden_ancestors() {
    let sheet=NativeStylesheet::parse(".parent{visibility:hidden}.visible{visibility:visible}.initial{visibility:initial}@supports(visibility:hidden){.supported{visibility:hidden}}@supports(visibility:collapse){.visible{visibility:hidden}}").unwrap();
    let mut tree=ElementTree::default();
    let parent=tree.push(Element::new("div", &["parent"]),None);
    for (class,expected) in [("inherited",false),("visible",true),("initial",true),("supported",false)] {
        let node=tree.push(Element::new("button", &[class]),Some(parent));
        assert_eq!(sheet.compute(&tree,node,&IndexMap::new()).patch.visibility,Some(expected),"{class}");
    }
}
