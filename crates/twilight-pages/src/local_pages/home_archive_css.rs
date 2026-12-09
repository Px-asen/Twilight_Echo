//! ArchiveHome and ArchiveArtwork retain their own Vue component ancestry.
use super::super::home_shelves_css as shelves;
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};
use twilight_theme::native_style::{ComputedStyle, Element as CssElement};
use twilight_ui::native_style_scope::{NativeStyleScope, scope};

pub(super) const HOME: &str = "data-v-te-archive-home";
pub(super) const ARTWORK: &str = "data-v-te-archive-artwork";

pub(super) trait ArchiveElement: Element + Styled + Sized {
    fn arc(self, tag: &str, classes: &[&str]) -> NativeStyleScope<Self> {
        surface(self, tag, classes)
    }
    fn arc_named(
        self,
        tag: &str,
        classes: &[&str],
        id: impl Into<String>,
    ) -> NativeStyleScope<Self> {
        named_node(self, semantic(tag, classes), id.into())
    }
}
impl<E: Element + Styled> ArchiveElement for E {}

pub(super) fn semantic(tag: &str, classes: &[&str]) -> CssElement {
    CssElement::new(tag, classes).attribute(HOME, "")
}
pub(in crate::local_pages) fn surface<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    node(element, semantic(tag, classes))
}
pub(super) fn node<E: Element + Styled>(element: E, semantic: CssElement) -> NativeStyleScope<E> {
    let key = format!("archive-{}-{}", semantic.tag, semantic.classes.join("."));
    named_node(element, semantic, key)
}
fn named_node<E: Element + Styled>(
    element: E,
    semantic: CssElement,
    key: String,
) -> NativeStyleScope<E> {
    let style_key = key.clone();
    let host = semantic.classes.iter().any(|class| class == "archive-home");
    let discover = semantic.classes.iter().any(|class| class == "archive-discover");
    let scoped = scope(element, semantic);
    // The locator owns the scroll viewport, not Archive's browser 100vh box.
    // Descendants consume the winning original declarations as well as edits.
    let scoped = if host { scoped } else { scoped.generated_paint() };
    scoped
        .resolve_style(move |element, css, w, cx| {
            observe(&style_key, css, w, cx);
            let mut element = typography(shelves::computed_extra(element, css, w), css, w);
            if discover {
                // The unequal tracks are represented by the existing flex
                // consumer; switching it to an implicit two-row grid loses them.
                element = element.flex();
            } else if css.is_some_and(|s| s.properties.get("display").is_some_and(|v| v == "grid")
                && !s.properties.contains_key("grid-template-columns")) {
                // Single-cell place-items boxes have one in-flow child. In
                // artwork that is the monogram; the grooves and label are
                // positioned separately and must not take part in centering.
                element = element.flex().items_center().justify_center();
            }
            element
        })
        .observe_bounds(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), vec![bounds], cx)
        })
}
fn typography<E: Styled>(mut element: E, style: Option<&ComputedStyle>, window: &Window) -> E {
    if let Some(style) = style {
        element = element.text_size(px(style.font_px));
        if style.properties.get("font-family").is_some_and(|value| {
            value.split(',').next().is_some_and(|family| family.trim().trim_matches(['\'', '"']) == "Lora")
        }) {
            element = element.font_family("Twilight Archive Serif");
        }
        if let Some(value) = style.properties.get("line-height") {
            if let Ok(factor) = value.parse::<f32>() {
                element = element.line_height(relative(factor));
            } else if let Some(percent) = value
                .strip_suffix('%')
                .and_then(|value| value.parse::<f32>().ok())
            {
                element = element.line_height(relative(percent / 100.));
            } else if let Some(height) = shelves::pixels(value, style.font_px, window) {
                element = element.line_height(px(height));
            }
        }
    }
    element
}

