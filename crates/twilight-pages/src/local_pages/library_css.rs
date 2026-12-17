//! SongList's original selector tree over its shared native table renderer.
use gpui::{App, Div, Element as GpuiElement, FocusHandle, Stateful, Styled, Window, prelude::*};
use twilight_theme::native_style::{Element, Length};
use twilight_ui::native_style_scope::{NativeStyleScope, current, scope};
use std::{cell::RefCell, ops::Range, rc::Rc};

#[derive(Clone, Copy, Default)]
pub(super) struct TableGeometry {
    pub top: f32,
    pub stride: f32,
}

/// The page owns scrolling. Reuse the established virtual-range math while
/// laying out only the rows inside its actual clipping rectangle.
pub(super) struct PageRows {
    count: usize,
    render: Rc<dyn Fn(Range<usize>, Range<usize>, &mut Window, &mut App) -> Vec<gpui::AnyElement>>,
    scroll: gpui::UniformListScrollHandle,
    geometry: Rc<RefCell<TableGeometry>>,
    stride: f32,
    row_semantic: Element,
    /// Nova's hand-drawn rows: the look scales the painted row, so the stride follows it.
    nova_rows: bool,
    spacer: Option<gpui::AnyElement>,
    rows: Vec<gpui::AnyElement>,
}
impl PageRows {
    pub(super) fn new(
        count: usize,
        render: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<gpui::AnyElement> + 'static,
        scroll: gpui::UniformListScrollHandle,
        geometry: Rc<RefCell<TableGeometry>>,
    ) -> Self {
        Self::with_visible_range(count, move |range, _, w, cx| render(range, w, cx), scroll, geometry)
    }
    pub(super) fn with_visible_range(
        count: usize,
        render: impl Fn(Range<usize>, Range<usize>, &mut Window, &mut App) -> Vec<gpui::AnyElement> + 'static,
        scroll: gpui::UniformListScrollHandle,
        geometry: Rc<RefCell<TableGeometry>>,
    ) -> Self {
        Self { count, render: Rc::new(render), scroll, geometry, stride: 68., row_semantic: row_semantic(false, false, false), nova_rows: false, spacer: None, rows: Vec::new() }
    }
    pub(super) fn row_semantic(mut self, semantic: Element) -> Self {
        self.row_semantic = semantic;
        self
    }
    /// Rows painted by the Nova pages, whose height the look scales (`nova::row`, the
    /// identity in the classic edition); classic rows keep their authored height.
    pub(super) fn nova_rows(mut self) -> Self {
        self.nova_rows = true;
        self
    }
}
impl GpuiElement for PageRows {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<gpui::ElementId> { Some("library-page-rows".into()) }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (gpui::LayoutId, ()) {
        let row = row_height(&self.row_semantic, window, cx);
        let row = if self.nova_rows { twilight_ui::nova::row(row) } else { row };
        self.stride = row + 4.;
        let mut spacer = gpui::div().w_full().h(gpui::px(self.count as f32 * self.stride)).flex_shrink_0().into_any_element();
        let id = spacer.request_layout(window, cx);
        self.spacer = Some(spacer);
        (id, ())
    }
    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: gpui::Bounds<gpui::Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let base = self.scroll.0.borrow().base_handle.clone();
        let host = base.bounds();
        let offset = base.offset();
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            let key=format!("library-scroll:{:?}",window.window_handle().window_id());
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(key,serde_json::json!({"offset":-offset.y.as_f32(),"limit":base.max_offset().y.as_f32(),"stride":self.stride,"count":self.count,"viewport":[host.size.width.as_f32(),host.size.height.as_f32()]}).to_string());
        }
        let top = bounds.origin.y.as_f32() - host.origin.y.as_f32() - offset.y.as_f32();
        *self.geometry.borrow_mut() = TableGeometry { top, stride: self.stride };
        let deferred = self.scroll.0.borrow_mut().deferred_scroll_to_item.take();
        if let Some(request) = deferred.filter(|_| self.count > 0) {
            let item_top = top + request.item_index.min(self.count - 1) as f32 * self.stride;
            let view_top = -offset.y.as_f32();
            // Caption and standard player float over this scrollport. The page
            // keeps its original 132px end padding, while locate reveals rows
            // inside the usable interval instead of behind either overlay.
            let view_height = (host.size.height.as_f32()-110.).max(self.stride);
            let item_bottom = item_top + self.stride;
            let before = request.offset as f32 * self.stride;
            if request.scroll_strict || item_top < view_top + before + 40. || item_bottom > view_top + view_height {
                let target = match request.strategy {
                    gpui::ScrollStrategy::Top => item_top - before - 40.,
                    gpui::ScrollStrategy::Center => item_top - (view_height + 40. - self.stride - before) / 2.,
                    gpui::ScrollStrategy::Bottom => item_bottom - view_height,
                    gpui::ScrollStrategy::Nearest if item_top < view_top + before + 40. => item_top - before - 40.,
                    gpui::ScrollStrategy::Nearest => item_bottom - view_height,
                }.clamp(0., base.max_offset().y.as_f32());
                base.set_offset(gpui::point(offset.x, gpui::px(-target)));
                window.refresh();
            }
        }
        let mask = window.content_mask().bounds;
        let range = twilight_ui::virtual_list::compute_virtual_table_range(
            self.count, (mask.origin.y - bounds.origin.y).as_f32(), mask.size.height.as_f32(), 0., self.stride, 6,
        );
        let visible = visible_rows((mask.origin.y - bounds.origin.y).as_f32(), mask.size.height.as_f32(), self.stride, self.count);
        self.rows = (self.render)(range.start..range.end, visible, window, cx);
        for (index, row) in (range.start..range.end).zip(self.rows.iter_mut()) {
            twilight_ui::audit::record(format!("library-row-{index}"),vec![gpui::Bounds::new(bounds.origin+gpui::point(gpui::px(0.),gpui::px(index as f32*self.stride+2.)),gpui::size(bounds.size.width,gpui::px(self.stride-4.)))],cx);
            row.layout_as_root(gpui::size(gpui::AvailableSpace::Definite(bounds.size.width), gpui::AvailableSpace::Definite(gpui::px(self.stride))), window, cx);
            row.prepaint_at(bounds.origin + gpui::point(gpui::px(0.), gpui::px(index as f32 * self.stride)), window, cx);
        }
    }
    fn paint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: gpui::Bounds<gpui::Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        for row in &mut self.rows { row.paint(window, cx); }
    }
}

