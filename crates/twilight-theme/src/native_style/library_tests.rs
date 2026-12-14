use super::*;
use serde_json::Value;

#[test]
fn independent_library_components_activate_only_their_scoped_baseline() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    for (marker, class, padding) in [
        ("data-v-te-exploration-search", "exploration-search", "14px"),
        ("data-v-te-music-exploration", "music-exploration", "16px"),
    ] {
        let mut tree = ElementTree::default();
        let body = tree.push(Element::new("body", &[]), None);
        let prefix = tree.clone();
        let root = tree.push(Element::new("section", &[class]).attribute(marker, ""), Some(body));
        assert!(!sheet.preserves_computed_prefix(&prefix, &tree));
        assert_eq!(sheet.compute(&tree, root, &defaults).properties["padding-top"], padding);
        let heading = tree.push(Element::new("h3", &[]).attribute(marker, ""), Some(root));
        assert!(sheet.compute(&tree, heading, &defaults).properties.contains_key("font-size"));
        let unrelated = tree.push(Element::new("h3", &[]), Some(body));
        assert!(!sheet.compute(&tree, unrelated, &defaults).properties.contains_key("font-weight"));
    }
}

#[test]
fn manual_playlist_lifecycle_keeps_source_scopes_siblings_and_busy_state() {
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    let sheet = NativeStylesheet::parse(".playlist-lifecycle-actions{--playlist-control-size:44px!important}.playlist-action-group+.playlist-action-group{padding-inline-start:14px!important;border-color:#739b89!important}.playlist-lifecycle-actions button:disabled{opacity:.72!important;background:#eaddeb!important}.playlist-lifecycle-actions button[aria-busy=true]{border-color:#a16e99!important}.track-row{height:84px!important}").unwrap();
    let mut tree = ElementTree::default();
    let app = tree.push(Element::new("section", &["application-playlists-page"]).attribute("data-v-te-application-playlists", ""), None);
    let page = tree.push(semantic("div", &["song-list"]).attribute("data-v-te-application-playlists", ""), Some(app));
    let content = tree.push(semantic("div", &["table-view"]), Some(page));
    let header = tree.push(semantic("div", &["song-list-header"]), Some(content));
    let right = tree.push(semantic("div", &["header-right"]), Some(header));
    let lifecycle = |tag: &str, classes: &[&str]| Element::new(tag, classes).attribute("data-v-te-playlist-lifecycle", "");
    let tools = tree.push(lifecycle("div", &["playlist-lifecycle-actions"]), Some(right));
    tree.push(lifecycle("div", &["playlist-action-group"]), Some(tools));
    let files = tree.push(lifecycle("div", &["playlist-action-group"]), Some(tools));
    let file_style = sheet.compute(&tree, files, &defaults);
    assert_eq!(file_style.properties["padding-left"], "14px");
    let mut busy = lifecycle("button", &[]).attribute("aria-busy", "true"); busy.state.disabled = true;
    let button = tree.push(busy, Some(files));
    let style = sheet.compute(&tree, button, &defaults);
    assert_eq!(style.patch.height, Some(Length::Px(44.)));
    assert_eq!(style.properties["opacity"], ".72");
    assert_eq!(style.properties["border-top-color"], "#a16e99");
    let wrapper = tree.push(semantic("div", &["track-table-wrapper"]), Some(content));
    let table = tree.push(semantic("table", &["track-table"]), Some(wrapper));
    let body = tree.push(semantic("tbody", &[]), Some(table));
    let row = tree.push(semantic("tr", &["track-row", "playlist-draggable"]).inline("height", "64px"), Some(body));
    assert_eq!(sheet.compute(&tree, row, &defaults).patch.height, Some(Length::Px(84.)));
}

