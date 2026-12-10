//! LocalDashboard shelf semantics resolve at layout time, inside the real page or preview.
use gpui::{prelude::*, *};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use twilight_theme::native_style::{ComputedStyle, Element as CssElement, Length as CssLength};
use twilight_ui::native_style_scope::{NativeStyleScope, scope};

pub(super) use super::home_css::semantic;
pub(super) type PaintStyle = Rc<RefCell<Option<ComputedStyle>>>;

pub(super) fn image_bounds(
    bounds: Bounds<Pixels>,
    dimensions: Size<DevicePixels>,
    fit: &str,
    scale: f32,
) -> Bounds<Pixels> {
    let iw = dimensions.width.0 as f32;
    let ih = dimensions.height.0 as f32;
    let ratio = match fit {
        "none" => 1.,
        "contain" => (bounds.size.width.as_f32() / iw).min(bounds.size.height.as_f32() / ih),
        "scale-down" => (bounds.size.width.as_f32() / iw)
            .min(bounds.size.height.as_f32() / ih)
            .min(1.),
        _ => (bounds.size.width.as_f32() / iw).max(bounds.size.height.as_f32() / ih),
    };
    // Independently rounded CSS edges can differ by one pixel for a logical
    // square. Retain Batch 105's raster contract before applying author ratios.
    let square_raster =
        fit == "cover" && iw == ih && (bounds.size.width - bounds.size.height).as_f32().abs() <= 1.;
    let size = if fit == "fill" || square_raster {
        bounds.size.map(|v| v * scale)
    } else {
        size(px(iw * ratio * scale), px(ih * ratio * scale))
    };
    Bounds::new(bounds.center() - (size / 2.).into(), size)
}

pub(super) fn layer<E: Element + Styled>(
    element: E,
    node: CssElement,
    initial: Pose,
    output: PaintStyle,
) -> Painted {
    let pose = Rc::new(Cell::new(initial));
    let resolved = pose.clone();
    let child = scope(element, node)
        .resolve_style(move |element, style, w, _| {
            *output.borrow_mut() = style.cloned();
            if let Some(style) = style {
                if let Some(value) = style
                    .authored_property("transform")
                    .and_then(|v| transform(v, style.font_px, w))
                {
                    resolved.set(value);
                }
            }
            extra(element, style, w)
        })
        .into_any_element();
    Painted { child, pose }
}

pub(super) struct ContinuousCanvas {
    pub child: AnyElement,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
}
impl Element for ContinuousCanvas {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let id = self.child.request_layout(w, cx);
        (id, id)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        id: &mut LayoutId,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.bounds.set(w.unsnapped_layout_bounds(*id));
        self.child.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(w, cx);
    }
}

pub(super) fn surface<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    node(element, semantic(tag, classes))
}

pub(super) fn node<E: Element + Styled>(element: E, node: CssElement) -> NativeStyleScope<E> {
    scope(element, node).resolve_style(|element, css, window, _| extra(element, css, window))
}

/// Existing controls retain their single native input owner. Only its actual state is mirrored.
pub(super) fn interactive<E: Element + Styled>(
    element: E,
    mut node: CssElement,
    hover: bool,
    active: bool,
    focus: FocusHandle,
) -> NativeStyleScope<E> {
    let id = element.id().map(|id| id.to_string());
    node.state.hover = hover;
    node.state.active = active;
    scope(element, node)
        .prepare(move |element, node, window, _| {
            node.state.focus = focus.is_focused(window);
            node.state.focus_visible = node.state.focus && window.last_input_was_keyboard();
            element
        })
        .resolve_style(move |element, css, window, cx| {
            if let Some(id) = id {
                record(&id, css, window, cx);
            }
            extra(element, css, window)
        })
}