// Unlike overscan, this must be empty when the table is entirely below the hero.
fn visible_rows(top: f32, height: f32, stride: f32, count: usize) -> Range<usize> {
    if height <= 0. { return 0..0; }
    let start = (top / stride).floor() as usize;
    let end = ((top + height) / stride).ceil() as usize;
    start.min(count)..end.min(count)
}

#[test]
fn visible_rows_exclude_overscan_but_include_partial_rows() {
    assert_eq!(visible_rows(-300., 200., 68., 50), 0..0);
    assert_eq!(visible_rows(-150., 200., 68., 50), 0..1);
    assert_eq!(visible_rows(68., 136., 68., 50), 1..3);
    assert_eq!(visible_rows(69., 136., 68., 50), 1..4);
    assert_eq!(visible_rows(690., 136., 68., 10), 10..10);
}

pub(super) const COMPONENT: &str = "data-v-te-song-list";

pub(super) fn semantic(tag: &str, classes: &[&str]) -> Element {
    Element::new(tag, classes).attribute(COMPONENT, "")
}

pub(super) fn surface<E: GpuiElement + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    scope(element, semantic(tag, classes))
}

pub(super) fn interactive(
    element: Stateful<Div>,
    semantic: Element,
    focus: Option<FocusHandle>,
) -> NativeStyleScope<Stateful<Div>> {
    interactive_defaults(element,semantic,focus,None,gpui::rgb(0x8386de).into())
}

pub(super) fn interactive_defaults(
    element:Stateful<Div>,semantic:Element,focus:Option<FocusHandle>,
    default_hover:Option<gpui::Hsla>,focus_color:gpui::Hsla,
) -> NativeStyleScope<Stateful<Div>> {
    scope(element, semantic)
        .prepare(move |element, semantic, window, cx| {
            let id = GpuiElement::id(&element).expect("library interactive ID");
            let hovered = window.use_keyed_state(format!("library-css-hover-{id}"), cx, |_, _| false);
            semantic.state.hover = *hovered.read(cx);
            if let Some(focus) = &focus {
                semantic.state.focus = focus.is_focused(window);
                semantic.state.focus_visible = semantic.state.focus && window.last_input_was_keyboard();
            }
            element.on_hover(move |value, window, cx| {
                hovered.update(cx, |state, cx| {
                    if *state != *value { *state = *value; cx.notify(); }
                });
                window.refresh();
            })
        })
        .style_states(move |element, css| {
            let hover = css.clone();
            let active = css.clone();
            let focus = css.clone();
            let visible = css;
            element
                .hover(move |s| hover.hover(if let Some(color)=default_hover{s.bg(color)}else{s}))
                .active(move |s| active.active(s))
                .focus(move |s| focus.focus(s))
                .focus_visible(move |s| visible.focus_visible(s.border_1().border_color(focus_color)))
        })
}

pub(super) fn row_semantic(selected: bool, playing: bool, manual: bool) -> Element {
    let mut classes = vec!["track-row"];
    if selected { classes.push("track-selected"); }
    if playing { classes.push("track-playing"); }
    if manual { classes.push("playlist-draggable"); }
    let mut element = semantic("tr", &classes)
        .attribute("data-te-interactive", "")
        .attribute("tabindex", "0")
        .attribute("aria-selected", if selected { "true" } else { "false" })
        .inline("height", "64px");
    if playing { element = element.attribute("aria-current", "true"); }
    element
}

/// The native uniform list measures the same painted row and its two 2px margins.
/// Source CSS can override the inline 64px only with !important.
pub(super) fn row_height(semantic: &Element, window: &Window, cx: &App) -> f32 {
    let Some(context) = current(window, cx) else { return 64.; };
    let style = context.compute_shared(semantic.clone());
    let length = style.patch.height.unwrap_or(Length::Px(64.));
    match length {
        Length::Px(n) => n,
        Length::Em(n) => n * style.font_px,
        Length::Rem(n) => n * style.root_font_px,
        Length::Vw(n) => n * window.viewport_size().width.as_f32() / 100.,
        Length::Vh(n) => n * window.viewport_size().height.as_f32() / 100.,
        _ => 64.,
    }.max(1.)
}