#[test]
fn playlist_library_create_dialog_uses_its_own_baseline_and_author_rules() {
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    let sheet = NativeStylesheet::parse(".create-dialog{width:440px!important;padding:28px!important;border-radius:18px!important}.create-dialog h2{font-size:24px!important}.create-dialog p{font-size:15px!important;color:#9d3865!important}").unwrap();
    let node = |tag: &str, classes: &[&str]| Element::new(tag, classes).attribute("data-v-te-playlist-library", "");
    let mut tree = ElementTree::default();
    let root = tree.push(node("main", &["playlist-library"]), None);
    let overlay = tree.push(node("div", &["create-overlay"]), Some(root));
    let dialog = tree.push(node("section", &["create-dialog"]), Some(overlay));
    let style = sheet.compute(&tree, dialog, &defaults);
    assert_eq!(style.patch.width, Some(Length::Px(440.)));
    assert_eq!(style.properties["padding-top"], "28px");
    let title = tree.push(node("h2", &[]), Some(dialog));
    assert_eq!(sheet.compute(&tree, title, &defaults).font_px, 24.);
    let input = tree.push(node("input", &[]).attribute("maxlength", "80"), Some(dialog));
    assert_eq!(sheet.compute(&tree, input, &defaults).properties["padding-left"], "12px");
    let error = tree.push(node("p", &[]).attribute("role", "alert"), Some(dialog));
    let style = sheet.compute(&tree, error, &defaults);
    assert_eq!(style.font_px, 15.);
    assert_eq!(style.patch.color, Color::parse("#9d3865"));
}

#[test]
fn album_card_source_order_keeps_hover_still_and_keyboard_focus_raised() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    for focus in [false, true] {
        let mut tree = ElementTree::default();
        let mut card = semantic("button", &["album-card", "local-album-card"])
            .attribute("data-v-te-album-card", "");
        card.state.hover = !focus;
        card.state.focus = focus;
        card.state.focus_visible = focus;
        let root = tree.push(card, None);
        let style = sheet.compute_with_environment(&tree, root, &defaults, Some(MediaEnvironment::viewport(1180., 900.).with_pointer(true, true)));
        assert_eq!(style.properties["transform"], if focus { "translateY(-6px) scale(1.01)" } else { "none" });
        if focus { assert_eq!(style.properties["outline-offset"], "5px"); }
    }
}

#[test]
fn collection_cards_use_the_navigation_outline_only_for_keyboard_focus() {
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    for classes in [&["artist-card"][..], &["playlist-card", "folder-card"][..]] {
        for focus_visible in [false, true] {
            let mut tree = ElementTree::default();
            let html = tree.push(Element::new("html", &[]).inline("--te-navigation-indicator", "#28564e"), None);
            let mut card = semantic("div", classes).attribute("role", "button");
            card.state.focus = true;
            card.state.focus_visible = focus_visible;
            let card = tree.push(card, Some(html));
            let sheet = NativeStylesheet::parse("").unwrap();
            let style = sheet.compute(&tree, card, &defaults);
            assert_eq!(style.properties.get("outline-style").map(String::as_str), focus_visible.then_some("solid"));
            if focus_visible {
                assert_eq!(style.properties["outline-width"], "2px");
                assert_eq!(style.properties["outline-color"], "#28564e");
                assert_eq!(style.properties["outline-offset"], "2px");
                let authored = NativeStylesheet::parse(".artist-card:focus-visible,.folder-card:focus-visible{outline-offset:7px}").unwrap();
                assert_eq!(authored.compute(&tree, card, &defaults).properties["outline-offset"], "7px");
            }
        }
    }
}

#[test]
fn collection_baseline_and_authored_none_clear_the_card_shadow() {
    assert_eq!(computed_longhand("box-shadow", "box-shadow", "none"), Some("none".into()),
        "parser: {:?}", Property::parse_string(PropertyId::from("box-shadow"), "none", ParserOptions::default()));
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    for css in ["", ".album-card{box-shadow:none!important}"] {
        let sheet = NativeStylesheet::parse(css).unwrap();
        let mut tree = ElementTree::default();
        let root = tree.push(semantic("button", &["album-card", "local-album-card"])
            .attribute("data-v-te-album-card", ""), None);
        let style = sheet.compute(&tree, root, &defaults);
        assert_eq!(style.properties.get("box-shadow").map(String::as_str), Some("none"), "{css}");
    }
}

