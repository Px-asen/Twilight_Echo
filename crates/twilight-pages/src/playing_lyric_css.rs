//! PlayingMusic and PlayingLyricLine retain their distinct Vue scope boundaries.
use super::*;
use gpui::{prelude::*, App, Div, FontStyle, FontWeight, Stateful, Styled, Window, px};
use twilight_theme::native_style::{Element, Length};
use twilight_ui::native_style_scope::{NativeStyleScope, scope};

pub(super) const LINE_COMPONENT: &str = "data-v-te-playing-lyric-line";
pub(super) const WORD_COMPONENT: &str = "data-v-te-playing-lyric-words";

pub(super) fn content(classes: &[&str]) -> Element {
    Element::new("span", classes).attribute(LINE_COMPONENT, "")
}

fn font_family(style: &LyricsTextStyle) -> String {
    match style.font_family {
        LyricsFontFamily::Custom if !style.custom_font_family.trim().is_empty() =>
            format!("{}, 'Microsoft YaHei', sans-serif", serde_json::to_string(style.custom_font_family.trim()).unwrap()),
        LyricsFontFamily::System => "system-ui, -apple-system, 'Segoe UI', 'Microsoft YaHei', sans-serif".into(),
        LyricsFontFamily::Inter => "'Inter', 'MiSans', 'Microsoft YaHei', sans-serif".into(),
        LyricsFontFamily::Lxgw => "'LXGW WenKai', '霞鹜文楷', 'KaiTi', 'STKaiti', 'MiSans', 'Microsoft YaHei', serif".into(),
        LyricsFontFamily::Sarasa => "'Sarasa Gothic SC', 'MiSans', 'Microsoft YaHei', sans-serif".into(),
        LyricsFontFamily::Comic => "'Comic Sans MS', 'MiSans', 'Microsoft YaHei', sans-serif".into(),
        _ => "inherit".into(),
    }
}

pub(super) fn settings(mut node: Element, style: &LyricsTextStyle, target: &str) -> Element {
    let token = match target { "active" => "active-text", "translation" => "translation", "romanization" => "romanization", "harmony" => "harmony", _ => "text" };
    let active = match target { "translation" => "translation-active", "romanization" => "romanization-active", "harmony" => "harmony-active", _ => "active-text" };
    let color = |token: &str| if style.color_mode == LyricsColorMode::Custom { style.color.clone() } else {
        let fallback = match token {
            "active-text" => "#fff", "harmony" => "rgba(255,255,255,.48)",
            "harmony-active" => "rgba(255,255,255,.62)", "translation" => "rgba(255,255,255,.58)",
            "translation-active" => "rgba(255,255,255,.82)", "romanization" => "rgba(255,255,255,.46)",
            "romanization-active" => "rgba(255,255,255,.72)", _ => "rgba(255,255,255,.42)",
        };
        format!("var(--te-playback-lyric-{token}, {fallback})")
    };
    let tint = format!("color-mix(in srgb, {} {}%, transparent)", style.background_color, style.background_opacity);
    let background = if style.background_style == LyricsBackgroundStyle::None {
        if target == "active" { "var(--te-playback-lyric-active-surface, transparent)".into() } else { "transparent".into() }
    } else { tint.clone() };
    for (name, value) in [
        ("font-family", font_family(style)),
        ("font-size", format!("{}px", style.font_size)),
        ("font-weight", style.font_weight.to_string()),
        ("font-style", if style.italic { "italic" } else { "normal" }.into()),
        ("line-height", style.line_height.to_string()),
        ("letter-spacing", format!("{}em", style.letter_spacing)),
        ("align", match style.align { LyricsAlign::Left => "left", LyricsAlign::Right => "right", LyricsAlign::Center => "center" }.into()),
        ("color", color(token)), ("active-color", color(active)),
        ("opacity", (style.opacity / 100.).to_string()),
        ("background", background),
        ("background-image", if style.background_style == LyricsBackgroundStyle::Gradient { format!("linear-gradient(135deg, {tint}, transparent)") } else { "none".into() }),
        ("backdrop-filter", if style.background_style == LyricsBackgroundStyle::Glass && target == "active" { "blur(16px) saturate(130%)" } else { "none" }.into()),
    ] { node.inline.insert(format!("--lyric-style-{name}"), value); }
    node
}

