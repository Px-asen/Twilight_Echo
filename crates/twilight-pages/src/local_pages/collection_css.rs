//! SongList collection boxes use their original scoped declarations and real layout.
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, OnceLock},
};
use twilight_theme::native_style::{
    ComputedStyle, Element as Node, Length as CssLength, NativeStylesheet, PseudoElement,
};
use twilight_ui::native_style_scope::{NativeStyleScope, StyleContext, current, scope};

pub(in crate::local_pages) const ALBUM: &str = "data-v-te-album-card";
pub(in crate::local_pages) const ARTWORK: &str = "data-v-te-album-artwork";
pub(in crate::local_pages) use super::super::library_css::semantic;

pub(in crate::local_pages) fn album(tag: &str, classes: &[&str]) -> Node {
    Node::new(tag, classes).attribute(ALBUM, "")
}
pub(in crate::local_pages) fn album_card() -> Node {
    album("button", &["album-card", "local-album-card"])
        .attribute(super::super::library_css::COMPONENT, "")
        .attribute("data-te-interactive", "")
}
pub(super) fn collection_card(kind: super::Kind) -> Node {
    match kind {
        super::Kind::Albums => album_card(),
        super::Kind::Artists => semantic("div", &["artist-card"])
            .attribute("role", "button")
            .attribute("tabindex", "0")
            .attribute("data-te-interactive", ""),
        super::Kind::Folders => semantic("div", &["playlist-card", "folder-card"])
            .attribute("role", "button")
            .attribute("tabindex", "0")
            .attribute("data-te-interactive", ""),
    }
}
pub(in crate::local_pages) fn document(theme: &twilight_ui::ActiveThemeState) -> StyleContext {
    static SHEET: OnceLock<Arc<NativeStylesheet>> = OnceLock::new();
    let sheet = SHEET
        .get_or_init(|| Arc::new(NativeStylesheet::parse("").expect("collection baseline CSS")))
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
    StyleContext::document(sheet, theme.runtime.css_variables.clone(), &attrs)
}