#[test]
fn dark_collection_placeholders_replace_light_gradients_without_blocking_author_css() {
    let sheet = NativeStylesheet::parse(
        ".playlist-cover-placeholder.custom{background:linear-gradient(red,blue)!important}",
    ).unwrap();
    for (tone, has_gradient) in [("pureWhite", true), ("dark", false)] {
        let mut tree = ElementTree::default();
        let html = tree.push(Element::new("html", &[]).attribute("data-theme", tone), None);
        let body = tree.push(Element::new("body", &[]), Some(html));
        let folder = tree.push(semantic("div", &["playlist-cover-placeholder"]), Some(body));
        let artist = tree.push(semantic("div", &["artist-cover-placeholder"]), Some(body));
        let custom = tree.push(semantic("div", &["playlist-cover-placeholder", "custom"]), Some(body));
        let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
            if has_gradient { crate::ThemeTone::PureWhite } else { crate::ThemeTone::Dark }
        ));
        for index in [folder, artist] {
            let style = sheet.compute(&tree, index, &defaults);
            assert_eq!(style.properties["background-image"].contains("gradient("), has_gradient);
            if !has_gradient {
                assert_eq!(Color::parse(&style.properties["background-color"]), Color::parse("#1e293b99"));
            }
        }
        assert!(sheet.compute(&tree, custom, &defaults).properties["background-image"].contains("gradient("));
    }
}

fn semantic(tag: &str, classes: &[&str]) -> Element {
    Element::new(tag, classes).attribute("data-v-te-song-list", "")
}
fn observed(value: &Value) -> Element {
    let classes=value["classes"].as_str().unwrap().split_whitespace().collect::<Vec<_>>();
    let mut node=semantic(value["tag"].as_str().unwrap(),&classes);
    node.state.hover=value["hover"].as_bool().unwrap_or(false);
    for (field,attribute) in [("selected","aria-selected"),("current","aria-current")] {
        if let Some(value)=value[field].as_str(){node=node.attribute(attribute,value);}
    }
    if classes.contains(&"track-row") {node=node.inline("height","64px");}
    node
}

#[test]
fn library_original_cascade_matches_normal_important_states_and_container_widths() {
    let fixture:Value=serde_json::from_str(include_str!("library_reference.json")).unwrap();
    let sheets=fixture["projects"].as_object().unwrap().iter().map(|(key,value)|{
        let project:crate::WorkshopProject=serde_json::from_value(value.clone()).unwrap();
        let compiled=crate::compile_workshop_theme(&project).unwrap();
        (key.clone(),NativeStylesheet::parse(&compiled.css).unwrap())
    }).collect::<BTreeMap<_,_>>();
    for case in fixture["records"].as_array().unwrap() {
        let name=case["name"].as_str().unwrap();
        let key=case["key"].as_str().unwrap();
        let tone=if name=="production-dark"{crate::ThemeTone::Dark}else{crate::ThemeTone::PureWhite};
        // The recorded original profile has lightAccentColor=darkAccentColor=blue.
        // Both shipping runtimes derive active surfaces from that preference.
        let mut tokens=crate::twilight_default_tokens(tone);
        tokens.extend(crate::create_theme_accent_token_overrides("#2563eb",tone,tone.default_canvas(),false));
        let defaults=crate::theme_tokens_to_css_variables(&tokens);
        let sheet=&sheets[key];
        let mut tree=ElementTree::default();
        let html=tree.push(Element::new("html",&[]).attribute("data-theme",if tone==crate::ThemeTone::Dark{"dark"}else{"pureWhite"}),None);
        let body=tree.push(Element::new("body",&[]),Some(html));
        let list=&case["list"];
        let pad=|i:usize|list["padding"][i].as_str().unwrap().trim_end_matches("px").parse::<f32>().unwrap();
        let width=list["rect"][2].as_f64().unwrap() as f32-pad(1)-pad(3)-10.;
        let page=tree.push(observed(list).content_size(width,500.),Some(body));
        let content=tree.push(semantic("div",&["table-view"]),Some(page));
        let check=|tree:&ElementTree,id:usize,source:&Value,properties:&[(&str,&str)]|{
            let computed=sheet.compute_with_environment(tree,id,&defaults,Some(MediaEnvironment::viewport(case["viewport"][0].as_f64().unwrap() as f32,case["viewport"][1].as_f64().unwrap() as f32)));
            for (property,field) in properties {
                let expected=Color::parse(source[*field].as_str().unwrap()).unwrap();
                let actual=computed.properties.get(*property).and_then(|v|Color::parse(v));
                assert_eq!(actual,Some(expected),"{name}: {} {property}; properties={:?}",source["classes"],computed.properties);
            }
            computed
        };
        // These values are explicitly authored; normal class rules must still
        // lose to the original white/scoped background and title declarations.
        if key!="baseline" {check(&tree,page,list,&[("background-color","background")]);}
        if case["wrapper"].is_null(){continue;}
        let wrapper=tree.push(observed(&case["wrapper"]),Some(content));
        let table=tree.push(semantic("table",&["track-table"]),Some(wrapper));
        let tbody=tree.push(semantic("tbody",&[]),Some(table));
        for row in case["rows"].as_array().unwrap() {
            let id=tree.push(observed(&row["row"]),Some(tbody));
            if key!="baseline" {check(&tree,id,&row["row"],&[("background-color","background")]);}
            let style=sheet.compute(&tree,id,&defaults);
            assert_eq!(style.properties.get("height").map(String::as_str),Some(if key=="height"{"84px"}else{"64px"}),"{name}: inline height");
            if key=="authored" || key=="height" || key=="normal" {
                for (field,cell) in [("title","col-info"),("artist","col-info"),("album","col-album"),("duration","col-duration")] {
                    let cell=tree.push(semantic("td",&[cell]),Some(id));
                    let text=tree.push(observed(&row[field]),Some(cell));
                    if key!="normal" {
                        check(&tree,text,&row[field],&[("color","color")]);
                    } else if field=="title" {
                        assert!(sheet.compute(&tree,text,&defaults).patch.color.is_none(),"normal title class must lose to original scoped CSS");
                    }
                }
            }
        }
    }
}