pub(super) fn column(appearance: &LyricsAppearanceSettings, pending: bool) -> Element {
    let mut node = css::semantic("section", &["lyrics-column", "lyrics-column--depth"]);
    if pending { node.classes.push("lyrics-column--pending".into()); }
    if !appearance.karaoke_enabled { node.classes.push("lyrics-column--karaoke-disabled".into()); }
    for (name, value) in [
        ("font-size", format!("{}px", appearance.font_size)),
        ("font-weight", appearance.font_weight.to_string()),
        ("line-height", appearance.line_height.to_string()),
        ("translation-spacing", format!("{}px", appearance.translation_spacing)),
        ("font-family", font_family(&appearance.styles.active)),
    ] { node.inline.insert(format!("--te-lyric-{name}"), value); }
    if appearance.color_mode == LyricsColorMode::Custom {
        for (name, value) in [
            ("text", appearance.text_color.clone()),
            ("active-text", appearance.active_color.clone()),
            ("karaoke", appearance.karaoke_color.clone()),
            ("translation", format!("color-mix(in srgb, {} 72%, transparent)", appearance.text_color)),
            ("translation-active", format!("color-mix(in srgb, {} 82%, transparent)", appearance.active_color)),
            ("harmony", format!("color-mix(in srgb, {} 58%, transparent)", appearance.text_color)),
            ("harmony-active", format!("color-mix(in srgb, {} 68%, transparent)", appearance.active_color)),
            ("romanization", format!("color-mix(in srgb, {} 58%, transparent)", appearance.text_color)),
            ("romanization-active", format!("color-mix(in srgb, {} 72%, transparent)", appearance.active_color)),
        ] { node.inline.insert(format!("--te-playback-lyric-{name}"), value); }
    }
    node
}

pub(super) fn row(index: usize, hot: bool, anchor: bool, timed: bool, style: &LyricsTextStyle) -> Element {
    let mut node = css::semantic("button", &["lyric-row"])
        .attribute("data-lyric-index", &index.to_string());
    if hot { node.classes.extend(["active".into(), "is-singing".into(), "is-presented".into()]); }
    if anchor && timed { node.classes.push("is-anchor".into()); node.attributes.insert("aria-current".into(), "true".into()); }
    if !timed { node.classes.push("is-plain".into()); node.state.disabled = true; }
    if style.background_style != LyricsBackgroundStyle::None { node.classes.push("lyric-row--custom-background".into()); }
    settings(node, style, if hot { "active" } else { "normal" })
}

pub(super) fn surface<E: gpui::Element + Styled>(element: E, node: Element) -> NativeStyleScope<E> {
    scope(element, node).prepare(|mut element, node, window, cx| {
        if let Some(context) = twilight_ui::native_style_scope::current(window, cx) {
            let computed = context.compute(node.clone());
            for (name, maximum, width) in [("max-width", true, true), ("min-width", false, true), ("max-height", true, false), ("min-height", false, false)] {
                if let Some(value) = computed.authored_property(name).and_then(|value| length(value, computed.font_px, window)) {
                    let size = if maximum { &mut element.style().max_size } else { &mut element.style().min_size };
                    if width { size.width = Some(px(value).into()); } else { size.height = Some(px(value).into()); }
                }
            }
        }
        element
    })
}