pub(in crate::local_pages) fn length(value: &str, s: &ComputedStyle, w: &Window) -> Option<Length> {
    Some(match CssLength::parse(value)? {
        CssLength::Px(v) => px(v).into(),
        CssLength::Em(v) => px(v * s.font_px).into(),
        CssLength::Rem(v) => px(v * s.root_font_px).into(),
        CssLength::Percent(v) => relative(v / 100.).into(),
        CssLength::Vw(v) => px(v * w.viewport_size().width.as_f32() / 100.).into(),
        CssLength::Vh(v) => px(v * w.viewport_size().height.as_f32() / 100.).into(),
        CssLength::Auto => Length::Auto,
    })
}
pub(in crate::local_pages) fn number(
    s: &ComputedStyle,
    key: &str,
    fallback: f32,
    w: &Window,
) -> f32 {
    s.properties
        .get(key)
        .and_then(|v| length(v, s, w))
        .and_then(|v| match v {
            Length::Definite(DefiniteLength::Absolute(v)) => {
                Some(v.to_pixels(w.rem_size()).as_f32())
            }
            _ => None,
        })
        .unwrap_or(fallback)
}
pub(in crate::local_pages) fn line(s: &ComputedStyle, fallback: f32, w: &Window) -> f32 {
    s.properties
        .get("line-height")
        .and_then(|v| v.parse::<f32>().ok().map(|n| n * s.font_px))
        .unwrap_or_else(|| number(s, "line-height", fallback, w))
}
pub(in crate::local_pages) fn extra<E: Styled>(
    mut e: E,
    s: Option<&ComputedStyle>,
    w: &Window,
) -> E {
    let Some(s) = s else { return e };
    let value = |key: &str| s.properties.get(key).map(String::as_str);
    // Relative box dimensions resolve against the element's computed font,
    // including an authored font-size on the same title or metadata node.
    for (key, width) in [("width", true), ("height", false)] {
        if let Some(v) = value(key).and_then(|v| length(v, s, w)) {
            if width {
                e.style().size.width = Some(v)
            } else {
                e.style().size.height = Some(v)
            }
        }
    }
    for (key, min, width) in [
        ("min-width", true, true),
        ("max-width", false, true),
        ("min-height", true, false),
        ("max-height", false, false),
    ] {
        if let Some(v) = value(key).and_then(|v| length(v, s, w)) {
            let target = if min {
                &mut e.style().min_size
            } else {
                &mut e.style().max_size
            };
            if width {
                target.width = Some(v)
            } else {
                target.height = Some(v)
            }
        }
    }
    if value("position") == Some("static") {
        // GPUI uses relative flow for a static box. CSS insets can still be
        // present from a wider breakpoint, but must no longer move this box.
        e.style().inset = Default::default();
    } else {
        for (i, key) in ["top", "right", "bottom", "left"].iter().enumerate() {
            if let Some(v) = value(key).and_then(|v| length(v, s, w)) {
                match i {
                    0 => e.style().inset.top = Some(v),
                    1 => e.style().inset.right = Some(v),
                    2 => e.style().inset.bottom = Some(v),
                    _ => e.style().inset.left = Some(v),
                }
            }
        }
    }
    e = match value("display") {
        Some("none") => e.hidden(),
        Some("flex" | "inline-flex") => e.flex(),
        _ => e,
    };
    e = match value("position") {
        Some("absolute" | "fixed") => e.absolute(),
        Some("relative" | "static") => e.relative(),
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
        Some("stretch") => e.items_stretch(),
        _ => e,
    };
    e = match value("justify-content") {
        Some("center") => e.justify_center(),
        Some("space-between") => e.justify_between(),
        Some("end" | "flex-end") => e.justify_end(),
        Some("start" | "flex-start") => e.justify_start(),
        _ => e,
    };
    e = match value("text-align") {
        Some("center") => e.text_center(),
        Some("right" | "end") => e.text_right(),
        Some("left" | "start") => e.text_left(),
        _ => e,
    };
    if let Some(v) = value("flex-grow").and_then(|v| v.parse::<f32>().ok()) {
        e = e.flex_grow(v)
    }
    if let Some(v) = value("flex-shrink").and_then(|v| v.parse::<f32>().ok()) {
        e = e.flex_shrink(v)
    }
    if let Some(v) = value("flex-basis").and_then(|v| length(v, s, w)) {
        e = e.flex_basis(v)
    }
    if value("white-space") == Some("nowrap") {
        e = e.whitespace_nowrap()
    }
    if value("overflow") == Some("hidden") {
        e = e.overflow_hidden()
    }
    if value("text-overflow") == Some("ellipsis") {
        e = e.text_ellipsis()
    }
    if value("line-height").is_some() {
        e = e.line_height(px(line(s, s.font_px * 1.65, w)))
    }
    if let Some(v) = value("font-family").filter(|v| *v != "inherit") {
        if let Some(family) = v
            .split(',')
            .map(|v| v.trim().trim_matches(['\'', '"']))
            .find(|v| !v.is_empty())
        {
            e = e.font_family(if family == "system-ui" {
                "Segoe UI".to_owned()
            } else {
                family.to_owned()
            })
        }
    }
    if let Some(v) = value("box-shadow") {
        e = e.shadow(
            twilight_ui::parse_css_shadows(v)
                .into_iter()
                .map(|mut s| {
                    s.blur_radius = s.blur_radius * 0.5;
                    s
                })
                .collect::<Vec<_>>(),
        )
    }
    e
}
pub(in crate::local_pages) fn node<E: Element + Styled>(e: E, n: Node) -> NativeStyleScope<E> {
    let key = format!(
        "collection-css-{}",
        n.classes.first().map(String::as_str).unwrap_or(&n.tag)
    );
    scope(e, n)
        .generated_paint()
        .resolve_style(|e, s, w, _| extra(e, s, w))
        .observe_bounds(move |b, w, cx| {
            twilight_ui::audit::record(key.clone(), vec![b], cx);
            twilight_ui::audit::record(
                format!("window:{:?}:{key}", w.window_handle().window_id()),
                vec![b],
                cx,
            );
        })
}
pub(in crate::local_pages) fn surface<E: Element + Styled>(
    e: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    let surface=node(e, semantic(tag, classes));
    // A translucent placeholder must show the card beneath it. Its CSS
    // outer shadow belongs outside the rounded image, not behind the gradient.
    if classes.iter().any(|c| matches!(*c, "artist-cover-placeholder" | "playlist-cover-placeholder")) {
        surface.css_outset_shadow()
    } else {
        surface
    }
}
pub(in crate::local_pages) fn text(
    tag: &str,
    classes: &[&str],
    value: impl Into<SharedString>,
) -> NativeStyleScope<Div> {
    surface(div().min_w_0().child(value.into()), tag, classes)
}

