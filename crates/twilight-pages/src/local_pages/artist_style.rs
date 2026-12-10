//! Artist pages share SongList's measured container and its existing CSS adapter.
use super::collection_grid::css;
use gpui::{prelude::*, *};
use twilight_theme::native_style::{ComputedStyle, Element as Node, PseudoElement};
use twilight_ui::native_style_scope::{NativeStyleScope, StyleContext, current};

pub const DETAIL: &str = "data-v-te-artist-detail";
pub const IDENTITY: &str = "data-v-te-artist-identity";
pub const MANAGER: &str = "data-v-te-artist-manager";
pub const CREDIT: &str = "data-v-te-artist-image-credit";
pub const ATTRIBUTION: &str = "data-v-te-metadata-attribution";
pub const INTRODUCTION: &str = "data-v-te-introduction-editor";
pub const PERSONAL: &str = "data-v-te-personal-metadata";
pub const PREFERENCES: &str = "data-v-te-personal-preferences";

pub fn semantic(tag: &str, classes: &[&str]) -> Node {
    Node::new(tag, classes).attribute(DETAIL, "")
}
pub fn album_card() -> Node {
    css::album_card().attribute(DETAIL, "")
}
pub fn node<E: Element + Styled>(element: E, semantic: Node) -> NativeStyleScope<E> {
    css::node(element, semantic).resolve_style(|element, style, w, _| native_box(element, style, w))
}
pub fn native_box<E: Styled>(element: E, style: Option<&ComputedStyle>, w: &Window) -> E {
        let mut element = css::extra(element, style, w);
        if let Some(style) = style {
            // These artist panels draw a single physical divider. Their CSS
            // color is not uniform across all four edges, as GPUI requires.
            let mut color = None;
            let mut mixed = false;
            for edge in ["top", "right", "bottom", "left"] {
                if style.properties.get(&format!("border-{edge}-style")).is_some_and(|v| v != "none" && v != "hidden")
                    && number(style, &format!("border-{edge}-width"), 0., w) > 0.
                    && let Some(ink) = style.properties.get(&format!("border-{edge}-color"))
                        .and_then(|v| twilight_ui::parse_css_color(v))
                {
                    if color.is_some_and(|previous| previous != ink) { mixed = true; }
                    color = Some(ink);
                }
            }
            if let Some(ink) = color.filter(|_| !mixed) { element = element.border_color(ink); }
        }
        element
}
pub fn surface<E: Element + Styled>(element: E, tag: &str, classes: &[&str]) -> NativeStyleScope<E> {
    node(element, semantic(tag, classes))
}
pub fn text(tag: &str, classes: &[&str], value: impl Into<SharedString>) -> NativeStyleScope<Div> {
    surface(div().min_w_0().child(value.into()), tag, classes)
}
pub fn control(element: Stateful<Div>, semantic: Node, focus: FocusHandle) -> AnyElement {
    css::interactive(element, semantic, focus)
}
#[derive(IntoElement)]
pub struct Control { element: Stateful<Div>, semantic: Node }
pub fn button(element: Stateful<Div>, semantic: Node) -> Control {
    Control { element, semantic }
}
impl RenderOnce for Control {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = gpui::Element::id(&self.element).expect("artist control ID").to_string();
        let stop = !self.semantic.state.disabled
            && self.semantic.attributes.get("tabindex").is_none_or(|v| v != "-1");
        let focus = window.use_keyed_state(format!("artist-control-focus-{id}"), cx,
            |_, cx| cx.focus_handle()).read(cx).clone().tab_stop(stop);
        control(self.element, self.semantic, focus)
    }
}
pub fn number(style: &ComputedStyle, property: &str, fallback: f32, window: &Window) -> f32 {
    css::number(style, property, fallback, window)
}
pub fn container_length(style: &ComputedStyle, property: &str, width: f32, w: &Window) -> Option<f32> {
    style.inline_container_length(property, width, twilight_theme::native_style::MediaEnvironment::viewport(
        w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32(),
    ))
}
pub fn line(style: &ComputedStyle, fallback: f32, window: &Window) -> f32 {
    css::line(style, fallback, window)
}
pub fn container_width(context: Option<&StyleContext>, window: &Window) -> f32 {
    context.and_then(|c| c.ancestor_style("song-list").or_else(|| {
        let style = c.current_style();
        style.content_size.is_some().then_some(style)
    })).and_then(|s| s.content_size).map(|s| s.width)
        .unwrap_or_else(|| (window.viewport_size().width.as_f32() - 106.).max(1.))
}
/// Descendants lay out inside the scrollbar gutter without changing cqw.
pub fn content_width(context: Option<&StyleContext>, query_width: f32) -> f32 {
    let gutter = context.and_then(|c| c.ancestor_style("song-list"))
        .and_then(|s| s.properties.get("--te-native-artist-scroll-gutter").and_then(|g| g.parse::<f32>().ok()))
        .unwrap_or_default();
    (query_width - gutter).max(1.)
}
pub fn grid_columns(style: &ComputedStyle, fallback: usize) -> usize {
    style.properties.get("grid-template-columns").and_then(|v| css::columns(v))
        .and_then(|v| match v { css::Columns::Fixed(n) => Some(n), _ => None })
        .unwrap_or(fallback)
}
pub fn fitted_columns(style: &ComputedStyle, width: f32, gap: f32, count: usize) -> usize {
    match style.properties.get("grid-template-columns").and_then(|v| css::columns(v)) {
        Some(css::Columns::Fixed(n)) => n,
        Some(css::Columns::Fill(min)) => (((width + gap) / (min + gap)).floor().max(1.) as usize).min(count.max(1)),
        None => (((width + gap) / (250. + gap)).floor().max(1.) as usize).min(count.max(1)),
    }
}

