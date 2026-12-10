//! The result row and its favorite button retain StreamingSearch's CSS clocks.
use super::result_styles::{Part, Row};
use super::*;
use crate::control_transition::{self, Timing, Tween, timing};
use gpui::Rgba;
use std::time::{Duration, Instant};
use twilight_theme::native_style::{
    Color, ComputedStyle, Element as Node, Length, keyframes::Transform,
};

pub(super) fn node(tag: &str, classes: &[&str]) -> Node {
    Node::new(tag, classes).attribute("data-v-te-streaming-search", "")
}
pub(super) fn color(style: &ComputedStyle, key: &str, fallback: Hsla) -> Hsla {
    match style.properties.get(key).and_then(|s| Color::parse(s)) {
        Some(Color::Rgba(bytes)) => rgba(u32::from_be_bytes(bytes)).into(),
        _ => fallback,
    }
}
pub(super) fn surface(mut element: Div, style: &ComputedStyle, w: &Window) -> Div {
    let css = style.generated_paint_patch();
    // Keep the virtual table's measured layout; adopt its actual CSS surface.
    let patch = twilight_theme::native_style::StylePatch {
        background: css.background,
        border_colors: css.border_colors,
        border_widths: css.border_widths,
        border_styles: css.border_styles,
        radii: css.radii,
        ..Default::default()
    };
    let metrics = twilight_ui::native_style_paint::StyleMetrics {
        viewport: [
            w.viewport_size().width.as_f32(),
            w.viewport_size().height.as_f32(),
        ],
        font_px: style.font_px,
        root_font_px: w.rem_size().as_f32(),
        current_color: w.text_style().color,
    };
    element = twilight_ui::native_style_paint::apply(element, &patch, metrics);
    if let Some(shadow) = style.properties.get("box-shadow") {
        element = element.shadow(twilight_ui::parse_css_shadows(shadow));
    }
    element
}
fn now(w: &mut Window, cx: &mut App) -> Instant {
    if let Some(ms) = cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .and_then(|a| a.values.get("control-transition-clock-ms"))
        .and_then(|s| s.parse::<u64>().ok())
    {
        let epoch = w.use_keyed_state("search-row-clock-epoch", cx, |_, _| Instant::now());
        *epoch.read(cx) + Duration::from_millis(ms)
    } else {
        Instant::now()
    }
}
pub(super) fn row(
    row: Stateful<Div>,
    id: &str,
    css: &Row,
    focus: &gpui::FocusHandle,
    w: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let hot = w.use_keyed_state(format!("{id}-row-hot"), cx, |_, _| false);
    let hover = *hot.read(cx);
    let focused = focus.is_focused(w);
    let focus_visible = focused && w.last_input_was_keyboard();
    let style = css.style(Part::Row {
        hover,
        focus: focused,
        visible: focus_visible,
    });
    let bg = color(&style, "background-color", Hsla::transparent_black());
    let row = control_transition::resolve(row.bg(bg), Some(&style), "search-row", id, w, cx);
    let cell = css.style(Part::Edge { hover });
    let row = row.border_color(color(
        &cell,
        "border-bottom-color",
        Hsla::transparent_black(),
    ));
    let shadows = style
        .properties
        .get("box-shadow")
        .map(|s| twilight_ui::parse_css_shadows(s))
        .unwrap_or_default();
    let target = shadows
        .first()
        .map(|s| {
            let c: Rgba = s.color.into();
            [
                c.r,
                c.g,
                c.b,
                c.a,
                s.offset.x.as_f32(),
                s.offset.y.as_f32(),
                s.blur_radius.as_f32(),
                s.spread_radius.as_f32(),
            ]
        })
        .unwrap_or([0.; 8]);
    let instant = now(w, cx);
    let shadow = w.use_keyed_state(format!("{id}-row-shadow"), cx, |_, _| {
        Tween::new(target, instant)
    });
    let clock = if control_transition::animation_enabled(w, cx) {
        timing(&style, "box-shadow")
    } else {
        Timing::default()
    };
    let (s, moving) = shadow.update(cx, |s, _| {
        s.sample(target, clock, instant, |a, b, p| {
            let mut value = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * p);
            for i in 0..3 {
                value[i] = if value[3] > 0. {
                    (a[i] * a[3] * (1. - p) + b[i] * b[3] * p) / value[3]
                } else {
                    0.
                };
            }
            value
        })
    });
    if moving {
        w.request_animation_frame();
    }
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .values
            .insert(
                format!("{id}-shadow"),
                serde_json::json!({"value":s,"moving":moving,"duration":clock.duration})
                    .to_string(),
            );
    }
    // The source row shadow is inset, including its transparent initial value.
    let row = row
        .shadow(vec![BoxShadow {
            color: Rgba {
                r: s[0],
                g: s[1],
                b: s[2],
                a: s[3],
            }
            .into(),
            offset: point(px(s[4]), px(s[5])),
            blur_radius: px(s[6]),
            spread_radius: px(s[7]),
            inset: shadows.first().is_none_or(|s| s.inset),
        }])
        .on_hover(move |value, w, cx| {
            if *hot.read(cx) != *value {
                hot.update(cx, |v, cx| {
                    *v = *value;
                    cx.notify();
                });
                w.refresh();
            }
        });
    outline(row, &style, id, focus_visible, cx)
}