#[derive(IntoElement)]
pub(in crate::local_pages) struct ArchiveRoot(Stateful<Div>);
pub(in crate::local_pages) fn root(element: Stateful<Div>) -> ArchiveRoot {
    ArchiveRoot(element)
}
impl RenderOnce for ArchiveRoot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let root = surface(self.0, "main", &["archive-home", "dashboard-wrapper"])
            .css_baseline("container-type", "inline-size");
        if twilight_ui::native_style_scope::current(window, cx).is_some() {
            return root;
        }
        let theme = twilight_ui::ActiveThemeState::for_window(window, cx)
            .cloned()
            .unwrap_or_default();
        let mut attributes = theme.runtime.data_attributes.clone();
        attributes.insert(
            "data-theme".into(),
            if theme.tone == twilight_theme::ThemeTone::Dark {
                "dark"
            } else {
                "pureWhite"
            }
            .into(),
        );
        let sheet = twilight_theme::native_style::NativeStylesheet::parse_cached("")
            .expect("empty Archive stylesheet");
        root.document(twilight_ui::native_style_scope::StyleContext::document(
            sheet,
            theme.runtime.css_variables,
            &attributes,
        ))
    }
}
pub(super) fn text(element: Div, tag: &str, classes: &[&str]) -> NativeStyleScope<Div> {
    surface(element, tag, classes)
}
pub(super) fn label(
    id: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> crate::home_text::TrackedText {
    crate::home_text::TrackedText::new(id, value)
        .css_tracking()
        .css_clamp()
        .fractional_line_height()
}
pub(super) fn after(element: Div) -> NativeStyleScope<Div> {
    scope(element, CssElement::pseudo(twilight_theme::native_style::PseudoElement::After))
        .generated_paint()
        .resolve_style(|element, css, w, _| shelves::computed_extra(element, css, w))
}
pub(super) fn artwork<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
    root: bool,
    key: String,
) -> NativeStyleScope<E> {
    let mut semantic = CssElement::new(tag, classes).attribute(ARTWORK, "");
    if root {
        semantic.attributes.insert(HOME.into(), String::new());
    }
    named_node(element, semantic, key)
}
pub(super) fn observe(id: &str, css: Option<&ComputedStyle>, w: &Window, cx: &mut App) {
    if let Some(css) = css.filter(|_| {
        cx.try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
    }) {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
            format!("archive-css-node-{:?}-{id}", w.window_handle().window_id()),
            serde_json::json!({"properties":css.properties,"font":css.font_px,"unsupported":css.patch.unsupported_values}).to_string(),
        );
    }
}

pub(super) fn activity_panel(
    contents: AnyElement,
    recent: bool,
    label: &'static str,
    ring: Hsla,
    window: &mut Window,
    cx: &mut Context<super::LocalPagesView>,
) -> NativeStyleScope<Stateful<Div>> {
    let focus = window
        .use_keyed_state("archive-activity-panel-focus", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
        .tab_stop(true);
    div()
        .mt(px(22.))
        .id("arc-activity-panel")
        .role(Role::TabPanel)
        .aria_label(label)
        .track_focus(&focus)
        .child(contents)
        .arc("div", &["archive-activity-panel"])
        .css_id("archive-activity-panel")
        .css_attribute("role", "tabpanel")
        .css_attribute("aria-labelledby", if recent { "archive-tab-recent" } else { "archive-tab-added" })
        .css_attribute("tabindex", "0")
        .prepare(move |element, semantic, window, cx| {
            semantic.state.focus = focus.is_focused(window);
            semantic.state.focus_visible = semantic.state.focus && window.last_input_was_keyboard();
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
                    "archive-focus-arc-activity-panel".into(),
                    semantic.state.focus_visible.to_string(),
                );
            }
            element.child(shelves::outline(semantic.state.focus_visible.then_some((2., 5., 2., ring))))
        })
}