pub(in crate::local_pages) fn interactive(
    e: Stateful<Div>,
    n: Node,
    focus: FocusHandle,
) -> AnyElement {
    let id = gpui::Element::id(&e)
        .expect("collection control ID")
        .to_string();
    let audit_id = id.clone();
    let style_id = id.clone();
    let audit_node = n.clone();
    let pose = Rc::new(Cell::new(super::super::home_shelves_css::Pose::default()));
    let out = pose.clone();
    let disabled = n.state.disabled;
    // A roving tab is still focusable by arrows, but only its selected member
    // participates in Tab traversal. GPUI inserts the tracked handle itself
    // into the ring; the Div flag only applies to handles it creates.
    let tab_stop = !disabled && n.attributes.get("tabindex").is_none_or(|v| v != "-1");
    let focus = focus.tab_stop(tab_stop);
    let audit_focus = focus.clone();
    let card = n.classes.iter().any(|class| {
        matches!(class.as_str(), "album-card" | "artist-card" | "folder-card")
    });
    let child = scope(e, n);
    let child = if card { child.css_outset_shadow() } else { child };
    let child = child
        .observe_bounds(move |b, w, cx| {
            twilight_ui::audit::record(audit_id.clone(), vec![b], cx);
            if let Some(index) = audit_node.attributes.get("data-collection-index") {
                twilight_ui::audit::record(format!("collection-card-{index}"), vec![b], cx);
                if let Some(key) = audit_node.attributes.get("data-audit-id") {
                    twilight_ui::audit::record(key.clone(), vec![b], cx)
                }
                if let Some(key) = audit_node.attributes.get("data-audit-name") {
                    twilight_ui::audit::record(key.clone(), vec![b], cx)
                }
                if audit_focus.is_focused(w)
                    && let Some(id) = audit_node.attributes.get("data-collection-id")
                {
                    twilight_ui::audit::record(format!("collection-focused:{id}"), vec![b], cx)
                }
            }
        })
        .generated_paint()
        .prepare(move |e, n, w, cx| {
            let hover = w.use_keyed_state(format!("collection-hover-{id}"), cx, |_, _| false);
            let active = w.use_keyed_state(format!("collection-active-{id}"), cx, |_, _| false);
            n.state.hover = !disabled && *hover.read(cx);
            n.state.active = !disabled && *active.read(cx);
            n.state.focus = !disabled && focus.is_focused(w);
            n.state.focus_visible = n.state.focus && w.last_input_was_keyboard();
            let down = active.clone();
            let up = active.clone();
            let out = active;
            e.track_focus(&focus)
                .aria_disabled(disabled)
                .child(Outline)
                .on_hover(move |v, w, cx| {
                    hover.update(cx, |s, _| *s = *v);
                    w.refresh()
                })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    down.update(cx, |s, _| *s = !disabled);
                    w.refresh()
                })
                .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                    up.update(cx, |s, _| *s = false);
                    w.refresh()
                })
                .on_mouse_up_out(MouseButton::Left, move |_, w, cx| {
                    out.update(cx, |s, _| *s = false);
                    w.refresh()
                })
        })
        .resolve_style(move |e, s, w, cx| {
            if let Some(s) = s {
                if cx
                    .try_global::<twilight_ui::audit::NativeUiAudit>()
                    .is_some()
                {
                    cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                        .values
                        .insert(
                            format!("collection-style:{style_id}"),
                            serde_json::json!({"properties":s.properties,"fontPx":s.font_px})
                                .to_string(),
                        );
                }
                if let Some(v) = s
                    .properties
                    .get("transform")
                    .and_then(|v| super::super::home_shelves_css::transform(v, s.font_px, w))
                {
                    out.set(v)
                }
            }
            extra(e, s, w)
        })
        .into_any_element();
    super::super::home_shelves_css::Painted { child, pose }.into_any_element()
}
#[derive(IntoElement)]
struct Outline;
impl RenderOnce for Outline {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let s = current(w, cx).map(|c| c.current_style());
        let outline = s
            .as_ref()
            .filter(|s| {
                s.properties
                    .get("outline-style")
                    .is_some_and(|v| v != "none" && v != "hidden")
            })
            .map(|s| {
                let color = s
                    .properties
                    .get("outline-color")
                    .and_then(|v| twilight_ui::parse_css_color(v))
                    .unwrap_or(w.text_style().color);
                (
                    number(s, "outline-width", 2., w),
                    number(s, "outline-offset", 0., w),
                    number(s, "border-top-left-radius", 0., w),
                    color,
                )
            });
        canvas(
            move |_, _, _| outline,
            |b, v, w, _| {
                if let Some((width, offset, radius, color)) = v {
                    w.paint_quad(quad(
                        b.dilate(px(width + offset)),
                        px(radius + width + offset),
                        Hsla::transparent_black(),
                        px(width),
                        color,
                        Default::default(),
                    ));
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}
#[derive(IntoElement)]
pub(in crate::local_pages) struct Before;
impl RenderOnce for Before {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(c) = current(w, cx) else {
            return div().into_any_element();
        };
        let n = Node::pseudo(PseudoElement::Before);
        let s = c.compute(n.clone());
        if s.properties
            .get("content")
            .is_none_or(|v| matches!(v.as_str(), "none" | "normal"))
        {
            return div().into_any_element();
        }
        let pose = Rc::new(Cell::new(super::super::home_shelves_css::Pose::default()));
        let resolved = pose.clone();
        let child =
            node(div().absolute().flex_shrink_0(), n)
                .resolve_style(move |e, s, w, _| {
                    if let Some(s) = s {
                        if let Some(value) = s.properties.get("transform").and_then(|v| {
                            super::super::home_shelves_css::transform(v, s.font_px, w)
                        }) {
                            resolved.set(value)
                        }
                    }
                    extra(e, s, w)
                })
                .into_any_element();
        super::super::home_shelves_css::Painted { child, pose }.into_any_element()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::local_pages) enum Columns {
    Fixed(usize),
    Fill(f32),
}
pub(in crate::local_pages) fn columns(value: &str) -> Option<Columns> {
    let value = value.trim().strip_prefix("repeat(")?.strip_suffix(')')?;
    let (n, track) = value.split_once(',')?;
    let track = track.replace(' ', "");
    if let Ok(n) = n.trim().parse::<usize>() {
        return (n > 0 && matches!(track.as_str(), "1fr" | "minmax(0,1fr)" | "minmax(0px,1fr)"))
            .then_some(Columns::Fixed(n));
    }
    if !matches!(n.trim(), "auto-fill" | "auto-fit") {
        return None;
    }
    let (min, max) = track
        .strip_prefix("minmax(")?
        .strip_suffix(')')?
        .rsplit_once(',')?;
    let min = if let Some(minimum) = min.strip_prefix("min(100%,").and_then(|s| s.strip_suffix(')')) {
        minimum
    } else { min };
    let min = min.strip_suffix("px")?.parse::<f32>().ok()?;
    (min > 0. && max == "1fr").then_some(Columns::Fill(min))
}

#[derive(Clone, Debug)]
pub(in crate::local_pages) struct Geometry {
    pub columns: usize,
    pub width: f32,
    pub height: f32,
    pub cover: f32,
    pub gap_x: f32,
    pub gap_y: f32,
    pub rail: f32,
    pub rail_gap: f32,
    pub pad_top: f32,
    pub pad_bottom: f32,
}
pub(in crate::local_pages) fn geometry(
    context: &StyleContext,
    width: f32,
    kind: super::Kind,
    w: &Window,
    cx: &mut App,
) -> Geometry {
    let layout = context.descendant(semantic(
        "div",
        if kind == super::Kind::Folders {
            &["collection-grid-layout"]
        } else {
            &["collection-grid-layout", "has-az-index"]
        },
    ));
    let ls = layout.current_style();
    let narrow = width <= 640.;
    let rail = if kind == super::Kind::Folders {
        0.
    } else {
        ls.properties
            .get("grid-template-columns")
            .and_then(|v| v.rsplit_once(' '))
            .and_then(|(_, v)| length(v, &ls, w))
            .and_then(|v| match v {
                Length::Definite(DefiniteLength::Absolute(v)) => {
                    Some(v.to_pixels(w.rem_size()).as_f32())
                }
                _ => None,
            })
            .unwrap_or(if narrow { 21. } else { 26. })
    };
    let rail_gap = if rail > 0. {
        number(&ls, "column-gap", if narrow { 4. } else { 8. }, w)
    } else {
        0.
    };
    let grid = layout.descendant(semantic("div", &["card-grid"]));
    let gs = grid.current_style();
    let gap_x = number(&gs, "column-gap", 20., w);
    let gap_y = number(&gs, "row-gap", 22., w);
    let available = (width
        - rail
        - rail_gap
        - number(&gs, "padding-left", 0., w)
        - number(&gs, "padding-right", 0., w))
    .max(1.);
    let spec = gs
        .properties
        .get("grid-template-columns")
        .and_then(|v| columns(v));
    if spec.is_none()
        && cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .values
            .insert(
                "collection-css-unsupported-grid".into(),
                gs.properties
                    .get("grid-template-columns")
                    .cloned()
                    .unwrap_or_default(),
            );
    }
    let columns = match spec.unwrap_or(Columns::Fill(if width <= 640. {
        128.
    } else if width <= 900. {
        160.
    } else {
        192.
    })) {
        Columns::Fixed(n) => n,
        Columns::Fill(min) => ((available + gap_x) / (min + gap_x)).floor().max(1.) as usize,
    };
    let card_width =
        ((available - gap_x * columns.saturating_sub(1) as f32) / columns as f32).max(1.);
    let card = grid.descendant(collection_card(kind));
    let cs = card.current_style();
    let edges = |a: &str, b: &str| number(&cs, a, 0., w) + number(&cs, b, 0., w);
    let cover = (card_width
        - edges("padding-left", "padding-right")
        - edges("border-left-width", "border-right-width"))
    .max(1.);
    let inner = if kind == super::Kind::Albums {
        let info = card.descendant(album("span", &["local-album-info"]));
        let s = info.current_style();
        let title = info.compute(album("span", &["local-album-name"]));
        let artist = info.compute(album("span", &["local-album-artist"]));
        let meta = info.compute(album("span", &["local-album-meta"]));
        cover
            + number(&s, "padding-top", 13., w)
            + number(&s, "padding-bottom", 3., w)
            + 2. * number(&s, "row-gap", 5., w)
            + number(&title, "height", 2.8 * title.font_px, w)
            + line(&artist, artist.font_px * 1.5, w)
            + line(&meta, meta.font_px * 1.5, w)
    } else {
        let (name, count, cover_class) = if kind == super::Kind::Artists {
            ("artist-name", "artist-count", "artist-cover")
        } else {
            ("playlist-name", "playlist-count", "album-cover")
        };
        let name = card.compute(semantic("div", &[name]));
        let count = card.compute(semantic("div", &[count]));
        let art = card.compute(semantic("img", &[cover_class]));
        cover
            + number(&art, "margin-bottom", 13., w)
            + line(&name, name.font_px * 1.35, w)
            + number(&name, "margin-bottom", 3., w)
            + line(&count, count.font_px * 1.65, w)
    };
    let height = number(
        &cs,
        "height",
        inner
            + edges("padding-top", "padding-bottom")
            + edges("border-top-width", "border-bottom-width"),
        w,
    );
    Geometry {
        columns,
        width: card_width,
        height,
        cover,
        gap_x,
        gap_y,
        rail,
        rail_gap,
        pad_top: number(&gs, "padding-top", 2., w),
        pad_bottom: number(&gs, "padding-bottom", 8., w),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn collection_track_structure_is_explicit() {
        assert_eq!(columns("repeat(2,minmax(0,1fr))"), Some(Columns::Fixed(2)));
        assert_eq!(
            columns("repeat(auto-fill, minmax(218px, 1fr))"),
            Some(Columns::Fill(218.))
        );
        assert_eq!(columns("22px 1fr"), None);
        assert_eq!(columns("repeat(auto-fit,minmax(min(100%,250px),1fr))"), Some(Columns::Fill(250.)));
    }
}