#[test]
fn library_inline_height_and_component_boundary_preserve_existing_contracts() {
    for (css,height,patched) in [(".track-row{height:84px}","64px",false),(".track-row{height:84px!important}","84px",true)] {
        let sheet=NativeStylesheet::parse(css).unwrap();let mut tree=ElementTree::default();
        let row=tree.push(semantic("tr",&["track-row"]).inline("height","64px"),None);
        let result=sheet.compute(&tree,row,&IndexMap::new());
        assert_eq!(result.properties["height"],height);
        assert_eq!(result.patch.height.is_some(),patched);
    }
    let sheet=NativeStylesheet::parse(".song-list{background-color:#ddebe6}").unwrap();
    let mut tree=ElementTree::default();let unrelated=tree.push(Element::new("div",&["song-list"]),None);
    assert_eq!(sheet.compute(&tree,unrelated,&IndexMap::new()).patch.background,Color::parse("#ddebe6"));
}

#[test]
fn album_header_original_cascade_matches_controls_and_actual_container_widths() {
    let fixture:Value=serde_json::from_str(include_str!("album_reference.json")).unwrap();
    for case in fixture["records"].as_array().unwrap() {
        let name=case["name"].as_str().unwrap();let nodes=&case["nodes"];
        let project:crate::WorkshopProject=serde_json::from_value(fixture["projects"][case["projectKey"].as_str().unwrap()].clone()).unwrap();
        let sheet=NativeStylesheet::parse(&crate::compile_workshop_theme(&project).unwrap().css).unwrap();
        let dark=case["theme"]=="dark";let tone=if dark{crate::ThemeTone::Dark}else{crate::ThemeTone::PureWhite};
        let mut tokens=crate::twilight_default_tokens(tone);tokens.extend(crate::create_theme_accent_token_overrides("#2563eb",tone,tone.default_canvas(),false));
        let defaults=crate::theme_tokens_to_css_variables(&tokens);
        let mut tree=ElementTree::default();let html=tree.push(Element::new("html",&[]).attribute("data-theme",if dark{"dark"}else{"pureWhite"}),None);
        let body=tree.push(Element::new("body",&[]),Some(html));
        let list=&nodes[".song-list"];let pad=|i|list["padding"][i].as_str().unwrap().trim_end_matches("px").parse::<f32>().unwrap();
        let width=list["rect"][2].as_f64().unwrap() as f32-pad(1)-pad(3)-10.;
        let root=tree.push(semantic("div",&["song-list","album-detail","has-player"]).content_size(width,600.),Some(body));
        let table_view=tree.push(semantic("div",&["table-view"]),Some(root));
        let page=tree.push(semantic("div",&["album-detail-page"]),Some(table_view));
        let paths=[
            (".album-detail-header",None),(".album-header-grid",Some(".album-detail-header")),
            (".album-detail-information",Some(".album-header-grid")),(".album-kicker-row",Some(".album-detail-information")),
            (".album-type-label",Some(".album-kicker-row")),(".album-detail-release",Some(".album-kicker-row")),
            (".album-detail-title",Some(".album-detail-information")),(".album-detail-artist",Some(".album-detail-information")),
            (".album-meta-row",Some(".album-detail-information")),(".album-detail-stats",Some(".album-meta-row")),
            (".album-genre-pills",Some(".album-meta-row")),(".genre-pill",Some(".album-genre-pills")),
            (".album-detail-actions",Some(".album-detail-information")),(".album-play-primary",Some(".album-detail-actions")),
            (".album-play-secondary",Some(".album-detail-actions")),(".album-favorite-btn",Some(".album-detail-actions")),
            (".album-playlist-btn",Some(".album-detail-actions")),(".album-more",Some(".album-detail-actions")),
            (".album-more-trigger",Some(".album-more")),(".album-more-menu",Some(".album-more")),(".album-versions-btn",Some(".album-more-menu"))];
        let mut indices=BTreeMap::new();
        for (selector,parent) in paths {
            let source=&nodes[selector];if source.is_null(){continue;}
            let classes=source["classes"].as_str().unwrap().split_whitespace().collect::<Vec<_>>();
            let mut node=Element::new(source["tag"].as_str().unwrap(),&classes).attribute("data-v-te-album-header","");
            if selector==".album-detail-header" {node=node.attribute("data-v-te-song-list","");}
            if selector==".album-detail-title" {node.id="local-album-title".into();}
            node.state.disabled=source["disabled"].as_bool().unwrap_or(false);node.state.hover=source["hover"].as_bool().unwrap_or(false);
            if let Some(pressed)=source["pressed"].as_str(){node=node.attribute("aria-pressed",pressed);}
            let id=tree.push(node,Some(parent.map(|p|indices[p]).unwrap_or(page)));indices.insert(selector,id);
            let style=sheet.compute_with_environment(&tree,id,&defaults,Some(MediaEnvironment::viewport(case["viewport"][0].as_f64().unwrap() as f32,727.)));
            if matches!(selector,".album-detail-title"|".album-play-primary"|".album-favorite-btn"|".genre-pill"|".album-more-menu"|".album-versions-btn") {
                for (property,field) in [("color","color"),("background-color","background")] {
                    if let Some(actual)=style.properties.get(property).and_then(|v|Color::parse(v)){
                        let expected=Color::parse(source[field].as_str().unwrap()).unwrap();assert_eq!(actual,expected,"{name} {selector} {property}");
                    }
                }
            }
            if selector==".album-detail-title"{
                let expected=source["font"].as_str().unwrap().trim_end_matches("px").parse::<f32>().unwrap();
                assert!((style.font_px-expected).abs()<0.02,"{name} title font {} vs {expected}",style.font_px);
                if case["projectKey"]=="normal" {assert!(style.patch.color.is_none()&&style.patch.font_size.is_none(),"normal author must lose to original scoped header");}
            }
        }
    }
}