pub(super) fn row_surface(element: Stateful<Div>, node: Element, audit: String, button: bool) -> NativeStyleScope<Stateful<Div>> {
    scope(element, node).prepare(move |mut element, node, window, cx| {
        let mut outline = None;
        if button {
            // Each mounted lyric keeps its handle when it becomes the singing row.
            let focus = window.use_keyed_state("lyric-key-focus", cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone();
            node.state.focus = focus.is_focused(window);
            node.state.focus_visible = node.state.focus && window.last_input_was_keyboard();
            element = element.track_focus(&focus);
            if node.state.focus_visible {
                outline = if twilight_ui::native_style_scope::current(window, cx).is_some() {
                    twilight_ui::native_style_scope::ControlStyle::new(node.clone(), window, cx).solid_outline()
                } else {
                    // The native default has no Workshop stylesheet scope. It
                    // still uses base.css's shared keyboard outline and token.
                    let theme = twilight_ui::ActiveThemeState::for_window(window, cx).map(|t| t.playback_theme());
                    let color = theme.and_then(|t| t.tokens.color_opt("--te-navigation-indicator"))
                        .or_else(|| theme.and_then(|t| t.tokens.color_opt("--te-primary-500")))
                        .unwrap_or_else(|| gpui::rgb(0x3b82f6).into());
                    Some((px(2.), px(2.), color, px(18.)))
                };
                if let Some((width, offset, color, radius)) = outline {
                    let edge = -(width + offset);
                    element = element.child(div().absolute().top(edge).bottom(edge).left(edge).right(edge)
                        .border(width).border_color(color).rounded((radius - edge).max(px(0.))));
                }
            }
        }
        let hover = window.use_keyed_state(format!("{audit}-hover"), cx, |_, _| false);
        node.state.hover = *hover.read(cx);
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            let style = twilight_ui::native_style_scope::current(window, cx).map(|context| context.compute(node.clone()));
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(audit.clone(), serde_json::json!({"properties":style.as_ref().map(|s| &s.properties),"fontPx":style.as_ref().map(|s| s.font_px),"classes":node.classes,"hover":node.state.hover,"focus":node.state.focus,"focusVisible":node.state.focus_visible,"disabled":node.state.disabled,"current":node.attributes.get("aria-current"),"outline":outline.map(|(width, offset, color, radius)| serde_json::json!({"width":width.as_f32(),"offset":offset.as_f32(),"radius":radius.as_f32(),"color":color}))}).to_string());
        }
        element.on_hover(move |value, _, cx| {
            hover.update(cx, |hover, cx| { if *hover != *value { *hover = *value; cx.notify(); } });
        })
    }).style_states(|element, css| element.hover(move |style| css.hover(style)))
}

