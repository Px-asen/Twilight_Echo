//! The search and entity panel keep separate Vue component scopes, including
//! when an entity reference opens directly from Track Info.
use gpui::{prelude::*, *};
use std::sync::{Arc, OnceLock};
use twilight_theme::native_style::{
    ComputedStyle, Element as Node, Length as CssLength, NativeStylesheet,
};
use twilight_ui::native_style_scope::{NativeStyleScope, StyleContext, current, scope};

#[derive(Clone, Copy)]
pub(super) enum Component {
    Search,
    Panel,
}
impl Component {
    fn marker(self) -> &'static str {
        match self {
            Self::Search => "data-v-te-exploration-search",
            Self::Panel => "data-v-te-music-exploration",
        }
    }
    pub(super) fn semantic(self, tag: &str, classes: &[&str]) -> Node {
        Node::new(tag, classes).attribute(self.marker(), "")
    }
    pub(super) fn surface<E: Element + Styled>(
        self,
        element: E,
        tag: &str,
        classes: &[&str],
    ) -> NativeStyleScope<E> {
        scope(element, self.semantic(tag, classes))
            .generated_paint()
            .resolve_style(|e, style, w, _| extra(e, style, w))
    }
    pub(super) fn text(
        self,
        tag: &str,
        classes: &[&str],
        value: impl Into<SharedString>,
    ) -> NativeStyleScope<Div> {
        self.surface(div().min_w_0().child(value.into()), tag, classes)
    }
}

fn length(value: &str, s: &ComputedStyle, w: &Window) -> Option<Length> {
    Some(match CssLength::parse(value)? {
        CssLength::Px(n) => px(n).into(),
        CssLength::Em(n) => px(n * s.font_px).into(),
        CssLength::Rem(n) => px(n * s.root_font_px).into(),
        CssLength::Percent(n) => relative(n / 100.).into(),
        CssLength::Vw(n) => px(n * w.viewport_size().width.as_f32() / 100.).into(),
        CssLength::Vh(n) => px(n * w.viewport_size().height.as_f32() / 100.).into(),
        CssLength::Auto => Length::Auto,
    })
}
fn extra<E: Styled>(mut e: E, style: Option<&ComputedStyle>, w: &Window) -> E {
    let Some(s) = style else { return e };
    let value = |key: &str| s.properties.get(key).map(String::as_str);
    e = match value("display") {
        Some("none") => e.hidden(),
        Some("flex" | "inline-flex") => e.flex(),
        _ => e,
    };
    e = match value("flex-direction") {
        Some("column") => e.flex_col(),
        Some("row") => e.flex_row(),
        _ => e,
    };
    e = match value("flex-wrap") {
        Some("wrap") => e.flex_wrap(),
        Some("nowrap") => e.flex_nowrap(),
        _ => e,
    };
    e = match value("align-items") {
        Some("center") => e.items_center(),
        Some("start" | "flex-start") => e.items_start(),
        Some("end" | "flex-end") => e.items_end(),
        Some("baseline") => e.items_baseline(),
        _ => e,
    };
    e = match value("justify-content") {
        Some("space-between") => e.justify_between(),
        Some("center") => e.justify_center(),
        Some("end" | "flex-end") => e.justify_end(),
        _ => e,
    };
    for (key, min, width) in [
        ("min-width", true, true),
        ("max-width", false, true),
        ("min-height", true, false),
        ("max-height", false, false),
    ] {
        if let Some(v) = value(key).and_then(|v| length(v, s, w)) {
            let size = if min {
                &mut e.style().min_size
            } else {
                &mut e.style().max_size
            };
            if width {
                size.width = Some(v);
            } else {
                size.height = Some(v);
            }
        }
    }
    if let Some(v) = value("flex-grow").and_then(|v| v.parse::<f32>().ok()) {
        e = e.flex_grow(v);
    }
    if let Some(v) = value("flex-shrink").and_then(|v| v.parse::<f32>().ok()) {
        e = e.flex_shrink(v);
    }
    if let Some(v) = value("flex-basis").and_then(|v| length(v, s, w)) {
        e = e.flex_basis(v);
    }
    if value("white-space") == Some("nowrap") {
        e = e.whitespace_nowrap();
    }
    if value("text-align") == Some("left") {
        e = e.text_left();
    }
    if let Some(v) = value("line-height") {
        if let Ok(n) = v.parse::<f32>() {
            e = e.line_height(px(n * s.font_px));
        } else if let Some(Length::Definite(DefiniteLength::Absolute(n))) = length(v, s, w) {
            e = e.line_height(n);
        }
    }
    e
}

#[derive(IntoElement)]
pub(super) struct Root {
    pub element: AnyElement,
}
impl RenderOnce for Root {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let root = scope(
            div().w_full().flex_none().child(self.element),
            Node::new("div", &[]),
        )
        .paint_self(false);
        if current(w, cx).is_some() {
            return root;
        }
        let theme = twilight_ui::ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        static SHEET: OnceLock<Arc<NativeStylesheet>> = OnceLock::new();
        let sheet = SHEET
            .get_or_init(|| Arc::new(NativeStylesheet::parse("").expect("people component CSS")))
            .clone();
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
        root.document(StyleContext::document(
            sheet,
            theme.runtime.css_variables.clone(),
            &attrs,
        ))
    }
}

pub(super) fn button(
    element: Stateful<Div>,
    mut semantic: Node,
    focus: Option<FocusHandle>,
) -> AnyElement {
    scope(element, semantic.clone())
        .generated_paint()
        .prepare(move |element, node, w, cx| {
            let id = gpui::Element::id(&element).expect("people button ID");
            let hovered = w.use_keyed_state(format!("people-hover-{id}"), cx, |_, _| false);
            semantic.state.hover = *hovered.read(cx);
            let focus = focus.or_else(|| {
                (!semantic.state.disabled).then(|| {
                    w.use_keyed_state(format!("people-focus-{id}"), cx, |_, cx| cx.focus_handle())
                        .read(cx)
                        .clone()
                })
            });
            if let Some(focus) = &focus {
                semantic.state.focus = focus.is_focused(w);
                semantic.state.focus_visible = semantic.state.focus && w.last_input_was_keyboard();
            }
            *node = semantic;
            element
                .when_some(focus, |element, focus| element.track_focus(&focus))
                .on_hover(move |value, w, cx| {
                    hovered.update(cx, |old, cx| {
                        if *old != *value {
                            *old = *value;
                            cx.notify();
                        }
                    });
                    w.refresh();
                })
        })
        .resolve_style(|e, style, w, _| extra(e, style, w))
        .style_states(|e, css| {
            let css = css.full_style(true);
            let hover = css.clone();
            let active = css.clone();
            e.hover(move |s| hover.hover(s))
                .active(move |s| active.active(s))
                .focus_visible(move |s| css.focus_visible(s))
        })
        .into_any_element()
}