pub(super) fn record(id: &str, css: Option<&ComputedStyle>, window: &Window, cx: &mut App) {
    if let Some(css) = css.filter(|_| {
        cx.try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
    }) {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .values
            .insert(
                format!(
                    "home-css-node-{:?}-{id}",
                    window.window_handle().window_id()
                ),
                serde_json::json!({"properties":css.properties,"font":css.font_px}).to_string(),
            );
    }
}

pub(super) fn named<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
    id: String,
) -> NativeStyleScope<E> {
    scope(element, semantic(tag, classes)).resolve_style(move |element, css, w, cx| {
        record(&id, css, w, cx);
        extra(element, css, w)
    })
}

pub(super) fn capture<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
    output: PaintStyle,
) -> NativeStyleScope<E> {
    scope(element, semantic(tag, classes)).resolve_style(move |element, css, window, _| {
        *output.borrow_mut() = css.cloned();
        extra(element, css, window)
    })
}

pub(super) fn text(element: Div, tag: &str, classes: &[&str]) -> NativeStyleScope<Div> {
    text_named(element, tag, classes, None)
}
pub(super) fn text_named(
    element: Div,
    tag: &str,
    classes: &[&str],
    id: Option<String>,
) -> NativeStyleScope<Div> {
    text_masked(element, tag, classes, id, false)
}
pub(super) fn text_masked(
    element: Div,
    tag: &str,
    classes: &[&str],
    id: Option<String>,
    masked: bool,
) -> NativeStyleScope<Div> {
    let mut node = semantic(tag, classes);
    let element = if masked {
        node.classes.push("appearance-reference-masked".into());
        element
            .relative()
            .text_color(Hsla::transparent_black())
            .child(ReferenceMask)
    } else {
        element
    };
    scope(element, node).resolve_style(move |mut element, css, window, cx| {
        if let Some(id) = id {
            record(&id, css, window, cx);
        }
        element = extra(element, css, window);
        if let Some(css) = css {
            if css.authored_property("height").is_none()
                && (css.authored_property("font-size").is_some()
                    || css.authored_property("line-height").is_some())
            {
                if let Some(height) = line_height(css, window) {
                    // The shelf labels are one line. Their box follows the authored font,
                    // rather than retaining the original fixed-height native approximation.
                    element = element.h(px(height)).line_height(px(height));
                }
            }
        }
        element
    })
}

#[derive(IntoElement)]
struct ReferenceMask;
impl RenderOnce for ReferenceMask {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let font = w.text_style().font_size.to_pixels(w.rem_size()).as_f32();
        let color = twilight_ui::ActiveThemeState::for_window(w, cx)
            .map(|t| t.tokens.color("color.neutral.500"))
            .unwrap_or_else(|| rgb(0x64748b).into());
        surface(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(relative(0.5))
                .mt(px(-font * 0.35))
                .h(px(font * 0.7))
                .rounded(px(font * 0.25))
                .bg(color.opacity(0.24)),
            "span",
            &["appearance-reference-mask"],
        )
    }
}

pub(super) fn length(value: &str, font: f32, window: &Window) -> Option<gpui::Length> {
    Some(match CssLength::parse(value)? {
        CssLength::Px(n) => px(n).into(),
        CssLength::Em(n) => px(n * font).into(),
        CssLength::Rem(n) => px(n * window.rem_size().as_f32()).into(),
        CssLength::Vw(n) => px(n * window.viewport_size().width.as_f32() / 100.).into(),
        CssLength::Vh(n) => px(n * window.viewport_size().height.as_f32() / 100.).into(),
        CssLength::Percent(n) => relative(n / 100.).into(),
        CssLength::Auto => gpui::Length::Auto,
    })
}

pub(super) fn pixels(value: &str, font: f32, window: &Window) -> Option<f32> {
    match length(value, font, window)? {
        gpui::Length::Definite(DefiniteLength::Absolute(value)) => {
            Some(value.to_pixels(window.rem_size()).as_f32())
        }
        _ => None,
    }
}

