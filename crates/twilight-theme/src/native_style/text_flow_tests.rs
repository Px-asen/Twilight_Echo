use super::*;

#[test]
fn alignment_resolves_inherited_direction_and_child_resets() {
    let sheet=NativeStylesheet::parse(".parent{direction:rtl;text-align:start}.physical{text-align:left}.end{text-align:end}.ltr{direction:ltr}.reset{text-align:initial}@supports(text-align:center){.supported{color:red}}@supports(text-align:justify){.supported{color:blue}}").unwrap();
    let mut tree=ElementTree::default();
    let parent=tree.push(Element::new("div", &["parent"]),None);
    for (class,want) in [("child","right"),("physical","left"),("end","left"),("ltr","left"),("reset","right")] {
        let child=tree.push(Element::new("div", &[class]),Some(parent));
        assert_eq!(sheet.compute(&tree,child,&IndexMap::new()).patch.text_align.as_deref(),Some(want),"{class}");
    }
    let baseline=tree.push(Element::new("input", &[]).baseline("text-align","left"),Some(parent));
    assert_eq!(sheet.compute(&tree,baseline,&IndexMap::new()).patch.text_align.as_deref(),Some("left"));
    let supported=tree.push(Element::new("div", &["supported"]),None);
    assert_eq!(sheet.compute(&tree,supported,&IndexMap::new()).patch.color,Color::parse("red"));
}

#[test]
fn overflow_axes_compute_together_and_ellipsis_does_not_inherit() {
    let sheet=NativeStylesheet::parse(".parent{overflow:hidden;white-space:nowrap;text-overflow:ellipsis}.clip{text-overflow:clip}.axes{overflow-x:visible;overflow-y:hidden}.restore{overflow:initial}").unwrap();
    let mut tree=ElementTree::default();
    let parent=tree.push(Element::new("div", &["parent"]),None);
    let child=tree.push(Element::new("div", &[]),Some(parent));
    let patch=sheet.compute(&tree,parent,&IndexMap::new()).patch;
    assert_eq!(patch.overflow,[Some("hidden".into()),Some("hidden".into())]);
    assert_eq!(patch.text_overflow.as_deref(),Some("ellipsis"));
    assert_eq!(patch.white_space.as_deref(),Some("nowrap"));
    let patch=sheet.compute(&tree,child,&IndexMap::new()).patch;
    assert_eq!(patch.text_overflow.as_deref(),Some("clip"));
    assert_eq!(patch.overflow,[None,None]);
    for (class,want) in [("axes",["auto","hidden"]),("restore",["visible","visible"])] {
        let node=tree.push(Element::new("div", &[class]),None);
        assert_eq!(sheet.compute(&tree,node,&IndexMap::new()).patch.overflow,want.map(|v|Some(v.into())));
    }
}