#[test]
fn artist_detail_keeps_the_source_container_typography_and_portrait_breakpoints() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    let artist = |tag: &str, classes: &[&str]| Element::new(tag, classes).attribute("data-v-te-artist-detail", "");
    // Original 1180/760/600 captures: the CSS query box includes the 10px
    // classic scrollbar gutter; the in-flow grid track is correspondingly narrower.
    for (width, viewport, font, single) in [
        (1076., 1180., 48.42, false), (685.125, 760., 47.95875, true),
        (539.21875, 600., 37.7453125, true),
    ] {
        let mut tree = ElementTree::default();
        let list = tree.push(semantic("div", &["song-list"]).content_size(width, 750.), None);
        let detail = tree.push(artist("section", &["artist-detail-page"]), Some(list));
        let hero = tree.push(artist("header", &["artist-hero"]), Some(detail));
        let copy = tree.push(artist("div", &["artist-hero-copy"]), Some(hero));
        let mut title = artist("h2", &[]); title.id = "local-artist-title".into();
        let title = tree.push(title, Some(copy));
        let environment = Some(MediaEnvironment::viewport(viewport, 800.));
        let style = sheet.compute_with_environment(&tree, title, &defaults, environment);
        assert!((style.font_px - font).abs() < 0.02, "query width {width}: {} vs {font}", style.font_px);
        let hero_style = sheet.compute_with_environment(&tree, hero, &defaults, environment);
        assert_eq!(hero_style.properties["grid-template-columns"] == "1fr", single);
        let portrait = tree.push(artist("div", &["artist-portrait"]), Some(hero));
        let image = tree.push(artist("img", &[]), Some(portrait));
        let image_style = sheet.compute_with_environment(&tree, image, &defaults, environment);
        assert_eq!(image_style.properties["width"], "auto");
        assert_eq!(image_style.properties["height"], "auto");
        assert_eq!(image_style.properties["max-width"], "100%");
        assert_eq!(image_style.properties["max-height"], "100%");
        assert_eq!(image_style.properties["object-fit"], "contain");
        let portrait_style = sheet.compute_with_environment(&tree, portrait, &defaults, environment);
        if viewport == 600. {
            // The portrait layout reads the winning CSS height through container_length;
            // the empty author sheet did not add a height override.
            assert_eq!(portrait_style.properties.get("height").map(String::as_str),Some("260px"));
            assert_eq!(portrait_style.patch.height,None);
        }
    }
}

