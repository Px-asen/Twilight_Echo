mod preferences;
mod shelves;
mod credits;
mod layout;
mod manager;
mod editors;
mod portrait;
mod echo;
use credits::credit;
use super::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, FontWeight, Hsla, ObjectFit, Render, SharedString, Window,
    div, img, px,
};
use twilight_ui::{ActiveThemeState, BohrInput, BohrSelect, SelectOption, BohrPalette, icons::prime_icon};
use twilight_pages::local_pages::artist_style as css;
use twilight_theme::native_style::Element as Node;
use gpui::Role;
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn val<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn label(s: &str) -> &str {
    match s.strip_prefix("platform.").unwrap_or(s) {
        "wikipedia" => "Wikipedia",
        "musicbrainz" => "MusicBrainz",
        "ncm" => "网易云音乐",
        "qq" => "QQ 音乐",
        "public-artwork" => "公开图片",
        "apple" => "Apple Music",
        "fanarttv" => "fanart.tv",
        n => n,
    }
}
fn audit(key: &str, b: impl IntoElement) -> Div {
    let id = format!("artist-{key}");
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx))
        .child(b)
}
fn button(
    id: impl Into<String>,
    title: impl Into<String>,
    on: bool,
    enabled: bool,
    p: &BohrPalette,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = id.into();
    let title = title.into();
    let _ = (on, p);
    let b = row()
        .id(SharedString::from(format!("artist-{id}")))
        .role(Role::Button).aria_label(title.clone())
        .when(enabled, |b| b.cursor_pointer().on_click(action))
        .child(title);
    let mut node = css::semantic("button", &["artist-text-button"]);
    node.state.disabled = !enabled;
    audit(&id, css::button(b, node)).into_any_element()
}

fn component_node(marker: &str, tag: &str, classes: &[&str]) -> Node {
    Node::new(tag, classes).attribute(marker, "")
}
fn component<E: gpui::Element + Styled>(element: E, marker: &str, tag: &str, classes: &[&str])
    -> twilight_ui::native_style_scope::NativeStyleScope<E>
{
    css::node(element, component_node(marker, tag, classes))
}
fn component_text(marker: &str, tag: &str, classes: &[&str], value: impl Into<String>) -> AnyElement {
    component(div().min_w_0().child(value.into()), marker, tag, classes).into_any_element()
}
fn component_button(
    marker: &str, id: &str, title: &str, classes: &[&str], enabled: bool, pressed: Option<bool>,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut semantic = component_node(marker, "button", classes);
    semantic.state.disabled = !enabled;
    if let Some(pressed) = pressed {
        semantic = semantic.attribute("aria-pressed", if pressed { "true" } else { "false" });
    }
    let control = row().id(SharedString::from(format!("artist-{id}"))).role(Role::Button)
        .aria_label(title.to_owned()).when_some(pressed, |d, pressed| d.aria_toggled(if pressed { gpui::Toggled::True } else { gpui::Toggled::False }))
        .child(title.to_owned()).when(enabled, |d| d.cursor_pointer().on_click(action));
    audit(id, css::button(control, semantic)).into_any_element()
}
fn component_status(marker: &str, id: &str, value: impl Into<String>, error: bool, classes: &[&str]) -> AnyElement {
    component(div().id(SharedString::from(format!("artist-{id}")))
        .role(if error { Role::Alert } else { Role::Status }).child(value.into()), marker, "p", classes).into_any_element()
}