fn line_height(css: &ComputedStyle, window: &Window) -> Option<f32> {
    let value = css.properties.get("line-height")?;
    value
        .parse::<f32>()
        .ok()
        .map(|n| n * css.font_px)
        .or_else(|| {
            value
                .strip_suffix('%')
                .and_then(|n| n.parse::<f32>().ok())
                .map(|n| n * css.font_px / 100.)
        })
        .or_else(|| pixels(value, css.font_px, window))
}

pub(super) fn extra<E: Styled>(element: E, css: Option<&ComputedStyle>, window: &Window) -> E {
    extra_with_baseline(element, css, window, false)
}

/// Opt-in for components whose native boxes now consume the original CSS.
/// Existing LocalDashboard callers retain their authored-override contract.
pub(super) fn computed_extra<E: Styled>(element: E, css: Option<&ComputedStyle>, window: &Window) -> E {
    extra_with_baseline(element, css, window, true)
}

fn extra_with_baseline<E: Styled>(mut element: E, css: Option<&ComputedStyle>, window: &Window, baseline: bool) -> E {
    let Some(css) = css else { return element };
    let property = |name| if baseline { css.properties.get(name).map(String::as_str) } else { css.authored_property(name) };
    let measure = |name| property(name).and_then(|v| length(v, css.font_px, window));
    for (name, maximum, width) in [
        ("min-width", false, true),
        ("max-width", true, true),
        ("min-height", false, false),
        ("max-height", true, false),
    ] {
        if let Some(value) = measure(name) {
            let size = if maximum {
                &mut element.style().max_size
            } else {
                &mut element.style().min_size
            };
            if width {
                size.width = Some(value);
            } else {
                size.height = Some(value);
            }
        }
    }
    for (index, name) in ["top", "right", "bottom", "left"].iter().enumerate() {
        if let Some(value) = measure(name) {
            let inset = &mut element.style().inset;
            match index {
                0 => inset.top = Some(value),
                1 => inset.right = Some(value),
                2 => inset.bottom = Some(value),
                _ => inset.left = Some(value),
            }
        }
    }
    if let Some(value) = property("font-family").filter(|v| *v != "inherit") {
        if let Some(family) = value
            .split(',')
            .map(|v| v.trim().trim_matches(['\'', '"']))
            .find(|v| !v.is_empty())
        {
            element = element.font_family(if family == "system-ui" {
                "Segoe UI".to_owned()
            } else {
                family.to_owned()
            });
        }
    }
    if let Some(value) = property("font-style") {
        element.style().text.font_style = Some(if value == "italic" {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        });
    }
    if property("line-height").is_some() {
        if let Some(value) = line_height(css, window) {
            element = element.line_height(px(value));
        }
    }
    if let Some(value) = property("text-align") {
        element = match value {
            "center" => element.text_center(),
            "right" | "end" => element.text_right(),
            _ => element.text_left(),
        };
    }
    if let Some(value) = property("text-decoration-line") {
        element = if value.contains("underline") {
            element.underline()
        } else {
            element.text_decoration_none()
        };
    }
    if let Some(value) = property("box-shadow") {
        element = element.shadow(
            twilight_ui::parse_css_shadows(value)
                .into_iter()
                .map(|mut shadow| {
                    shadow.blur_radius = shadow.blur_radius * 0.5;
                    shadow
                })
                .collect::<Vec<_>>(),
        );
    }
    if let Some(value) = property("display") {
        element.style().display = match value {
            "none" => Some(Display::None),
            "grid" | "inline-grid" => Some(Display::Grid),
            "flex" | "inline-flex" => Some(Display::Flex),
            "block" | "inline" | "inline-block" => Some(Display::Block),
            _ => element.style().display,
        };
    }
    if let Some(value) = property("position") {
        element.style().position = Some(if value == "absolute" {
            Position::Absolute
        } else {
            Position::Relative
        });
    }
    if let Some(value) = property("flex-direction") {
        element = match value {
            "column" => element.flex_col(),
            "row-reverse" => element.flex_row_reverse(),
            "column-reverse" => element.flex_col_reverse(),
            _ => element.flex_row(),
        };
    }
    if let Some(value) = property("flex-wrap") {
        element.style().flex_wrap = Some(match value {
            "wrap" => FlexWrap::Wrap,
            "wrap-reverse" => FlexWrap::WrapReverse,
            _ => FlexWrap::NoWrap,
        });
    }
    if let Some(value) = property("align-items") {
        element = match value {
            "center" => element.items_center(),
            "end" | "flex-end" => element.items_end(),
            "start" | "flex-start" => element.items_start(),
            "baseline" => element.items_baseline(),
            _ => element.items_stretch(),
        };
    }
    if let Some(value) = property("align-self") {
        element = match value {
            "center" => element.self_center(),
            "end" | "flex-end" => element.self_end(),
            "start" | "flex-start" => element.self_start(),
            "stretch" => element.self_stretch(),
            _ => element,
        };
    }
    if let Some(value) = property("white-space") {
        element = if value == "nowrap" {
            element.whitespace_nowrap()
        } else {
            element.whitespace_normal()
        };
    }
    if let Some(value) = property("justify-content") {
        element = match value {
            "center" => element.justify_center(),
            "end" | "flex-end" => element.justify_end(),
            "space-between" => element.justify_between(),
            "space-around" => element.justify_around(),
            "space-evenly" => element.justify_evenly(),
            _ => element.justify_start(),
        };
    }
    if let Some(value) = property("flex-grow").and_then(|v| v.parse().ok()) {
        element.style().flex_grow = Some(value);
    }
    if let Some(value) = property("flex-shrink").and_then(|v| v.parse().ok()) {
        element.style().flex_shrink = Some(value);
    }
    if let Some(value) = measure("flex-basis") {
        element.style().flex_basis = Some(value);
    }
    if let Some(value) = property("aspect-ratio").and_then(aspect_ratio) {
        element.style().aspect_ratio = Some(value);
        if property("height").is_none() {
            element.style().size.height = Some(gpui::Length::Auto);
        }
    }
    for (name, x, y) in [
        ("overflow", true, true),
        ("overflow-x", true, false),
        ("overflow-y", false, true),
    ] {
        if let Some(value) = property(name).and_then(|v| match v {
            "hidden" | "clip" => Some(Overflow::Hidden),
            "visible" => Some(Overflow::Visible),
            _ => None,
        }) {
            if x {
                element.style().overflow.x = Some(value);
            }
            if y {
                element.style().overflow.y = Some(value);
            }
        }
    }
    element
}

