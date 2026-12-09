//! O(1) 100k-item virtualization math & GPUI [`VirtualTable`] / [`VirtualGrid`] components.
//!
//! Mirrors `songListVirtualWindow.ts` (`getSongListVirtualRange`, responsive breakpoints at
//! `640px` / `900px`, grid column/stride estimators, and O(log N) prefix-sum offset index).

use crate::controls::OverlayScrollbar;
use crate::theme_cx::ActiveThemeState;
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    StyleRefinement, Styled, UniformListScrollHandle, Window, div, px, uniform_list,
};
use std::ops::Range;
use std::rc::Rc;

pub const DEFAULT_TABLE_OVERSCAN_ROWS: usize = 6;
pub const DEFAULT_GRID_OVERSCAN_ROWS: usize = 2;
pub const GRID_AZ_SCAN_OFFSET_PX: f32 = 104.0;
pub const GRID_AZ_SCROLL_PADDING_PX: f32 = 92.0;

/// Computed visible range `[start, end)` and total height for uniform virtualized tables.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualTableRange {
    pub start: usize,
    pub end: usize,
    pub offset_top_px: f32,
    pub total_height_px: f32,
}

/// Computes `[start, end)` item indices & top spacer for a uniform-height virtual table.
pub fn compute_virtual_table_range(
    item_count: usize,
    scroll_top_px: f32,
    viewport_height_px: f32,
    table_offset_top_px: f32,
    row_height_px: f32,
    overscan_rows: usize,
) -> VirtualTableRange {
    let safe_row = row_height_px.max(1.0);
    let safe_vh = viewport_height_px.max(0.0);
    let total_height_px = (item_count as f32) * safe_row;
    if item_count == 0 {
        return VirtualTableRange {
            start: 0,
            end: 0,
            offset_top_px: 0.0,
            total_height_px: 0.0,
        };
    }
    let virtual_scroll = (scroll_top_px - table_offset_top_px).max(0.0);
    let visible_plus_overscan =
        (safe_vh / safe_row).ceil() as usize + overscan_rows.saturating_mul(2);
    let raw_start = (virtual_scroll / safe_row).floor().max(0.0) as usize;
    let clamped_start = raw_start.saturating_sub(overscan_rows);
    let max_start = item_count.saturating_sub(visible_plus_overscan);
    let start = clamped_start.min(max_start);
    let end = (start + visible_plus_overscan).min(item_count);
    VirtualTableRange {
        start,
        end,
        offset_top_px: (start as f32) * safe_row,
        total_height_px,
    }
}

/// Computes centered scroll offset for locating an item inside a virtualized table.
pub fn scroll_top_for_centered_index(
    index: usize,
    item_count: usize,
    viewport_height_px: f32,
    table_offset_top_px: f32,
    row_height_px: f32,
) -> f32 {
    if item_count == 0 {
        return 0.0;
    }
    let safe_row = row_height_px.max(1.0);
    let safe_vh = viewport_height_px.max(0.0);
    let safe_off = table_offset_top_px.max(0.0);
    let clamped_idx = index.min(item_count - 1);
    let max_scroll = (safe_off + (item_count as f32) * safe_row - safe_vh).max(0.0);
    let centered = safe_off + (clamped_idx as f32) * safe_row - (safe_vh - safe_row) * 0.5;
    centered.clamp(0.0, max_scroll)
}

/// Responsive card grid layout constants (`<= 640px`, `<= 900px`, desktop `> 900px`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridLayoutMetrics {
    pub min_column_width: f32,
    pub column_gap: f32,
    pub row_gap: f32,
    pub pad_x: f32,
    pub pad_y: f32,
}

/// Resolves responsive card grid metrics matching `resolveGridLayoutMetrics`.
pub const fn resolve_grid_layout_metrics(viewport_width_px: f32) -> GridLayoutMetrics {
    if viewport_width_px <= 640.0 {
        GridLayoutMetrics {
            min_column_width: 128.0,
            column_gap: 10.0,
            row_gap: 12.0,
            pad_x: 16.0,
            pad_y: 18.0,
        }
    } else if viewport_width_px <= 900.0 {
        GridLayoutMetrics {
            min_column_width: 160.0,
            column_gap: 14.0,
            row_gap: 16.0,
            pad_x: 20.0,
            pad_y: 22.0,
        }
    } else {
        GridLayoutMetrics {
            min_column_width: 192.0,
            column_gap: 20.0,
            row_gap: 22.0,
            pad_x: 26.0,
            pad_y: 28.0,
        }
    }
}