pub(super) fn text(element: Div, node: Element, audit: String) -> NativeStyleScope<Div> {
    scope(element, node).prepare(move |mut element, node, window, cx| {
        if let Some(context) = twilight_ui::native_style_scope::current(window, cx) {
            let style = context.compute(node.clone());
            // Glyph layout uses the winning values, including original scoped rules.
            // It must not retain the settings' old font after an authored override.
            element = element.text_size(px(style.font_px));
            if let Some(value) = style.properties.get("line-height") {
                let height = value.parse::<f32>().ok().map(|n| n * style.font_px)
                    .or_else(|| length(value, style.font_px, window));
                if let Some(height) = height { element = element.line_height(px(height)); }
            }
            if let Some(value) = style.properties.get("color").and_then(|v| twilight_ui::parse_css_color(v)) { element = element.text_color(value); }
            if let Some(value) = style.properties.get("font-weight").and_then(|v| v.parse::<f32>().ok()) { element = element.font_weight(FontWeight(value)); }
            if let Some(value) = style.properties.get("font-family").filter(|v| v.as_str() != "inherit") {
                if let Some(family) = value.split(',').next().map(|v| v.trim().trim_matches(['\'', '"'])).filter(|v| !v.is_empty()) {
                    element = element.font_family(if family == "system-ui" { "Segoe UI".to_owned() } else { family.to_owned() });
                }
            }
            if let Some(value) = style.properties.get("font-style") { element.style().text.font_style = Some(if value == "italic" { FontStyle::Italic } else { FontStyle::Normal }); }
            if let Some(value) = style.properties.get("opacity").and_then(|v| v.parse::<f32>().ok()) { element = element.opacity(value); }
            if let Some(value) = style.properties.get("text-align") { element = match value.as_str() { "left" | "start" => element.text_left(), "right" | "end" => element.text_right(), _ => element.text_center() }; }
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(audit.clone(), serde_json::json!({"properties":style.properties,"fontPx":style.font_px}).to_string());
            }
        }
        element.on_children_prepainted(move |bounds, _, cx| twilight_ui::audit::record(audit.clone(), bounds, cx))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_theme::native_style::{Color, ElementTree, NativeStylesheet};

    fn compute(css: &str, hot: bool, target: &str) -> twilight_theme::native_style::ComputedStyle {
        let sheet = NativeStylesheet::parse(css).unwrap();
        let mut tree = ElementTree::default();
        let html = tree.push(Element::new("html", &[]).attribute("data-theme", "pureWhite"), None);
        let body = tree.push(Element::new("body", &[]), Some(html));
        let root = tree.push(super::super::css::semantic("div", &["playing-music"]), Some(body));
        // Exercise the layer sizes independently of the current preset defaults.
        let mut appearance = LyricsAppearanceSettings::default();
        appearance.styles.normal.font_size = 18.;
        appearance.styles.translation.font_size = 14.;
        let column = tree.push(column(&appearance, false), Some(root));
        let list = tree.push(super::super::css::semantic("div", &["lyrics-list"]), Some(column));
        let row = tree.push(row(0, hot, true, true, if hot { &appearance.styles.active } else { &appearance.styles.normal }), Some(list));
        let body = tree.push(content(&["lyric-row-content"]).attribute(super::super::css::COMPONENT, ""), Some(row));
        let text = if target == "row" { row } else if target == "translation" {
            tree.push(settings(content(&["lyric-translation"]), &appearance.styles.translation, "translation"), Some(body))
        } else { tree.push(content(&["lyric-text"]), Some(body)) };
        let defaults = twilight_theme::theme_tokens_to_css_variables(&twilight_theme::twilight_default_tokens(twilight_theme::ThemeTone::PureWhite));
        sheet.compute(&tree, text, &defaults)
    }

    #[test]
    fn original_child_scope_beats_normal_font_but_direct_text_color_wins() {
        let style = compute(".lyric-text{font-size:11px;color:#ee3344}", false, "text");
        assert_eq!(style.font_px, 18.);
        assert_eq!(style.patch.color, Color::parse("#ee3344"));
        assert!(style.patch.font_size.is_none());
    }

    #[test]
    fn active_important_font_and_row_padding_keep_original_clear_background() {
        let css = ".playing-music button.lyric-row{padding:18px 24px!important;background:#123456!important}.playing-music .lyric-row.active .lyric-text{font-size:25px!important;line-height:1.45!important}";
        let text = compute(css, true, "text");
        assert_eq!(text.font_px, 25.);
        assert_eq!(text.properties.get("line-height").map(String::as_str), Some("1.45"));
        let row = compute(css, true, "row");
        assert_eq!(row.patch.padding[0], Some(Length::Px(18.)));
        assert_eq!(Color::parse(&row.properties["background-color"]), Color::parse("transparent"));
    }

    #[test]
    fn inline_lyric_color_alias_consumes_the_column_variable() {
        let style = compute(".playing-music .lyrics-column{--te-playback-lyric-translation:#b1dbc7}", false, "translation");
        assert_eq!(Color::parse(&style.properties["color"]), Color::parse("#b1dbc7"));
        assert_eq!(style.font_px, 14.);
    }

    #[test]
    fn lyric_list_keeps_authored_maximum_for_native_layout() {
        let sheet = NativeStylesheet::parse(".playing-music .lyrics-list{max-width:510px!important}").unwrap();
        let mut tree = ElementTree::default();
        let root = tree.push(super::super::css::semantic("div", &["playing-music"]), None);
        let list = tree.push(super::super::css::semantic("div", &["lyrics-list"]), Some(root));
        let computed = sheet.compute(&tree, list, &Default::default());
        assert_eq!(computed.authored_property("max-width"), Some("510px"));
    }

    #[test]
    fn singing_support_translation_keeps_harmony_color_fallback() {
        let sheet = NativeStylesheet::parse("").unwrap();
        let mut tree = ElementTree::default();
        let html = tree.push(Element::new("html", &[]), None);
        let body = tree.push(Element::new("body", &[]), Some(html));
        let root = tree.push(super::super::css::semantic("div", &["playing-music"]), Some(body));
        let appearance = LyricsAppearanceSettings::default();
        let column = tree.push(column(&appearance, false), Some(root));
        let row = tree.push(row(0, true, true, true, &appearance.styles.active), Some(column));
        let content = tree.push(content(&["lyric-row-content"]), Some(row));
        let translation = tree.push(settings(super::content(&["lyric-voice-translation"]), &appearance.styles.harmony, "harmony"), Some(content));
        let style = sheet.compute(&tree, translation, &Default::default());
        assert_eq!(Color::parse(&style.properties["color"]), Color::parse("rgba(255,255,255,.62)"));
        assert_eq!(style.properties["opacity"], ".62");
    }
}

pub(super) fn length(value: &str, font: f32, window: &Window) -> Option<f32> {
    Some(match Length::parse(value)? {
        Length::Px(n) => n, Length::Em(n) => n * font,
        Length::Rem(n) => n * window.rem_size().as_f32(),
        Length::Vw(n) => n * window.viewport_size().width.as_f32() / 100.,
        Length::Vh(n) => n * window.viewport_size().height.as_f32() / 100.,
        _ => return None,
    })
}
