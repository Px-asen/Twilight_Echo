//! Original shell semantics over the existing native layout and event handlers.
use gpui::{Div, Element, Hsla, Stateful, Styled, prelude::*, px};
use twilight_ui::native_style_scope::{NativeStyleScope, scope};

#[derive(gpui::IntoElement)]
pub(crate) struct Icon(pub twilight_theme::ThemeIconSlot, pub f32);
impl gpui::RenderOnce for Icon {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        twilight_ui::ThemeIcon::new(self.0)
            .size(px(self.1))
            .color(window.text_style().color)
    }
}

#[derive(gpui::IntoElement)]
pub(crate) struct PrimeIcon(pub &'static str, pub f32);
impl gpui::RenderOnce for PrimeIcon {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        twilight_ui::icons::prime_icon(self.0, px(self.1), window.text_style().color)
    }
}

/// Navigation glyphs have their own original color rule. Text colors on the
/// button inherit into its label; they do not erase `.item-icon`'s own color.
#[derive(gpui::IntoElement)]
pub(crate) struct NavigationIcon(pub twilight_theme::ThemeIconSlot, pub f32, pub bool);
impl gpui::RenderOnce for NavigationIcon {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let context = twilight_ui::native_style_scope::current(window, cx);
        let theme = twilight_ui::ActiveThemeState::for_window(window, cx);
        let fallback = if self.2 {
            window.text_style().color
        } else {
            theme
                .as_ref()
                .map(|t| t.tokens.color("navigation.icon"))
                .unwrap_or(window.text_style().color)
        };
        let color = context
            .as_ref()
            .and_then(|c| {
                c.current_style()
                    .properties
                    .get("color")
                    .and_then(|v| twilight_ui::theme_cx::parse_css_color(v))
            })
            .unwrap_or(fallback);
        let hover = theme
            .as_ref()
            .map(|t| t.tokens.color("navigation.hoverText"))
            .unwrap_or(color);
        gpui::div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(color)
            .when(context.is_none() && !self.2, |d| {
                d.group_hover("shell-css-button", |s| s.text_color(hover))
            })
            .child(
                if self.0 == twilight_theme::ThemeIconSlot::NavigationLayers {
                    PrimeIcon("pencil", self.1).into_any_element()
                } else {
                    Icon(self.0, self.1).into_any_element()
                },
            )
    }
}

pub(crate) const PLAYER: &str = "data-v-te-player-bar";
pub(crate) const NAV: &str = "data-v-te-side-menu";

pub(crate) fn surface<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
    component: &str,
) -> NativeStyleScope<E> {
    scope(
        element,
        twilight_theme::native_style::Element::new(tag, classes).attribute(component, ""),
    )
}

pub(crate) fn button(
    element: Stateful<Div>,
    classes: &[&str],
    component: &str,
    hover_background: Option<Hsla>,
    focus_border: Option<(f32, Hsla)>,
) -> NativeStyleScope<Stateful<Div>> {
    surface(
        element.group("shell-css-button"),
        "button",
        classes,
        component,
    )
    .prepare(|element, semantic, window, cx| {
        let id = Element::id(&element).expect("shell buttons have stable IDs");
        let hovered = window.use_keyed_state(format!("shell-css-hover-{id}"), cx, |_, _| false);
        semantic.state.hover = *hovered.read(cx);
        element.on_hover(move |value, _, cx| {
            hovered.update(cx, |state, cx| {
                if *state != *value {
                    *state = *value;
                    cx.notify();
                }
            });
        })
    })
    .style_states(move |element, css| {
        let hover = css.clone();
        let active = css.clone();
        let focus = css.clone();
        element
            .hover(move |style| {
                hover.hover(if let Some(color) = hover_background {
                    style.bg(color)
                } else {
                    style
                })
            })
            .active(move |style| active.active(style))
            .focus_visible(move |style| {
                focus.focus_visible(if let Some((width, color)) = focus_border {
                    style.border(px(width)).border_color(color)
                } else {
                    style
                })
            })
    })
}