#[test]
fn artist_editors_and_selected_tabs_receive_their_independent_source_scopes() {
    let sheet = NativeStylesheet::parse(".introduction-editor textarea{font-size:18px!important;line-height:1.75!important;padding:12px 10px!important;border:3px solid #a678a2!important}.personal-metadata-editor{color:#35665d!important}.artist-section-tabs button[aria-selected=true]::after{background-color:#a54674!important}").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    let artist = |tag: &str, classes: &[&str]| Element::new(tag, classes).attribute("data-v-te-artist-detail", "");
    let intro = |tag: &str, classes: &[&str]| Element::new(tag, classes).attribute("data-v-te-introduction-editor", "");
    let mut tree = ElementTree::default();
    let detail = tree.push(artist("section", &["artist-detail-page"]), None);
    let manager = tree.push(Element::new("section", &["artist-manager"]).attribute("data-v-te-artist-manager", ""), Some(detail));
    let editor = tree.push(intro("div", &["introduction-editor"]), Some(manager));
    let form = tree.push(intro("form", &["editor-form"]), Some(editor));
    assert_eq!(sheet.compute(&tree, form, &defaults).properties["max-width"], "840px");
    let label = tree.push(intro("label", &["editor-label"]), Some(form));
    let textarea = tree.push(intro("textarea", &[]), Some(label));
    let style = sheet.compute(&tree, textarea, &defaults);
    assert_eq!(style.font_px, 18.);
    assert_eq!(style.properties["line-height"], "1.75");
    assert_eq!(style.properties["padding-top"], "12px");
    assert_eq!(style.properties["border-top-width"], "3px");
    let personal = tree.push(Element::new("div", &["personal-metadata-editor"]).attribute("data-v-te-personal-metadata", ""), Some(manager));
    assert_eq!(sheet.compute(&tree, personal, &defaults).patch.color, Color::parse("#35665d"));
    let navigation = tree.push(artist("nav", &["artist-section-tabs"]), Some(detail));
    let selected = tree.push(artist("button", &[]).attribute("aria-selected", "true"), Some(navigation));
    let underline = tree.push(Element::pseudo(PseudoElement::After), Some(selected));
    let style = sheet.compute(&tree, underline, &defaults);
    assert_eq!(style.patch.background, Color::parse("#a54674"));
    // Only its colour is authored; the generated underline still paints its
    // original 3 px thickness from the complete cascading declarations.
    assert_eq!(style.patch.height,None);
    assert_eq!(style.generated_paint_patch().height,Some(Length::Px(3.)));
}

#[test]
fn echo_song_list_flattens_the_people_search_card() {
    let sheet = NativeStylesheet::parse("").unwrap();
    let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(crate::ThemeTone::PureWhite));
    let mut tree = ElementTree::default();
    let body = tree.push(Element::new("body", &[]), None);
    let page = tree.push(Element::new("div", &["song-echo"]).attribute("data-v-te-song-list", ""), Some(body));
    let host = tree.push(Element::new("div", &[]), Some(page));
    let card = tree.push(Element::new("section", &["exploration-search"]).attribute("data-v-te-exploration-search", ""), Some(host));
    let style = sheet.compute(&tree, card, &defaults);
    assert_eq!(style.properties["padding-left"], "22px");
    assert_eq!(style.properties["border-top-left-radius"], "22px");
    let plain = tree.push(Element::new("section", &["exploration-search"]).attribute("data-v-te-exploration-search", ""), Some(body));
    assert_eq!(sheet.compute(&tree, plain, &defaults).properties["padding-left"], "16px");
}
