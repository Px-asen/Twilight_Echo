//! Original PlayingMusic semantics around the existing native stage and input.
use gpui::{prelude::*, *};
use twilight_theme::native_style::Element;
use twilight_ui::native_style_scope::{NativeStyleScope, scope};

pub(super) const COMPONENT: &str = "data-v-te-playing-music";
pub(super) fn semantic(tag: &str, classes: &[&str]) -> Element {
    Element::new(tag, classes).attribute(COMPONENT, "")
}
pub(super) fn surface<E: gpui::Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    scope(element, semantic(tag, classes))
        .prepare(|element, node, window, cx| extra(element, node, window, cx))
}

fn extra<E: Styled>(mut element: E, node: &Element, window: &Window, cx: &App) -> E {
    let Some(context) = twilight_ui::native_style_scope::current(window, cx) else {
        return element;
    };
    let style = context.compute(node.clone());
    if style.authored_property("font-size").is_some()
        && style
            .properties
            .get("line-height")
            .is_some_and(|v| v == "normal")
    {
        let text = window.text_style();
        let mut font = text.font();
        if let Some(weight) = style.patch.font_weight {
            font.weight = FontWeight(weight as f32);
        }
        let id = window.text_system().resolve_font(&font);
        let size = px(style.font_px);
        // GPUI reports descent below the baseline as a negative value.
        let height = window.text_system().ascent(id, size) - window.text_system().descent(id, size);
        element = element.line_height(px(height.as_f32().round()));
    }
    let length = |value: &str| -> Option<gpui::Length> {
        use twilight_theme::native_style::Length as L;
        let font = window
            .text_style()
            .font_size
            .to_pixels(window.rem_size())
            .as_f32();
        Some(match L::parse(value)? {
            L::Px(v) => px(v).into(),
            L::Em(v) => px(v * font).into(),
            L::Rem(v) => px(v * window.rem_size().as_f32()).into(),
            L::Vw(v) => px(v * window.viewport_size().width.as_f32() / 100.).into(),
            L::Vh(v) => px(v * window.viewport_size().height.as_f32() / 100.).into(),
            L::Percent(v) => relative(v / 100.).into(),
            L::Auto => gpui::Length::Auto,
        })
    };
    for (index, key) in ["top", "right", "bottom", "left"].iter().enumerate() {
        if let Some(value) = style.authored_property(key).and_then(length) {
            let inset = &mut element.style().inset;
            match index {
                0 => inset.top = Some(value),
                1 => inset.right = Some(value),
                2 => inset.bottom = Some(value),
                _ => inset.left = Some(value),
            }
        }
    }
    if let Some(value) = style.authored_property("box-shadow") {
        let shadows = twilight_ui::parse_css_shadows(value)
            .into_iter()
            .map(|mut shadow| {
                shadow.blur_radius = shadow.blur_radius * 0.5;
                shadow
            })
            .collect::<Vec<_>>();
        element = element.shadow(shadows);
    }
    if let Some(value) = style.authored_property("text-decoration-line") {
        if value.contains("underline") {
            element = element.underline()
        } else if value == "none" {
            element = element.text_decoration_none()
        }
    }
    element
}

fn outline_layer() -> impl IntoElement {
    canvas(
        |_, window, cx| {
            let context = twilight_ui::native_style_scope::current(window, cx)?;
            let style = context.current_style();
            let width = style.authored_property("outline-width")?;
            let width = match width {
                "thin" => 1.,
                "medium" => 3.,
                "thick" => 5.,
                s => s.trim_end_matches("px").parse::<f32>().ok()?,
            };
            if !style
                .properties
                .get("outline-style")
                .is_some_and(|s| s == "solid")
            {
                return None;
            }
            let color = style
                .properties
                .get("outline-color")
                .and_then(|s| twilight_ui::parse_css_color(s))
                .unwrap_or(window.text_style().color);
            let offset = style
                .properties
                .get("outline-offset")
                .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
                .unwrap_or(0.);
            let radius = style.properties.get("border-top-left-radius")
                .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).unwrap_or(0.);
            let border = style.properties.get("border-top-width")
                .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).unwrap_or(0.);
            Some((width, color, offset, radius, border))
        },
        |bounds, outline, window, _| {
            if let Some((width, color, offset, radius, border)) = outline {
                // The inset child occupies the padding box; CSS outline starts
                // at the control's border edge and follows its rounded corners.
                let outer = bounds.dilate(px(border + width + offset));
                let radius = px(radius + width + offset).min(outer.size.width / 2.).min(outer.size.height / 2.);
                window.paint_quad(gpui::quad(
                    outer,
                    radius,
                    Hsla::transparent_black(),
                    px(width),
                    color,
                    gpui::BorderStyle::default(),
                ));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

pub(super) fn control(
    element: Stateful<Div>,
    tag: &str,
    classes: &[&str],
    baseline_hover: impl FnOnce(StyleRefinement) -> StyleRefinement + 'static,
) -> NativeStyleScope<Stateful<Div>> {
    scope(element, semantic(tag, classes))
        .prepare(|element, node, window, cx| {
            let id = gpui::Element::id(&element).expect("playing control ID");
            let hover = window.use_keyed_state(format!("playing-css-hover-{id}"), cx, |_, _| false);
            let focus = window
                .use_keyed_state(format!("playing-css-focus-{id}"), cx, |_, cx| {
                    cx.focus_handle()
                })
                .read(cx)
                .clone().tab_stop(true);
            node.state.hover = *hover.read(cx);
            node.state.focus = focus.is_focused(window);
            node.state.focus_visible = node.state.focus && window.last_input_was_keyboard();
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("playing-css-control-{id}"),serde_json::json!({"focused":node.state.focus,"focusVisible":node.state.focus_visible,"hovered":node.state.hover}).to_string());
            }
            extra(element, node, window, cx)
                .track_focus(&focus)
                .tab_stop(true)
                .child(outline_layer())
                .on_hover(move |value, window, cx| {
                    hover.update(cx, |hover, cx| {
                        if *hover != *value {
                            *hover = *value;
                            cx.notify();
                        }
                    });
                    window.refresh();
                })
        })
        .style_states(move |element, css| {
            let hover = css.clone();
            let active = css.clone();
            let focus = css.clone();
            element
                .hover(move |style| hover.hover(baseline_hover(style)))
                .active(move |style| active.active(style))
                .focus(move |style| focus.focus(style))
                .focus_visible(move |style| css.focus_visible(style))
        })
}

#[derive(IntoElement)]
pub(super) struct InheritedIcon(pub &'static str);
impl RenderOnce for InheritedIcon {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let style = window.text_style();
        twilight_ui::icons::prime_icon(
            self.0,
            style.font_size.to_pixels(window.rem_size()),
            style.color,
        )
    }
}