/// Estimates column count fitting inside `container_width_px` for `viewport_width_px`.
pub fn estimate_grid_columns(container_width_px: f32, viewport_width_px: f32) -> usize {
    let m = resolve_grid_layout_metrics(viewport_width_px);
    let w = container_width_px.max(0.0);
    ((w + m.column_gap) / (m.min_column_width + m.column_gap))
        .floor()
        .max(1.0) as usize
}

/// Computes single-column pixel width given `container_width_px`, `columns`, and `column_gap`.
pub fn grid_column_width_px(container_width_px: f32, columns: usize, column_gap: f32) -> f32 {
    let cols = columns.max(1) as f32;
    let total_gaps = column_gap * (cols - 1.0);
    ((container_width_px - total_gaps) / cols).max(1.0)
}

/// Estimates standard card grid vertical row stride matching `estimateGridRowStride`.
pub fn estimate_grid_row_stride(column_width_px: f32, viewport_width_px: f32) -> f32 {
    let m = resolve_grid_layout_metrics(viewport_width_px);
    let cover = (column_width_px - m.pad_x).max(1.0);
    let text_block = 46.0;
    (cover + m.pad_y + text_block + m.row_gap).round().max(1.0)
}

/// Estimates album card grid vertical row stride matching `estimateAlbumGridRowStride`.
pub fn estimate_album_grid_row_stride(
    column_width_px: f32,
    viewport_width_px: f32,
    body_font_size: f32,
) -> f32 {
    let text_h = body_font_size * (2.8 + 0.93 * 1.5 + 0.82 * 1.5);
    let gap = resolve_grid_layout_metrics(viewport_width_px).row_gap;
    (column_width_px + text_h + 26.0 + gap).ceil().max(1.0)
}

/// Visible slice `[start_item, end_item)` and row metadata for virtualized card grids.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualGridRange {
    pub start_item: usize,
    pub end_item: usize,
    pub start_row: usize,
    pub end_row: usize,
    pub total_rows: usize,
    pub columns: usize,
    pub row_stride_px: f32,
    pub total_height_px: f32,
}

/// Computes `[start_item, end_item)` and row range for a multi-column card grid.
pub fn compute_virtual_grid_range(
    item_count: usize,
    scroll_top_px: f32,
    viewport_height_px: f32,
    grid_offset_top_px: f32,
    columns: usize,
    row_stride_px: f32,
    overscan_rows: usize,
) -> VirtualGridRange {
    let cols = columns.max(1);
    let stride = row_stride_px.max(1.0);
    let total_rows = item_count.div_ceil(cols);
    let total_height_px = (total_rows as f32) * stride;
    if item_count == 0 {
        return VirtualGridRange {
            start_item: 0,
            end_item: 0,
            start_row: 0,
            end_row: 0,
            total_rows: 0,
            columns: cols,
            row_stride_px: stride,
            total_height_px: 0.0,
        };
    }
    let virtual_scroll = (scroll_top_px - grid_offset_top_px).max(0.0);
    let visible_rows =
        (viewport_height_px.max(0.0) / stride).ceil() as usize + overscan_rows.saturating_mul(2);
    let raw_start_row = (virtual_scroll / stride).floor().max(0.0) as usize;
    let start_row = raw_start_row
        .saturating_sub(overscan_rows)
        .min(total_rows.saturating_sub(visible_rows));
    let end_row = (start_row + visible_rows).min(total_rows);
    VirtualGridRange {
        start_item: (start_row * cols).min(item_count),
        end_item: (end_row * cols).min(item_count),
        start_row,
        end_row,
        total_rows,
        columns: cols,
        row_stride_px: stride,
        total_height_px,
    }
}

/// Computes target scroll top for an item inside a multi-column grid (matching A-Z jump).
pub fn scroll_top_for_grid_index(
    index: usize,
    item_count: usize,
    columns: usize,
    row_stride_px: f32,
    grid_offset_top_px: f32,
    header_padding_px: f32,
) -> f32 {
    if item_count == 0 {
        return 0.0;
    }
    let cols = columns.max(1);
    let stride = row_stride_px.max(1.0);
    let row = index.min(item_count - 1) / cols;
    (grid_offset_top_px + (row as f32) * stride - header_padding_px).max(0.0)
}

/// Maximum number of cards rendered concurrently in the grid viewport + overscan rows.
pub fn max_mounted_grid_cards(
    viewport_height_px: f32,
    row_stride_px: f32,
    columns: usize,
    overscan_rows: usize,
) -> usize {
    let cols = columns.max(1);
    let visible_rows = (viewport_height_px.max(0.0) / row_stride_px.max(1.0)).ceil() as usize;
    (visible_rows + overscan_rows.saturating_mul(2)) * cols
}