/// The existing control owns clicks and keyboard actions; this adds its real
/// pointer/focus state to the CSS path traversed by all of its children.
pub(super) fn interactive(
    element: Stateful<Div>,
    mut semantic: CssElement,
    focus: Option<FocusHandle>,
    w: &mut Window,
    cx: &mut Context<super::LocalPagesView>,
) -> shelves::Painted {
    let id = gpui::Element::id(&element)
        .expect("Archive control id")
        .to_string();
    let state = w.use_keyed_state(format!("{id}-css-state"), cx, |_, _| (false, false));
    let (hovered, pressed) = *state.read(cx);
    let enabled = !semantic.state.disabled;
    let focus = if let Some(focus) = focus {
        let tab_stop = enabled && focus.tab_stop;
        focus.tab_stop(tab_stop)
    } else {
        w.use_keyed_state(format!("{id}-css-focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
            .tab_stop(enabled)
    };
    let hover_state = state.clone();
    let down_state = state.clone();
    let up_state = state;
    semantic.state.hover = hovered;
    semantic.state.active = enabled && pressed;
    let outline_focus = focus.clone();
    let element = element
        .track_focus(&focus)
        .on_hover(move |hover, _, cx| {
            hover_state.update(cx, |state, cx| {
                state.0 = *hover;
                if !hover {
                    state.1 = false;
                }
                cx.notify();
            })
        })
        .when(enabled, |d| {
            d.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                down_state.update(cx, |state, cx| {
                    state.1 = true;
                    cx.notify();
                })
            })
            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                up_state.update(cx, |state, cx| {
                    state.1 = false;
                    cx.notify();
                })
            })
        });
    let pose = Rc::new(Cell::new(shelves::Pose::default()));
    let resolved = pose.clone();
    let bounds_id = id.clone();
    let focus_id = format!("archive-focus-{id}");
    let child = scope(element, semantic)
        .generated_paint()
        .observe_bounds(move |bounds, _, cx| {
            twilight_ui::audit::record(bounds_id.clone(), vec![bounds], cx)
        })
        .prepare(move |element, semantic, w, cx| {
            semantic.state.focus = focus.is_focused(w);
            semantic.state.focus_visible = semantic.state.focus && w.last_input_was_keyboard();
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
                    focus_id.clone(), semantic.state.focus_visible.to_string());
            }
            element.child(shelves::outline(
                (outline_focus.is_focused(w) && w.last_input_was_keyboard()).then_some((
                    2.,
                    5.,
                    0.,
                    w.text_style().color,
                )),
            ))
        })
        .resolve_style(move |element, css, w, cx| {
            observe(&id, css, w, cx);
            if let Some(css) = css {
                if let Some(value) = css
                    .properties.get("transform").map(String::as_str)
                    .and_then(|v| shelves::transform(v, css.font_px, w))
                {
                    resolved.set(value);
                }
            }
            let mut element = typography(shelves::computed_extra(element, css, w), css, w);
            if css.is_some_and(|s| s.properties.get("display").is_some_and(|v| v == "grid")
                && !s.properties.contains_key("grid-template-columns")) {
                element = element.flex().items_center().justify_center();
            }
            element
        })
        .into_any_element();
    shelves::Painted { child, pose }
}

pub(super) fn grid(
    element: Div,
    mut semantic: CssElement,
    columns: u16,
    inline: bool,
) -> NativeStyleScope<Div> {
    if inline {
        semantic.inline.insert(
            "grid-template-columns".into(),
            format!("repeat({columns}, minmax(0, 1fr))"),
        );
    }
    scope(element, semantic).generated_paint().resolve_style(|mut element, css, w, _| {
        element = typography(shelves::computed_extra(element, css, w), css, w);
        if let Some(value) = css.and_then(|s| s.properties.get("grid-template-columns").map(String::as_str)) {
            let value = value.replace(' ', "");
            if matches!(value.as_str(), "1fr" | "minmax(0,1fr)" | "minmax(0px,1fr)") {
                element = element.grid_cols(1);
            }
            if let Some((n, track)) = value
                .strip_prefix("repeat(")
                .and_then(|v| v.strip_suffix(')'))
                .and_then(|v| v.split_once(','))
            {
                if matches!(track, "1fr" | "minmax(0,1fr)" | "minmax(0px,1fr)") {
                    if let Ok(n) = n.parse::<u16>() {
                        if n > 0 {
                            element = element.grid_cols(n);
                        }
                    }
                }
            }
        }
        element
    })
}