/// The source uses a two-track fractional grid, then a single track at the
/// measured SongList breakpoint. Flex gives those tracks the same allocation.
pub fn portrait_fraction(style: &ComputedStyle) -> Option<f32> {
    let tracks = style.properties.get("grid-template-columns")?.trim();
    if tracks == "1fr" || tracks == "minmax(0, 1fr)" || tracks == "minmax(0px, 1fr)" {
        return None;
    }
    let weights: Vec<_> = tracks.split("fr")
        .take(2)
        .filter_map(|part| part.rsplit(|c: char| !(c.is_ascii_digit() || c == '.'))
            .next().and_then(|v| v.parse::<f32>().ok()))
        .collect();
    (weights.len() == 2 && weights.iter().all(|v| *v > 0.))
        .then(|| weights[1] / (weights[0] + weights[1]))
}

pub fn portrait_min_width(style: &ComputedStyle) -> f32 {
    style.properties.get("grid-template-columns").and_then(|tracks| tracks.rsplit_once("minmax("))
        .and_then(|(_, last)| last.split(',').next())
        .and_then(twilight_theme::native_style::Length::parse)
        .and_then(|value| match value { twilight_theme::native_style::Length::Px(v) => Some(v), _ => None })
        .unwrap_or(260.)
}

#[derive(IntoElement)]
pub struct After;
impl RenderOnce for After {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(context) = current(w, cx) else { return div().absolute().size_0().into_any_element() };
        let semantic = Node::pseudo(PseudoElement::After);
        let style = context.compute(semantic.clone());
        if style.properties.get("content").is_none_or(|v| matches!(v.as_str(), "none" | "normal")) {
            return div().absolute().size_0().into_any_element();
        }
        node(div().absolute().flex_shrink_0(), semantic).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{ComputedStyle, portrait_fraction, portrait_min_width};
    #[test]
    fn source_hero_tracks_keep_their_fraction_and_single_column_order() {
        let mut style = ComputedStyle::default();
        style.properties.insert("grid-template-columns".into(), "minmax(0, 1.2fr) minmax(260px, 0.8fr)".into());
        assert_eq!(portrait_fraction(&style), Some(0.4));
        assert_eq!(portrait_min_width(&style), 260.);
        style.properties.insert("grid-template-columns".into(), "1fr".into());
        assert_eq!(portrait_fraction(&style), None);
        style.properties.insert("grid-template-columns".into(), "minmax(0, 1fr) minmax(240px, 2fr)".into());
        assert!((portrait_fraction(&style).unwrap() - 2. / 3.).abs() < 0.0001);
        assert_eq!(portrait_min_width(&style), 240.);
    }
}