pub(super) fn outline(
    mut element: Stateful<Div>,
    style: &ComputedStyle,
    id: &str,
    visible: bool,
    cx: &mut App,
) -> Stateful<Div> {
    let length = |key: &str| {
        style
            .properties
            .get(key)
            .and_then(|v| Length::parse(v))
            .and_then(|v| match v {
                Length::Px(v) => Some(v),
                Length::Em(v) => Some(v * style.font_px),
                Length::Rem(v) => Some(v * style.root_font_px),
                _ => None,
            })
            .unwrap_or(0.)
    };
    let width = length("outline-width");
    let offset = length("outline-offset");
    let shown = visible
        && width > 0.
        && style
            .properties
            .get("outline-style")
            .is_some_and(|v| v == "solid");
    if shown {
        let edge = px(-(width + offset));
        element = element.relative().child(
            div()
                .absolute()
                .inset(edge)
                .border(px(width))
                .border_color(color(style, "outline-color", rgb(0x2563eb).into())),
        );
    }
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("{id}-focus"),serde_json::json!({"visible":shown,"width":width,"offset":offset,"color":style.properties.get("outline-color")}).to_string());
    }
    element
}

pub(super) fn metadata(
    element: Stateful<Div>,
    id: &str,
    focus: &gpui::FocusHandle,
    enabled: bool,
    css: &Row,
    album: bool,
    w: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let hot = w.use_keyed_state(format!("{id}-metadata-hot"), cx, |_, _| false);
    let focused = enabled && focus.is_focused(w);
    let visible = focused && w.last_input_was_keyboard();
    let style = css.style(Part::Link {
        album,
        enabled,
        hover: enabled && *hot.read(cx),
        focus: focused,
        visible,
    });
    let underlined = style
        .properties
        .get("text-decoration-line")
        .or_else(|| style.properties.get("text-decoration"))
        .is_some_and(|v| v.contains("underline"));
    let element = element.self_start().when(underlined, |d| d.underline());
    let element = outline(element, &style, id, visible, cx);
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("{id}-metadata"),serde_json::json!({"enabled":enabled,"focused":focus.is_focused(w),"focusVisible":visible,"underlined":underlined}).to_string());
    }
    element.on_hover(move |value, w, cx| {
        if *hot.read(cx) != *value {
            hot.update(cx, |v, cx| {
                *v = *value;
                cx.notify();
            });
            w.refresh();
        }
    })
}
pub(super) fn favorite(
    button: Stateful<Div>,
    id: &str,
    liked: bool,
    enabled: bool,
    css: &Row,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let hot = w.use_keyed_state(format!("{id}-favorite-hot"), cx, |_, _| false);
    let style = css.style(Part::Favorite {
        liked,
        enabled,
        hover: enabled && *hot.read(cx),
    });
    let target = style
        .properties
        .get("transform")
        .and_then(|s| Transform::parse(s))
        .map(|t| t.scale[0])
        .unwrap_or(1.);
    let instant = now(w, cx);
    let scale = w.use_keyed_state(format!("{id}-favorite-scale"), cx, |_, _| {
        Tween::new(target, instant)
    });
    let clock = if control_transition::animation_enabled(w, cx) {
        timing(&style, "transform")
    } else {
        Timing::default()
    };
    let (zoom, moving) = scale.update(cx, |s, _| {
        s.sample(target, clock, instant, |a, b, p| a + (b - a) * p)
    });
    if moving {
        w.request_animation_frame();
    }
    let tint = color(
        &style,
        "color",
        if liked {
            rgb(0xe84393).into()
        } else {
            rgba(0x7c4dff52).into()
        },
    );
    let bg = color(&style, "background-color", Hsla::transparent_black());
    let opacity = style
        .properties
        .get("opacity")
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(1.);
    let mut button = control_transition::resolve(
        button.bg(bg).text_color(tint).opacity(opacity),
        Some(&style),
        "search-favorite",
        id,
        w,
        cx,
    );
    let tint = button.style().text.color.unwrap_or(tint);
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("{id}-scale"),serde_json::json!({"scale":zoom,"target":target,"moving":moving,"duration":clock.duration,"enabled":enabled}).to_string());
    }
    // Enlarge the complete centered button and its hitbox while the table cell
    // keeps its size. A fixed 32px wrapper preserves the resting row geometry.
    let hit = id.to_owned();
    div()
        .size(px(32.))
        .relative()
        .child(
            div()
                .absolute()
                .left(px(16. - 16. * zoom))
                .top(px(16. - 16. * zoom))
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(format!("{hit}-hit"), b, cx)
                })
                .child(
                    button
                        .size(px(32. * zoom))
                        .rounded_full()
                        .on_hover(move |value, w, cx| {
                            if *hot.read(cx) != *value {
                                hot.update(cx, |v, cx| {
                                    *v = *value;
                                    cx.notify();
                                });
                                w.refresh();
                            }
                        })
                        .child(prime_icon(
                            if liked { "heart-fill" } else { "heart" },
                            px(14. * zoom),
                            tint,
                        )),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn search_rows_keep_global_paper_edges_and_component_favorite_timings() {
        use twilight_theme::native_style::{ElementTree, NativeStylesheet};
        let sheet = NativeStylesheet::parse("").unwrap();
        let defaults = [("--te-font-size-body".into(), "14px".into())]
            .into_iter()
            .collect();
        let mut tree = ElementTree::default();
        let root = tree.push(
            Node::new("html", &[]).attribute("data-theme", "pureWhite"),
            None,
        );
        let page = tree.push(node("div", &["streaming-page"]), Some(root));
        let wrapper = tree.push(node("div", &["track-table-wrapper"]), Some(page));
        let css = sheet.compute(&tree, wrapper, &defaults);
        assert_eq!(css.properties["border-top-width"], "0");
        assert_eq!(css.properties["border-top-left-radius"], "0");
        assert_eq!(css.properties["box-shadow"], "none");
        let mut n = node("tr", &["track-row"]);
        n.state.hover = true;
        let row = tree.push(n, Some(wrapper));
        let css = sheet.compute(&tree, row, &defaults);
        let shadow = twilight_ui::parse_css_shadows(&css.properties["box-shadow"]);
        assert!(shadow[0].inset);
        assert_eq!(shadow[0].spread_radius, px(1.));
        assert_eq!(timing(&css, "box-shadow").duration, 0.18);
        let mut n = node("button", &["btn-like"]);
        n.state.hover = true;
        let favorite = tree.push(n, Some(row));
        let css = sheet.compute(&tree, favorite, &defaults);
        assert_eq!(
            Transform::parse(&css.properties["transform"])
                .unwrap()
                .scale[0],
            1.15
        );
        assert_eq!(timing(&css, "transform").duration, 0.15);
        assert_eq!(timing(&css, "color").duration, 0.2);
    }
}
