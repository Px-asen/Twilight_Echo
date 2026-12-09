//! The search controls use the production streaming stylesheet for resting,
//! selected, disabled and hover ink. Each control owns its own reversible clock.
use super::*;
use std::sync::{Arc, OnceLock};
use twilight_theme::native_style::{Color, Element as Node, NativeStylesheet};
use twilight_ui::native_style_scope::{StyleContext, current};

pub(super) fn node(tag: &str, classes: &[&str]) -> Node {
    Node::new(tag, classes).attribute("data-v-te-streaming-page", "")
}
pub(super) fn controls(w: &Window, cx: &App) -> StyleContext {
    document(w, cx).descendant(node("div", &["streaming-search-tabs"]))
}
pub(super) fn results(w: &Window, cx: &App) -> StyleContext {
    document(w, cx).descendant(
        Node::new("div", &["search-view"]).attribute("data-v-te-streaming-search", ""),
    )
}
fn document(w: &Window, cx: &App) -> StyleContext {
    let document = current(w, cx).unwrap_or_else(|| {
        let theme = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        StyleContext::from_theme(&theme).unwrap_or_else(|| {
            static BASE: OnceLock<Arc<NativeStylesheet>> = OnceLock::new();
            let sheet = BASE.get_or_init(|| {
                Arc::new(NativeStylesheet::parse("").expect("built-in search controls"))
            });
            let mut attrs = theme.runtime.data_attributes.clone();
            attrs.insert(
                "data-theme".into(),
                if theme.palette.is_dark {
                    "dark"
                } else {
                    "pureWhite"
                }
                .into(),
            );
            StyleContext::document(sheet.clone(), theme.runtime.css_variables.clone(), &attrs)
        })
    });
    document
        .with_viewport(
            w.viewport_size().width.as_f32(),
            w.viewport_size().height.as_f32(),
        )
        .descendant(node("div", &["streaming-page"]))
        .descendant(node("div", &["streaming-content"]))
}
fn ink(c: Option<Color>, fallback: Hsla) -> Hsla {
    match c {
        Some(Color::Rgba(bytes)) => gpui::rgba(u32::from_be_bytes(bytes)).into(),
        _ => fallback,
    }
}
pub(super) fn paint(
    mut d: Stateful<Div>,
    parent: &StyleContext,
    mut n: Node,
    id: &str,
    enabled: bool,
    w: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, Hsla) {
    let hot = w.use_keyed_state(format!("{id}-hovered"), cx, |_, _| false);
    n.state.hover = enabled && *hot.read(cx);
    n.state.disabled = !enabled;
    let style = parent.compute(n);
    let base = d.style().text.color.unwrap_or(w.text_style().color);
    // patch contains author overrides only. The normal component stylesheet
    // also owns the built-in hover/open colors, even with no Workshop project.
    let css_color=|key:&str|style.properties.get(key).and_then(|v|Color::parse(v));
    let color = ink(css_color("color"), base);
    let bg = d
        .style()
        .background
        .as_ref()
        .and_then(|v| v.color())
        .and_then(|v| v.as_solid())
        .unwrap_or_else(Hsla::transparent_black);
    d = d.bg(ink(css_color("background-color"), bg)).text_color(color);
    if let Some(c) = css_color("border-top-color") {
        d = d.border_color(ink(Some(c), color));
    }
    d = crate::control_transition::resolve(d, Some(&style), "search", id, w, cx);
    let presented = d.style().text.color.unwrap_or(color);
    (
        d.on_hover(move |value, w, cx| {
            if *hot.read(cx) != *value {
                hot.update(cx, |old, cx| { *old = *value; cx.notify() });
                w.refresh();
            }
        }),
        presented,
    )
}