/// Prefix-sum cumulative Y-offset index enabling O(log N) virtualization for variable-height lists.
#[derive(Debug, Clone, Default)]
pub struct PrefixOffsetIndex {
    /// Length = `item_count + 1`, `offsets[0] == 0.0`, `offsets[i + 1] = offsets[i] + height[i]`.
    offsets: Vec<f32>,
}

impl PrefixOffsetIndex {
    /// Builds a prefix-sum offset index from per-row pixel heights.
    pub fn from_heights(heights: &[f32]) -> Self {
        let mut offsets = Vec::with_capacity(heights.len() + 1);
        let mut acc = 0.0_f32;
        offsets.push(0.0);
        for &h in heights {
            acc += h.max(0.0);
            offsets.push(acc);
        }
        Self { offsets }
    }

    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total_height_px(&self) -> f32 {
        self.offsets.last().copied().unwrap_or(0.0)
    }

    pub fn item_top_px(&self, index: usize) -> f32 {
        self.offsets
            .get(index)
            .copied()
            .unwrap_or_else(|| self.total_height_px())
    }

    /// Returns visible `[start, end)` range overlapping `[scroll_top_px, scroll_top_px + viewport_height_px]`.
    pub fn visible_range(
        &self,
        scroll_top_px: f32,
        viewport_height_px: f32,
        overscan: usize,
    ) -> Range<usize> {
        let count = self.len();
        if count == 0 {
            return 0..0;
        }
        let top = scroll_top_px.max(0.0);
        let bottom = top + viewport_height_px.max(0.0);
        let first_visible = self
            .offsets
            .partition_point(|&off| off <= top)
            .saturating_sub(1)
            .min(count - 1);
        let after_last = self.offsets.partition_point(|&off| off < bottom).min(count);
        let start = first_visible.saturating_sub(overscan);
        let end = (after_last + overscan).min(count).max(start + 1).min(count);
        start..end
    }
}

/// High-throughput GPUI uniform-row virtualized table supporting 100k+ items via [`gpui::uniform_list`].
#[derive(IntoElement)]
pub struct VirtualTable {
    id: ElementId,
    item_count: usize,
    scroll_handle: Option<UniformListScrollHandle>,
    header: Option<AnyElement>,
    render_range: Rc<dyn Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement>>,
    show_scrollbar: bool,
    style: StyleRefinement,
}

impl VirtualTable {
    /// Creates a [`VirtualTable`] calling `render_range` ONLY for visible `[start, end)` items.
    pub fn new<R>(
        id: impl Into<ElementId>,
        item_count: usize,
        render_range: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
    ) -> Self
    where
        R: IntoElement,
    {
        let boxed = Rc::new(move |range: Range<usize>, win: &mut Window, cx: &mut App| {
            render_range(range, win, cx)
                .into_iter()
                .map(IntoElement::into_any_element)
                .collect()
        });
        Self {
            id: id.into(),
            item_count,
            scroll_handle: None,
            header: None,
            render_range: boxed,
            show_scrollbar: true,
            style: StyleRefinement::default(),
        }
    }

    /// Attaches a persistent [`UniformListScrollHandle`] for locate/scroll-to-item & scrollbar state.
    pub fn scroll_handle(mut self, handle: UniformListScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }

    /// Renders a non-scrolling sticky table header directly above the virtualized body.
    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }

    pub fn show_scrollbar(mut self, show: bool) -> Self {
        self.show_scrollbar = show;
        self
    }
}

impl Styled for VirtualTable {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for VirtualTable {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let border_col = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| gpui::Hsla::white().opacity(0.08));

        let renderer = self.render_range;
        let list_id = ElementId::Name(SharedString::from(format!("{}-list", self.id)));
        let mut list = uniform_list(list_id, self.item_count, move |range, win, app| {
            renderer(range, win, app)
        })
        .flex_1()
        .size_full();

        let base_scroll = self
            .scroll_handle
            .as_ref()
            .map(|h| h.0.borrow().base_handle.clone());
        if let Some(handle) = self.scroll_handle {
            list = list.track_scroll(&handle);
        }

        let mut body = div().relative().flex_1().w_full().min_h_0().child(list);
        if self.show_scrollbar {
            if let Some(sb_handle) = base_scroll {
                let sb_id = ElementId::Name(SharedString::from(format!("{}-sb", self.id)));
                body =
                    body.child(
                        div().absolute().top_0().bottom_0().right_0().child(
                            OverlayScrollbar::from_scroll_handle(sb_id, &sb_handle).near(true),
                        ),
                    );
            }
        }

