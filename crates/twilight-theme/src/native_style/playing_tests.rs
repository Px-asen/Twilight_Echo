use super::*;
use serde_json::Value;

fn semantic(tag: &str, classes: &[&str]) -> Element {
    Element::new(tag, classes).attribute("data-v-te-playing-music", "")
}
fn tree(tone: &str) -> (ElementTree, usize, usize, usize, usize) {
    let mut tree = ElementTree::default();
    let html = tree.push(
        Element::new("html", &[]).attribute("data-theme", tone),
        None,
    );
    let body = tree.push(Element::new("body", &[]), Some(html));
    let main = tree.push(
        Element::new("main", &["main-content", "playing-open"]),
        Some(body),
    );
    let root = tree.push(semantic("div", &["playing-music", "bg-fluid"]), Some(main));
    let view = tree.push(semantic("div", &["playback-cover-view"]), Some(root));
    let stage = tree.push(semantic("div", &["stage"]), Some(view));
    let layout = tree.push(semantic("main", &["layout", "layout--single"]), Some(stage));
    let column = tree.push(semantic("section", &["cover-column"]), Some(layout));
    let cover = tree.push(semantic("div", &["cover-frame"]), Some(column));
    let meta = tree.push(semantic("div", &["cover-meta"]), Some(column));
    let title = tree.push(semantic("h1", &["track-title"]), Some(meta));
    let visualizer = tree.push(
        semantic("button", &["visualizer-toggle-button"]),
        Some(root),
    );
    let time = tree.push(semantic("div", &["playback-time"]), Some(root));
    let chip = tree.push(semantic("div", &["time-chip"]), Some(time));
    (tree, title, visualizer, chip, cover)
}

#[test]
fn playing_original_cascade_matches_authored_and_local_variable_styles() {
    let fixture: Value = serde_json::from_str(include_str!("playing_reference.json")).unwrap();
    for case in fixture["records"].as_array().unwrap().iter().filter(|r| {
        !r["name"].as_str().unwrap().contains("hover")
            && r["name"] != "control-focus"
            && !r["name"].as_str().unwrap().starts_with("visualizer-")
    }) {
        let name = case["name"].as_str().unwrap();
        let key = case["projectKey"].as_str().unwrap();
        let project: crate::WorkshopProject =
            serde_json::from_value(fixture["projects"][key].clone()).unwrap();
        let compiled = crate::compile_workshop_theme(&project).unwrap();
        let sheet = NativeStylesheet::parse(&compiled.css).unwrap();
        let tone = case["computed"]["theme"].as_str().unwrap();
        let (tree, title, visualizer, chip, cover) = tree(tone);
        let defaults = crate::theme_tokens_to_css_variables(&crate::twilight_default_tokens(
            if tone == "dark" {
                crate::ThemeTone::Dark
            } else {
                crate::ThemeTone::PureWhite
            },
        ));
        let environment = Some(MediaEnvironment::viewport(
            case["computed"]["viewport"][0].as_f64().unwrap() as f32,
            case["computed"]["viewport"][1].as_f64().unwrap() as f32,
        ));
        for (id, selector) in [
            (title, ".track-title"),
            (visualizer, ".visualizer-toggle-button"),
            (chip, ".time-chip"),
            (cover, ".cover-frame"),
        ] {
            let computed = sheet.compute_with_environment(&tree, id, &defaults, environment);
            let original = &case["computed"]["selectors"][selector][0];
            for (property, field) in [("color", "color"), ("background-color", "background")] {
                if selector == ".cover-frame" && property == "color" {
                    continue;
                }
                if let Some(value) = computed.properties.get(property) {
                    assert_eq!(
                        Color::parse(value),
                        Color::parse(original[field].as_str().unwrap()),
                        "{name} {selector} {property}: {value}"
                    );
                }
            }
            if key == "normal" {
                assert!(computed.patch.color.is_none(), "normal loses {selector}");
            }
            if selector == ".track-title" {
                let size = original["font"]
                    .as_str()
                    .unwrap()
                    .trim_end_matches("px")
                    .parse::<f32>()
                    .unwrap();
                assert!(
                    (computed.font_px - size).abs() < 0.01,
                    "{name} titlefont {} != {size}",
                    computed.font_px
                );
                if key == "variables" {
                    assert_eq!(
                        computed.patch.color,
                        Color::parse("#c7f3df"),
                        "local variables must paint"
                    );
                }
            }
            if name == "authored-600" && selector == ".visualizer-toggle-button" {
                assert_eq!(computed.authored_property("left"), Some("20px"));
            }
        }
    }
}

#[test]
fn playing_component_cascade_does_not_enter_unrelated_title_or_cached_prefix() {
    let sheet = NativeStylesheet::parse(".track-title{color:#abc123}").unwrap();
    let mut unrelated = ElementTree::default();
    let root = unrelated.push(Element::new("div", &[]), None);
    let title = unrelated.push(Element::new("h1", &["track-title"]), Some(root));
    assert_eq!(
        sheet
            .compute(&unrelated, title, &IndexMap::new())
            .patch
            .color,
        Color::parse("#abc123")
    );
    let mut playing = unrelated.clone();
    playing.push(semantic("div", &["playing-music"]), Some(root));
    assert!(!sheet.preserves_computed_prefix(&unrelated, &playing));
}