fn aspect_ratio(value: &str) -> Option<f32> {
    let mut parts = value.split('/').map(str::trim);
    let width = parts.next()?.parse::<f32>().ok()?;
    let height = parts.next().unwrap_or("1").parse::<f32>().ok()?;
    (width > 0. && height > 0.).then_some(width / height)
}

pub(super) fn outline(baseline: Option<(f32, f32, f32, Hsla)>) -> impl IntoElement {
    outline_mode(baseline, false)
}

pub(super) fn outline_mode(baseline: Option<(f32, f32, f32, Hsla)>, computed: bool) -> impl IntoElement {
    canvas(
        move |_, w, cx| {
            let style = twilight_ui::native_style_scope::current(w, cx).map(|c| c.current_style());
            let Some(style) = style else { return baseline };
            let authored = style.authored_property("outline-width").is_some()
                || style.authored_property("outline-style").is_some()
                || style.authored_property("outline-color").is_some()
                || style.authored_property("outline-offset").is_some();
            if !authored && !(computed && style.properties.contains_key("outline-style")) {
                return baseline;
            }
            if style
                .properties
                .get("outline-style")
                .is_some_and(|s| s == "none")
            {
                return None;
            }
            let value = |key: &str, fallback: f32| {
                style
                    .properties
                    .get(key)
                    .and_then(|v| pixels(v, style.font_px, w))
                    .unwrap_or(fallback)
            };
            let color = style
                .properties
                .get("outline-color")
                .and_then(|v| twilight_ui::parse_css_color(v))
                .unwrap_or(w.text_style().color);
            Some((
                value("outline-width", 2.),
                value("outline-offset", 0.),
                value("border-top-left-radius", 0.),
                color,
            ))
        },
        |bounds, value, w, _| {
            if let Some((width, offset, radius, color)) = value {
                let outer = bounds.dilate(px(width + offset));
                w.paint_quad(quad(
                    outer,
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum GridColumns {
    Fixed(u16),
    Fill(f32),
}
fn grid_columns(value: &str) -> Option<GridColumns> {
    let value = value.trim();
    let args = value.strip_prefix("repeat(")?.strip_suffix(')')?;
    let (count, track) = args.split_once(',')?;
    let count = count.trim();
    let track = track.trim();
    if let Ok(count) = count.parse::<u16>() {
        if count > 0
            && (track == "1fr"
                || track.replace(' ', "") == "minmax(0,1fr)"
                || track.replace(' ', "") == "minmax(0px,1fr)")
        {
            return Some(GridColumns::Fixed(count));
        }
    }
    if matches!(count, "auto-fill" | "auto-fit") {
        let args = track.strip_prefix("minmax(")?.strip_suffix(')')?;
        let (minimum, maximum) = args.split_once(',')?;
        let minimum = minimum.trim().strip_suffix("px")?.parse::<f32>().ok()?;
        if minimum > 0. && maximum.trim() == "1fr" {
            return Some(GridColumns::Fill(minimum));
        }
    }
    None
}

pub(super) fn grid(
    element: Div,
    class: &'static str,
    width: f32,
    gap: f32,
    w: &mut Window,
    cx: &mut App,
) -> NativeStyleScope<Div> {
    let measured = w.use_keyed_state(format!("home-shelves-{class}-width"), cx, |_, _| width);
    let observed = measured.clone();
    scope(element, semantic("div", &[class]))
        .resolve_style(move |mut element, style, w, cx| {
            element = extra(element, style, w);
            if let Some(style) = style {
                if let Some(value) = style.authored_property("grid-template-columns") {
                    if let Some(columns) = grid_columns(value) {
                        let gap = style
                            .properties
                            .get("column-gap")
                            .and_then(|v| pixels(v, style.font_px, w))
                            .unwrap_or(gap);
                        let columns = match columns {
                            GridColumns::Fixed(n) => n,
                            GridColumns::Fill(min) => {
                                (((*measured.read(cx) + gap) / (min + gap)).floor().max(1.) as u16)
                            }
                        };
                        element = element.grid_cols(columns);
                    } else if cx
                        .try_global::<twilight_ui::audit::NativeUiAudit>()
                        .is_some()
                    {
                        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                            .values
                            .insert(format!("home-css-unsupported-{class}-grid"), value.into());
                    }
                }
            }
            element
        })
        .observe_layout(move |size, w, cx| {
            if (*observed.read(cx) - size.width).abs() > 0.01 {
                observed.update(cx, |value, _| *value = size.width);
                w.request_layout_retry();
            }
        })
}

/// Layer transforms change the real child's paint while keeping its CSS flow box.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pose {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            scale: 1.,
            x: 0.,
            y: 0.,
        }
    }
}

pub(super) fn transform(value: &str, font: f32, window: &Window) -> Option<Pose> {
    if value.trim() == "none" {
        return Some(Pose::default());
    }
    let mut pose = Pose::default();
    for function in value.split(')').map(str::trim).filter(|v| !v.is_empty()) {
        let (name, args) = function.split_once('(')?;
        let values = args
            .split([',', ' '])
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>();
        match name.trim() {
            "scale" if values.len() == 1 => pose.scale *= values[0].parse::<f32>().ok()?,
            "translateX" => pose.x += pixels(values.first()?, font, window)?,
            "translateY" => pose.y += pixels(values.first()?, font, window)?,
            "translate" if values.len() == 2 => {
                pose.x += pixels(values[0], font, window)?;
                pose.y += pixels(values[1], font, window)?;
            }
            "translate3d" if values.len() == 3 && pixels(values[2], font, window)? == 0. => {
                pose.x += pixels(values[0], font, window)?;
                pose.y += pixels(values[1], font, window)?;
            }
            _ => return None,
        }
    }
    Some(pose)
}

pub(super) struct Painted {
    pub child: AnyElement,
    pub pose: Rc<Cell<Pose>>,
}

#[derive(IntoElement)]
pub(super) struct PlaybackIcon {
    pub side: f32,
}
impl RenderOnce for PlaybackIcon {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = twilight_ui::native_style_scope::current(w, cx)
            .map(|c| c.current_style())
            .filter(|s| s.authored_property("font-size").is_some())
            .map(|s| s.font_px)
            .unwrap_or(self.side);
        twilight_ui::ThemeIcon::new(twilight_theme::ThemeIconSlot::PlaybackPlay)
            .size(px(size))
            .color(w.text_style().color)
    }
}
impl Element for Painted {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let pose = self.pose.get();
        w.paint_transformed_layer(
            bounds.center(),
            pose.scale,
            point(px(pose.x), px(pose.y)),
            |w| self.child.paint(w, cx),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_theme::native_style::{ElementTree, NativeStylesheet};
    #[core::prelude::v1::test]
    fn shelf_ancestry_important_and_inline_bar_width_have_original_precedence() {
        let sheet = NativeStylesheet::parse(".home .chart-row:hover .chart-title {color:#d45678!important}.chart-bar span{width:80%}.home .chart-bar span{width:75%!important}").unwrap();
        let mut tree = ElementTree::default();
        let home = tree.push(super::super::home_css::home(), None);
        let section = tree.push(semantic("section", &["content-block"]), Some(home));
        let grid = tree.push(semantic("div", &["footprint-grid"]), Some(section));
        let panel = tree.push(semantic("article", &["chart-panel"]), Some(grid));
        let list = tree.push(semantic("div", &["chart-list"]), Some(panel));
        let mut node = semantic("button", &["chart-row"]);
        node.state.hover = true;
        let row = tree.push(node, Some(list));
        let meta = tree.push(semantic("span", &["chart-meta"]), Some(row));
        let title = tree.push(semantic("span", &["chart-title"]), Some(meta));
        let bar = tree.push(semantic("span", &["chart-bar"]), Some(meta));
        let mut fill = semantic("span", &[]);
        fill.inline.insert("width".into(), "38%".into());
        let fill = tree.push(fill, Some(bar));
        assert_eq!(
            sheet
                .compute(&tree, title, &Default::default())
                .authored_property("color"),
            Some("#d45678")
        );
        assert_eq!(
            sheet
                .compute(&tree, fill, &Default::default())
                .authored_property("width"),
            Some("75%")
        );
    }
    #[core::prelude::v1::test]
    fn square_and_wide_cover_ratios_are_checked() {
        assert_eq!(aspect_ratio("1"), Some(1.));
        assert_eq!(aspect_ratio("4 / 3"), Some(4. / 3.));
        assert_eq!(aspect_ratio("auto"), None);
        assert_eq!(aspect_ratio("1 / 0"), None);
    }
    #[core::prelude::v1::test]
    fn authored_repeat_tracks_keep_native_grid_limits_explicit() {
        assert_eq!(
            grid_columns("repeat(3, minmax(0, 1fr))"),
            Some(GridColumns::Fixed(3))
        );
        assert_eq!(
            grid_columns("repeat(auto-fill, minmax(136px, 1fr))"),
            Some(GridColumns::Fill(136.))
        );
        assert_eq!(grid_columns("34px 46px minmax(0,1fr) auto"), None);
        assert_eq!(grid_columns("repeat(0, 1fr)"), None);
    }
}