        let mut root = div();
        *root.style() = self.style;
        if root.style().size.width.is_none() {
            root = root.w_full();
        }
        if root.style().size.height.is_none() {
            root = root.h_full();
        }
        root = root.flex().flex_col().min_h_0();
        if let Some(header) = self.header {
            root = root.child(
                div()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(border_col)
                    .child(header),
            );
        }
        root.child(body)
    }
}

/// High-throughput GPUI uniform-row virtualized grid supporting 100k+ artwork cards.
#[derive(IntoElement)]
pub struct VirtualGrid {
    id: ElementId,
    item_count: usize,
    columns: usize,
    column_gap: Pixels,
    row_gap: Pixels,
    paint_gutter: Pixels,
    scroll_handle: Option<UniformListScrollHandle>,
    render_item: Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>,
    show_scrollbar: bool,
    style: StyleRefinement,
}

impl VirtualGrid {
    /// Creates a multi-column virtualized card grid calling `render_item` only for visible rows.
    pub fn new<R>(
        id: impl Into<ElementId>,
        item_count: usize,
        columns: usize,
        render_item: impl Fn(usize, &mut Window, &mut App) -> R + 'static,
    ) -> Self
    where
        R: IntoElement,
    {
        let cols = columns.max(1);
        let boxed = Rc::new(move |idx: usize, win: &mut Window, cx: &mut App| {
            render_item(idx, win, cx).into_any_element()
        });
        Self {
            id: id.into(),
            item_count,
            columns: cols,
            column_gap: px(20.0),
            row_gap: px(22.0),
            paint_gutter: px(0.),
            scroll_handle: None,
            render_item: boxed,
            show_scrollbar: true,
            style: StyleRefinement::default(),
        }
    }

    pub fn gaps(mut self, column_gap: Pixels, row_gap: Pixels) -> Self {
        self.column_gap = column_gap;
        self.row_gap = row_gap;
        self
    }

    /// Extends the scrolling viewport around cards without moving their layout.
    /// This preserves outer shadows and translated hit targets at the grid edge.
    pub fn paint_gutter(mut self, gutter: Pixels) -> Self {
        self.paint_gutter = gutter.max(px(0.));
        self
    }

    pub fn scroll_handle(mut self, handle: UniformListScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }

    pub fn show_scrollbar(mut self, show: bool) -> Self {
        self.show_scrollbar = show;
        self
    }
}

impl Styled for VirtualGrid {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for VirtualGrid {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let cols = self.columns.max(1);
        let item_count = self.item_count;
        let row_count = item_count.div_ceil(cols);
        let col_gap = self.column_gap;
        let row_gap = self.row_gap;
        let render_item = self.render_item;

        let list_id = ElementId::Name(SharedString::from(format!("{}-grid", self.id)));
        let mut list = uniform_list(list_id, row_count, move |row_range, win, app| {
            row_range
                .map(|row_idx| {
                    let mut row = div().flex().flex_row().w_full().gap(col_gap).pb(row_gap);
                    for col_idx in 0..cols {
                        let item_idx = row_idx * cols + col_idx;
                        let cell = if item_idx < item_count {
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(render_item(item_idx, win, app))
                        } else {
                            div().flex_1().min_w_0()
                        };
                        row = row.child(cell);
                    }
                    row.into_any_element()
                })
                .collect()
        })
        .flex_1()
        .size_full();

        if self.paint_gutter > px(0.) {
            list = list.w_auto().m(-self.paint_gutter).p(self.paint_gutter);
        }

        let base_scroll = self
            .scroll_handle
            .as_ref()
            .map(|h| h.0.borrow().base_handle.clone());
        if let Some(handle) = self.scroll_handle {
            list = list.track_scroll(&handle);
        }

        let mut container = div();
        *container.style() = self.style;
        if container.style().size.width.is_none() {
            container = container.w_full();
        }
        if container.style().size.height.is_none() {
            container = container.h_full();
        }
        container = container.relative().flex().flex_col().min_h_0().child(list);

        if self.show_scrollbar {
            if let Some(sb_handle) = base_scroll {
                let sb_id = ElementId::Name(SharedString::from(format!("{}-sb", self.id)));
                container =
                    container.child(
                        div().absolute().top_0().bottom_0().right_0().child(
                            OverlayScrollbar::from_scroll_handle(sb_id, &sb_handle).near(true),
                        ),
                    );
            }
        }

        container
    }
}
