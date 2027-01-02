//! Upward VolumeDrawer, virtualized LibraryQueueDrawer, and drag-resizable PlayerHifiPanel.

use crate::metrics::{ShellCornerRadii, ShellRect, TITLEBAR_HEIGHT_PX};
use crate::player_bar::{CastDeckAction, CastDeckBridge, SVG_CAST_BROADCAST};
use crate::view_model::{
    HifiPanelTab, QueueDrawerState, QueueRowViewModel, ShellAction, ShellActions,
    ShellInteractionState, ShellViewModel,
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, FontWeight, Hsla, MouseButton, UniformListScrollHandle, div, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use twilight_theme::{ThemeIconSlot, ThemeMode};
use twilight_ui::{PlayingBarsIndicator, ThemeIcon, VirtualTable, ui_svg_icon};

#[derive(Clone)]
pub struct QueueRowsSource {
    pub read: Arc<
        dyn Fn(std::ops::Range<usize>, bool) -> Result<Vec<QueueRowViewModel>, String> + Send + Sync,
    >,
}

/// Volume drawer vertical track width (`width: 28px`).
pub const VOLUME_SLIDER_TRACK_WIDTH_PX: f32 = 28.0;
/// Volume drawer vertical track height (`height: 96px`).
pub const VOLUME_SLIDER_TRACK_HEIGHT_PX: f32 = 96.0;
/// Volume drawer fill bar thickness (`6px`).
pub const VOLUME_SLIDER_BAR_THICKNESS_PX: f32 = 6.0;
/// Volume drawer corner radius (`14px`).
pub const VOLUME_DRAWER_RADIUS_PX: f32 = 14.0;
/// Margin between volume drawer bottom and bar anchor (`margin-bottom: 10px`).
pub const VOLUME_DRAWER_MARGIN_BOTTOM_PX: f32 = 10.0;

/// Virtualized queue row constant height (`PLAYBACK_QUEUE_ROW_HEIGHT = 54`).
pub const PLAYBACK_QUEUE_ROW_HEIGHT_PX: f32 = 54.0;
/// Extra rows rendered before and after the visible viewport (`PLAYBACK_QUEUE_OVERSCAN = 6`).
pub const PLAYBACK_QUEUE_OVERSCAN: usize = 6;
/// Compressed virtual scroll height cap (`LIBRARY_QUEUE_MAX_SCROLL_HEIGHT = 16_000_000`).
pub const LIBRARY_QUEUE_MAX_SCROLL_HEIGHT_PX: f64 = 16_000_000.0;
/// Queue drawer maximum panel width (`min(480px, 100vw - 36px)`).
pub const QUEUE_DRAWER_MAX_WIDTH_PX: f32 = 480.0;
/// Queue drawer maximum panel height (`min(460px, 100vh - 132px)`).
pub const QUEUE_DRAWER_MAX_HEIGHT_PX: f32 = 460.0;
/// Queue drawer corner radius (`22px`).
pub const QUEUE_DRAWER_RADIUS_PX: f32 = 22.0;

/// HiFi sidebar default overlay width (`ref(440)` in `PlayerBar.vue`).
pub const HIFI_DEFAULT_WIDTH_PX: f32 = 440.0;
/// HiFi sidebar minimum drag width (`Math.max(320, ...)`).
pub const HIFI_MIN_WIDTH_PX: f32 = 320.0;
/// HiFi sidebar maximum drag width (`Math.min(800, ...)`).
pub const HIFI_MAX_WIDTH_PX: f32 = 800.0;
/// HiFi overlay top-left rounded corner (`border-radius: 24px 0 0 0`).
pub const HIFI_TOP_LEFT_RADIUS_PX: f32 = 24.0;

/// Computes normalized `[0.0, 1.0]` volume from a local vertical coordinate inside the `96px` slider track.
pub fn volume_from_vertical_pointer(local_y_from_top: f32) -> f32 {
    if !local_y_from_top.is_finite() {
        return 0.0;
    }
    ((1.0 - local_y_from_top / VOLUME_SLIDER_TRACK_HEIGHT_PX).clamp(0.0, 1.0) * 100.0).round() / 100.0
}

/// True when volume sits at unity `1.0` (`0 dB`).
pub fn is_volume_unity(volume: f32) -> bool {
    volume >= 0.999
}

/// Visible index window `(start..end)` computed by `getPlaybackQueueWindow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackQueueWindow {
    pub start: usize,
    pub end: usize,
}

/// Virtual scroll geometry matching `libraryQueueScrollGeometry` in `useLibraryQueueViewport.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LibraryQueueScrollGeometry {
    pub physical_height: f64,
    pub logical_height: f64,
    pub scale: f64,
    pub window: PlaybackQueueWindow,
    pub translate_y: f64,
}

/// Computes bounded virtualized range (`start..end`) for arbitrary queue scroll top and viewport height.
pub fn get_playback_queue_window(
    total: usize,
    scroll_top: f64,
    viewport_height: f64,
    row_height: f64,
    overscan: usize,
) -> PlaybackQueueWindow {
    if total == 0 {
        return PlaybackQueueWindow { start: 0, end: 0 };
    }
    let safe_row = row_height.max(1.0);
    let safe_top = scroll_top.max(0.0);
    let safe_vh = viewport_height.max(0.0);
    let raw_start = (safe_top / safe_row).floor() as usize;
    let start = raw_start.saturating_sub(overscan).min(total);
    let visible_count = (safe_vh / safe_row).ceil() as usize + overscan * 2;
    let end = start.saturating_add(visible_count).min(total);
    PlaybackQueueWindow { start, end }
}

/// Computes compressed scroll geometry scaling smoothly when `total * 54px` exceeds `16,000,000px`.
pub fn library_queue_scroll_geometry(
    total: usize,
    viewport_height: f64,
    scroll_top: f64,
) -> LibraryQueueScrollGeometry {
    let row_h = f64::from(PLAYBACK_QUEUE_ROW_HEIGHT_PX);
    let logical_height = total as f64 * row_h;
    let physical_height = logical_height.min(LIBRARY_QUEUE_MAX_SCROLL_HEIGHT_PX);
    let physical_range = (physical_height - viewport_height).max(0.0);
    let logical_range = (logical_height - viewport_height).max(0.0);
    let scale = if physical_range > 0.0 {
        logical_range / physical_range
    } else {
        1.0
    };
    let top = scroll_top.clamp(0.0, physical_range);
    let logical_top = top * scale;
    let window = get_playback_queue_window(
        total,
        logical_top,
        viewport_height,
        row_h,
        PLAYBACK_QUEUE_OVERSCAN,
    );
    let translate_y = top + (window.start as f64) * row_h - logical_top;
    LibraryQueueScrollGeometry {
        physical_height,
        logical_height,
        scale,
        window,
        translate_y,
    }
}

/// Computes centered scroll offset to bring `index` into view (`getPlaybackQueueScrollTopForIndex`).
pub fn playback_queue_scroll_top_for_index(
    index: usize,
    total: usize,
    viewport_height: f64,
) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let row_h = f64::from(PLAYBACK_QUEUE_ROW_HEIGHT_PX);
    let safe_idx = index.min(total - 1) as f64;
    let max_scroll = ((total as f64) * row_h - viewport_height.max(0.0)).max(0.0);
    let centered = safe_idx * row_h - (viewport_height - row_h) * 0.5;
    centered.clamp(0.0, max_scroll)
}

/// Computes clamped HiFi right overlay width on horizontal drag (`Math.min(800, Math.max(320, startWidth + delta))`).
pub fn clamp_hifi_panel_width(
    start_width_px: f32,
    drag_start_x: f32,
    drag_current_x: f32,
    viewport_width_px: f32,
) -> f32 {
    let delta = drag_start_x - drag_current_x;
    let raw = (start_width_px + delta).round();
    let clamped = raw.clamp(HIFI_MIN_WIDTH_PX, HIFI_MAX_WIDTH_PX);
    if viewport_width_px.is_finite() && viewport_width_px > 0.0 {
        clamped.min(viewport_width_px.max(HIFI_MIN_WIDTH_PX.min(viewport_width_px)))
    } else {
        clamped
    }
}

/// Computes exact bounds rectangle for `LibraryQueueDrawer` above the player bar.
pub fn resolve_queue_drawer_rect(
    viewport_width: f32,
    viewport_height: f32,
    player_bar_rect: ShellRect,
) -> ShellRect {
    let width = QUEUE_DRAWER_MAX_WIDTH_PX.min((viewport_width - 36.0).max(200.0));
    let top = TITLEBAR_HEIGHT_PX + 8.0;
    // The bar is painted over the drawer, so the drawer ends above all of it, spectrum included.
    let bottom = player_bar_rect.y - 12.0;
    let height = QUEUE_DRAWER_MAX_HEIGHT_PX
        .min(viewport_height - 132.0)
        .min(bottom - top)
        .max(160.0);
    let right_edge = player_bar_rect.right().min(viewport_width);
    let x = (right_edge - width).max(0.0);
    let y = (bottom - height).max(top);
    ShellRect::new(x, y, width, height)
}

/// Computes exact bounds rectangle for `PlayerHifiPanel`.
pub fn resolve_hifi_panel_rect(
    viewport_width: f32,
    viewport_height: f32,
    requested_width: f32,
) -> ShellRect {
    let width = requested_width
        .clamp(HIFI_MIN_WIDTH_PX, HIFI_MAX_WIDTH_PX)
        .min(viewport_width.max(1.0));
    let x = (viewport_width - width).max(0.0);
    let height = (viewport_height - TITLEBAR_HEIGHT_PX).max(0.0);
    ShellRect::new(x, TITLEBAR_HEIGHT_PX, width, height)
}

fn drawer_palette(model: &ShellViewModel) -> (Hsla, Hsla, Hsla, Hsla, Hsla, Hsla) {
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive;
    let bg: Hsla = if dark {
        rgba(0x111318fc).into()
    } else {
        rgba(0xfffffffd).into()
    };
    let border: Hsla = if dark {
        rgba(0xffffff18).into()
    } else {
        rgb(0xe2e8f0).into()
    };
    let ink: Hsla = if dark {
        rgb(0xf1f5f9).into()
    } else {
        rgb(0x111827).into()
    };
    let muted: Hsla = if dark {
        rgb(0x94a3b8).into()
    } else {
        rgb(0x64748b).into()
    };
    let accent: Hsla = if dark {
        rgb(0x60a5fa).into()
    } else {
        rgb(0x2563eb).into()
    };
    let soft: Hsla = if dark {
        rgba(0xffffff10).into()
    } else {
        rgba(0x0f172a0a).into()
    };
    (bg, border, ink, muted, accent, soft)
}

/// Renders the upward `VolumeDrawer` (`28x96px` vertical slider track + conditional Unity button + numeric value).
pub fn render_volume_drawer(model: &ShellViewModel, actions: &ShellActions) -> AnyElement {
    render_volume_drawer_interactive(model, actions, &ShellInteractionState::default())
}

/// Renders the upward `VolumeDrawer` wired to persistent drag/track-bounds interaction state.
pub fn render_volume_drawer_interactive(
    model: &ShellViewModel,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> AnyElement {
    crate::volume_dial::drawer(model, actions, interaction)
}

#[path = "queue_cache.rs"]
mod queue_cache;
#[path = "queue_row.rs"]
mod queue_row;
use queue_cache::QueueCache;
use queue_row::{QueueRows, render_queue_row};

#[derive(Clone)]
struct QueueControls {
    actions: ShellActions,
    cache: Option<gpui::Entity<QueueCache>>,
}

fn queue_pill_button(
    id: &'static str,
    label: &'static str,
    border: Hsla,
    ink: Hsla,
    soft: Hsla,
    disabled: bool,
    action: ShellAction,
    controls: QueueControls,
) -> AnyElement {
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(id.to_string(), bounds, cx)
        })
        .id(id)
        .role(gpui::Role::Button).focusable().tab_stop(!disabled)
        .focus_visible(move |s| s.border_color(ink))
        .h(px(28.0)).flex().items_center()
        .px(px(10.0))
        .py(px(4.0))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(soft.opacity(0.6))
        .hover(move |s| s.bg(soft))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink)
        .when(disabled,|d|d.opacity(0.42).cursor_not_allowed())
        .when(!disabled,|d|d.cursor_pointer())
        .on_click(move |_ev, _w, cx| {
            cx.stop_propagation();
            if disabled {
                return;
            }
            if matches!(action, ShellAction::QueueRefresh)
                && let Some(cache) = &controls.cache
            {
                cache.update(cx, |cache, cx| {
                    cache.invalidate();
                    cx.notify();
                });
            }
            controls.actions.dispatch(&action);
        })
        .child(label)
        .into_any_element()
}

/// Renders the virtualized `LibraryQueueDrawer` card.
pub fn render_library_queue_drawer(
    model: &ShellViewModel,
    bounds: ShellRect,
    actions: &ShellActions,
) -> AnyElement {
    render_library_queue_drawer_with_source(
        model,
        bounds,
        actions,
        None,
        UniformListScrollHandle::new(),
    )
}

pub fn render_library_queue_drawer_with_source(
    model: &ShellViewModel,
    bounds: ShellRect,
    actions: &ShellActions,
    source: Option<QueueRowsSource>,
    scroll: UniformListScrollHandle,
) -> AnyElement {
    render_library_queue_drawer_themed(model,bounds,actions,source,scroll,None,None)
}

pub(crate) fn render_library_queue_drawer_themed(
    model: &ShellViewModel,
    bounds: ShellRect,
    actions: &ShellActions,
    source: Option<QueueRowsSource>,
    scroll: UniformListScrollHandle,
    theme: Option<&twilight_ui::ActiveThemeState>,
    dismiss_outside: Option<Box<dyn Fn(&gpui::MouseDownEvent,&mut gpui::Window,&mut gpui::App)>>,
) -> AnyElement {
    let (bg, border, ink, muted, accent, soft) = theme
        .filter(|_| !model.window.immersive)
        .map(|t| (t.tokens.color("material.glass"), t.palette.card_border,
            t.tokens.color("color.neutral.900"),t.tokens.color("color.neutral.500"),
            t.palette.primary,t.palette.hover_bg))
        .unwrap_or_else(|| drawer_palette(model));
    let glass = !model.window.immersive && theme.map_or(model.liquid_glass_chrome,
        twilight_ui::ActiveThemeState::floating_controls_glass);
    let (accent, muted) = if glass {
        let mut accent = accent;
        accent.l = if ink.l > 0.5 { accent.l.max(0.78) } else { accent.l.min(0.36) };
        (accent, ink.opacity(0.78))
    } else {
        (accent, muted)
    };
    let bars = PlayingBarsIndicator::new(!model.playback.is_playing)
        .motion(model.bar_motion_ms > 120, model.system_reduced_motion);
    let bars = if let Some(t) = theme {
        if model.window.immersive {
            bars.gradient(gpui::white(), t.tokens.color("color.primary.300"))
        } else {
            bars.gradient(t.tokens.color("color.primary.400"), t.tokens.color("color.primary.500"))
        }
    } else { bars.color(accent) };
    let q = &model.queue;
    // The source-backed drawer never needs the (potentially large) preview rows.
    let rows = if source.is_none() {
        let height = f64::from((bounds.height - 76.0).max(120.0));
        let top = q
            .current_index
            .map(|idx| playback_queue_scroll_top_for_index(idx, q.total, height))
            .unwrap_or(0.0);
        let range = library_queue_scroll_geometry(q.total, height, top).window;
        q.rows
            .iter()
            .filter(|r| r.index >= range.start && r.index < range.end)
            .take(32)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    QueuePanel {
        glass,
        queue: QueueDrawerState {
            queue_id: q.queue_id.clone(),
            revision: q.revision,
            total: q.total,
            current_index: q.current_index,
            selected_entry_id: q.selected_entry_id.clone(),
            busy: q.busy,
            error: q.error.clone(),
            rows,
            ..Default::default()
        },
        locale: model.locale,
        bounds,
        colors: [bg, border, ink, muted, accent, soft],
        bars,
        source,
        scroll,
        actions: actions.clone(),
        dismiss_outside,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct QueuePanel {
    glass: bool,
    queue: QueueDrawerState,
    locale: twilight_core::AppLocale,
    bounds: ShellRect,
    colors: [Hsla; 6],
    bars: PlayingBarsIndicator,
    source: Option<QueueRowsSource>,
    scroll: UniformListScrollHandle,
    actions: ShellActions,
    dismiss_outside: Option<Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut App)>>,
}

impl RenderOnce for QueuePanel {
    fn render(self, window: &mut gpui::Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state("queue-list-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(false)
            })
            .read(cx)
            .clone();
        let cache = self.source.as_ref().map(|source| {
            let cache = window.use_keyed_state("queue-pages", cx, |_, _| {
                QueueCache::new(&self.queue, source)
            });
            let focused = focus.contains_focused(window, cx);
            cache.update(cx, |cache, _| cache.bind(&self.queue, source, focused));
            cache
        });
        queue_panel(self, cache, focus)
    }
}

fn queue_panel(
    drawer: QueuePanel,
    cache: Option<gpui::Entity<QueueCache>>,
    focus: gpui::FocusHandle,
) -> AnyElement {
    let QueuePanel {
        glass,
        queue: mut q,
        locale,
        bounds,
        colors: [bg, border, ink, muted, accent, soft],
        bars,
        scroll,
        actions,
        dismiss_outside,
        ..
    } = drawer;
    let controls = QueueControls {
        actions: actions.clone(),
        cache: cache.clone(),
    };
    let is_en = locale == twilight_core::AppLocale::EnUs;
    let subtitle_text = q
        .current_index
        .map(|idx| {
            if is_en {
                format!("Playing track #{}", idx + 1)
            } else {
                format!("正在播放第 {} 首", idx + 1)
            }
        })
        .unwrap_or_else(|| {
            if q.busy {
                if is_en {
                    "Preparing queue…"
                } else {
                    "正在准备队列…"
                }
            } else if is_en {
                "Play songs from your library to start a queue"
            } else {
                "从曲库播放歌曲，开始新的队列"
            }
            .to_string()
        });

    let mut panel = div()
        .on_children_prepainted(|b,_,cx|twilight_ui::audit::record("queue-drawer-panel".into(),b,cx))
        .id("library-queue-drawer")
        .when_some(dismiss_outside, |d,listener| d.on_mouse_down_out(listener))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_ev, _w, cx| {
            cx.stop_propagation();
        })
        .flex()
        .flex_col()
        .relative()
        .w(px(bounds.width))
        .max_h(px(bounds.height))
        .rounded(px(QUEUE_DRAWER_RADIUS_PX))
        .when(!glass, |d| d.bg(bg))
        .border_1()
        .border_color(if glass { Hsla::transparent_black() } else { border })
        .shadow_xl()
        .overflow_hidden()
        .when(glass, |d| {
            let mut tint = bg;
            tint.a = 0.42;
            d.child(twilight_ui::LiquidGlassBox::reading_panel("queue-lens", px(QUEUE_DRAWER_RADIUS_PX))
                .box_shadows(Vec::new()).absolute().inset_0().size_full()
                .child(div().absolute().inset_0().rounded(px(QUEUE_DRAWER_RADIUS_PX)).bg(tint)))
        })
        .when(!glass, |d| d.child(twilight_ui::BackdropBlur::new("queue-backdrop-blur", px(26.))
            .rounded_filter(px(QUEUE_DRAWER_RADIUS_PX), 1.7)));

    panel = panel.child(
        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(14.0))
            .px(px(20.0))
            .pt(px(18.0))
            .pb(px(13.0))
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .line_height(px(21.25))
                                    .font_weight(FontWeight::EXTRA_BOLD)
                                    .text_color(ink)
                                    .child(if is_en { "Queue" } else { "播放列表" }),
                            )
                            .child(
                                div()
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(accent.opacity(0.11))
                                    .border_1()
                                    .border_color(accent.opacity(0.24))
                                    .text_size(px(11.0))
                                    .line_height(px(18.15))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(accent)
                                    .child(if is_en {
                                        format!("{} tracks", q.total)
                                    } else {
                                        format!("{} 首", q.total)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(19.8))
                            .text_color(muted)
                            .child(subtitle_text),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(8.0))
                    .child(queue_pill_button(
                        "q-save-btn",
                        if is_en { "Save Playlist" } else { "存为歌单" },
                        border,
                        ink,
                        soft,
                        q.total==0,
                        ShellAction::QueueSavePlaylist,
                        controls.clone(),
                    ))
                    .child(queue_pill_button(
                        "q-sessions-btn",
                        if is_en { "Sessions" } else { "会话" },
                        border,
                        ink,
                        soft,
                        false,
                        ShellAction::QueueOpenSessions,
                        controls.clone(),
                    ))
                    .child(queue_pill_button(
                        "q-refresh-btn",
                        if is_en { "Refresh" } else { "刷新" },
                        border,
                        ink,
                        soft,
                        q.busy,
                        ShellAction::QueueRefresh,
                        controls.clone(),
                    ))
                    .child(queue_pill_button(
                        "q-locate-btn",
                        if is_en { "Locate" } else { "定位" },
                        border,
                        ink,
                        soft,
                        q.selected_entry_id.is_none(),
                        ShellAction::QueueLocateCurrent,
                        controls.clone(),
                    ))
                    .child(queue_pill_button(
                        "q-clear-btn",
                        if is_en { "Clear" } else { "清空" },
                        border,
                        ink,
                        soft,
                        q.busy||q.total==0,
                        ShellAction::QueueClear,
                        controls.clone(),
                    )),
            ),
    );

    let mut list_box = div()
        .flex()
        .flex_col()
        .min_h_0()
        .when(q.total>0,|d|d.h(px((q.total as f32*PLAYBACK_QUEUE_ROW_HEIGHT_PX+20.).min(bounds.height))).flex_shrink_1())
        .px(px(10.0))
        .pr(px(if q.total as f32 * PLAYBACK_QUEUE_ROW_HEIGHT_PX > bounds.height - 100. {20.} else {10.}))
        .pt(px(8.0))
        .pb(px(12.0))
        .gap(px(2.0))
        .overflow_hidden();

    if let Some(err) = &q.error {
        panel = panel.child(div().flex().items_center().justify_between().gap(px(8.)).px(px(20.)).py(px(8.))
            .text_size(px(14.)).text_color(rgb(0xdc2626)).child(err.clone())
            .child(queue_pill_button("q-retry-btn",if is_en { "Retry" } else { "重试" },border,ink,soft,q.busy,ShellAction::QueueRefresh,controls)));
    }
    if q.total==0 && !q.busy && q.error.is_none() {
        list_box = list_box.child(div().flex().flex_col().items_center().gap(px(4.)).px(px(24.)).pt(px(34.)).pb(px(40.))
            .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).text_color(ink).child(if is_en { "Queue is empty" } else { "队列还是空的" }))
            .child(div().text_size(px(12.)).text_color(muted).child(if is_en { "Play any song to line it up here" } else { "播放任意歌曲后，会在这里排队等候" })));
    } else if let Some(cache) = cache {
        let rows = QueueRows {
            cache,
            queue: q,
            locale,
            bars,
            colors: [ink, muted, accent, soft],
            actions,
        };
        list_box = list_box
            .track_focus(&focus)
            .tab_stop(false)
            .child(rows.table(scroll));
    } else if q.rows.is_empty() {
        list_box = list_box.child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(muted)
                .child(if is_en { "Queue is empty" } else { "当前播放列表为空" }),
        );
    } else {
        for row in std::mem::take(&mut q.rows) {
            let is_current = q.current_index == Some(row.index)
                || q.selected_entry_id.as_deref() == Some(row.queue_entry_id.as_str());
            list_box = list_box.child(render_queue_row(
                locale,
                Arc::new(row),
                is_current,
                bars.clone(),
                ink,
                muted,
                accent,
                soft,
                &actions,
                &q,
                false,
            ));
        }
    }

    panel.child(list_box).into_any_element()
}

/// Renders the right-hand drag-resizable `PlayerHifiPanel` (`440px` default, `320..=800px` bounds).
pub fn render_hifi_panel(
    model: &ShellViewModel,
    bounds: ShellRect,
    actions: &ShellActions,
) -> AnyElement {
    render_hifi_panel_interactive(model, bounds, actions, &ShellInteractionState::default())
}

/// Renders `PlayerHifiPanel` wired with persistent left-edge drag handle state,
/// matching `ref_screenshots/08_hifi_drawer.png` pixel-for-pixel.
pub fn render_hifi_panel_interactive(
    model: &ShellViewModel,
    bounds: ShellRect,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> AnyElement {
    render_hifi_with_lyrics(model,bounds,actions,interaction,None,None)
}
/// Ink accent shared by the HiFi instruments and the live lyric editor.
pub fn hifi_tone(model:&ShellViewModel)->(bool,Hsla){
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive;
    let h = &model.hifi;
    let base = if h.use_cover_theme {
        h.cover_color.unwrap_or(0x1a73e8)
    } else {
        0x7c4dff
    };
    let mut accent: Hsla = rgb(base).into();
    accent.s = (accent.s * 0.56 + 0.18).clamp(0.32, 0.64);
    accent.l = (accent.l * 0.42 + 0.25).clamp(0.34, 0.52);
    if dark {
        accent = accent.blend(Hsla::white().opacity(0.18));
    }
    (dark,accent)
}
pub(crate) fn render_hifi_with_lyrics(model:&ShellViewModel,bounds:ShellRect,actions:&ShellActions,interaction:&ShellInteractionState,lyrics:Option<gpui::AnyView>,output_extras:Option<gpui::AnyView>)->AnyElement {
    let (_bg, border, ink, muted, _, soft) = drawer_palette(model);
    let (dark,accent)=hifi_tone(model);
    let h=&model.hifi;
    let strong = accent.blend(if dark {
        Hsla::white().opacity(0.16)
    } else {
        Hsla::from(rgb(0x312e81)).opacity(0.32)
    });
    let pb = &model.playback;

    let mut panel = div()
        .id("player-hifi-panel")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_ev, _w, cx| {
            cx.stop_propagation();
        })
        .relative()
        .flex()
        .flex_col()
        .w(px(bounds.width))
        .h(px(bounds.height))
        .border_l_1()
        .border_t_1()
        .border_color(border)
        .overflow_hidden().child(twilight_ui::BackdropBlur::new("hifi-console-blur",px(32.)).rounded_filter(px(0.),1.6)).child(gpui::img(crate::hifi_surface::surface(model.window.immersive,dark)).absolute().inset_0().size_full().rounded_tl(px(HIFI_TOP_LEFT_RADIUS_PX)).object_fit(gpui::ObjectFit::Fill));

    panel.style().corner_radii = ShellCornerRadii {
        top_left: HIFI_TOP_LEFT_RADIUS_PX,
        top_right: 0.0,
        bottom_right: 0.0,
        bottom_left: 0.0,
    }
    .to_gpui_refinement();

    // Left-edge drag resize handle (`6px` hit zone).
    let drag_slot = interaction.hifi_resize_drag.clone();
    let start_w = bounds.width;
    panel = panel.child(
        div()
            .id("hifi-resize-handle")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(px(6.0))
            .cursor_ew_resize()
            .hover(move |s| s.bg(accent.opacity(0.35)))
            .on_mouse_down(MouseButton::Left, move |ev, _w, cx| {
                cx.stop_propagation();
                *drag_slot.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((ev.position.x.as_f32(), start_w));
            }),
    );

    // 1. Top Hero Card (`NOW DECODING` + large kHz readout + codec/bitrate stack).
    let khz = (h.sample_rate_hz as f64) / 1000.0;
    let tier_color = match h.source_tier.as_str() {
        "DSD" | "HI-RES" | "LOSSLESS" => rgb(0x34d399).into(),
        "HIGH" => rgb(0xf59e0b).into(),
        _ => muted,
    };
    let track_caption = if pb.track_id.is_none() {
        "NO SIGNAL".into()
    } else if pb.artist.is_empty() {
        pb.title.clone()
    } else {
        format!("{} — {}", pb.title, pb.artist)
    };
    let hero_card = div()
        .mx(px(14.0))
        .mt(px(12.0))
        .mb(px(6.0))
        .px(px(16.))
        .pt(px(14.))
        .pb(px(16.))
        .rounded(px(18.))
        .bg(gpui::linear_gradient(
            160.,
            gpui::linear_color_stop(accent.opacity(if dark { 0.16 } else { 0.11 }), 0.),
            gpui::linear_color_stop(accent.opacity(0.03), 1.),
        ))
        .border_1()
        .border_color(accent.opacity(0.28))
        .flex()
        .flex_col()
        .font_family("Twilight Deck Mono")
        .line_height(px(17.))
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(9.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent.opacity(0.75))
                        .child(crate::hifi_tools::tracked("NOW DECODING", 2.7)),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(10.))
                        .text_color(muted)
                        .child(track_caption),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_end()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .gap(px(5.0))
                        .child(
                            div()
                                .text_size(px(52.0))
                                .line_height(px(52.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(strong)
                                .child(if h.sample_rate_hz >= 1000 {
                                    format!("{khz:.1}")
                                } else {
                                    "--.-".into()
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child("kHz"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(5.0))
                        .child(
                            div()
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(7.0))
                                .bg(accent.opacity(0.16))
                                .border_1()
                                .border_color(accent.opacity(0.32))
                                .text_size(px(12.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(accent)
                                .child(crate::hifi_tools::tracked(&h.codec, 2.64)),
                        )
                        .child(
                            div()
                                .text_size(px(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tier_color)
                                .child(h.source_tier.clone()),
                        )
                        .child(div().text_size(px(11.0)).text_color(muted).child(format!(
                            "{} · {}",
                            if h.bit_depth > 0 {
                                format!("{} bit", h.bit_depth)
                            } else {
                                "—".into()
                            },
                            if h.bitrate_kbps > 0 {
                                format!("{} kbps", h.bitrate_kbps)
                            } else {
                                "—".into()
                            }
                        )))
                        .child(
                            div()
                                .text_size(px(9.5))
                                .text_color(muted.opacity(0.8))
                                .child(h.source_label.clone()),
                        ),
                ),
        );

    // 2. Left 56px vertical icon tab rail (`链路`, `输出`, `DSP`, `工具`, `Aa 歌词`, bottom `设置`).
    let locale = model.locale;
    let is_en = locale == twilight_core::AppLocale::EnUs;
    let rail_tabs = [
        (
            "hifi-tab-path",
            HifiPanelTab::SignalPath,
            '\u{e802}',
            if is_en { "Path" } else { "链路" },
        ),
        (
            "hifi-tab-output",
            HifiPanelTab::Output,
            '\u{ea08}',
            if is_en { "Output" } else { "输出" },
        ),
        ("hifi-tab-dsp", HifiPanelTab::Dsp, '\u{e434}', "DSP"),
        (
            "hifi-tab-tools",
            HifiPanelTab::Tools,
            '\u{eca0}',
            if is_en { "Tools" } else { "工具" },
        ),
        (
            "hifi-tab-lyrics",
            HifiPanelTab::Lyrics,
            '\u{e6ee}',
            if is_en { "Lyrics" } else { "歌词" },
        ),
    ];

    let mut rail_col = div()
        .w(px(62.0))
        .flex_shrink_0()
        .h_full()
        .border_r_1()
        .border_color(border)
        .py(px(8.0))
        .px(px(6.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.0));

    for (id, tab, glyph, label) in rail_tabs {
        let active = h.active_tab == tab;
        let act = actions.clone();
        let icon_el = div()
            .text_size(px(17.))
            .line_height(px(17.))
            .font_family("Phosphor")
            .text_color(if active { accent } else { muted })
            .child(glyph.to_string());
        rail_col = rail_col.child(
            div()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(id.into(), b, cx)
                })
                .id(id)
                .role(gpui::Role::Tab).aria_label(label.to_string()).aria_selected(active)
                .focusable().tab_stop(true)
                .w(px(48.0))
                .pt(px(10.))
                .pb(px(8.))
                .rounded(px(13.0))
                .border_1()
                .border_color(if active {
                    accent.opacity(0.35)
                } else {
                    rgba(0x00000000).into()
                })
                .bg(if active {
                    accent.opacity(0.15)
                } else {
                    rgba(0x00000000).into()
                })
                .hover(move |s| if active { s } else { s.bg(soft) })
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    act.dispatch(&ShellAction::SelectHifiTab(tab));
                })
                .child(icon_el)
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(15.))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { accent } else { muted })
                        .child(label),
                ),
        );
    }

    let act_settings = actions.clone();
    rail_col = rail_col.child(div().flex_1()).child(
        div()
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("hifi-rail-settings".into(), b, cx)
            })
            .id("hifi-rail-settings")
            .w(px(44.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .hover(move |s| s.bg(soft))
            .cursor_pointer()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                cx.stop_propagation();
                act_settings.dispatch(&ShellAction::OpenPlaybackSettings);
            })
            .child(
                ThemeIcon::new(ThemeIconSlot::NavigationSettings)
                    .size(px(16.0))
                    .color(muted),
            )
            .child(div().text_size(px(10.5)).text_color(muted).child(if is_en { "Settings" } else { "设置" })),
    );

    // 3. Right Content Area (Signal Path + Telemetry or active tab details).
    let tab_body:AnyElement=match h.active_tab{
        HifiPanelTab::SignalPath=>crate::hifi_signal::Console{locale,state:h,actions,dark,ink,muted,accent,border,volume:pb.volume,playing_track:pb.track_id.is_some()}.render(),
        HifiPanelTab::Output => crate::hifi_output::Panel{locale,extra:output_extras,h:h.clone(),actions:actions.clone(),dark,ink,muted,accent,border}.into_any_element(),
        HifiPanelTab::Dsp => crate::hifi_dsp::Panel{locale,h:h.clone(),actions:actions.clone(),dark,ink,muted,accent,border}.into_any_element(),
        HifiPanelTab::Tools => crate::hifi_tools::ToolsPanel {
            locale, state: h.clone(), actions: actions.clone(), dark, ink, muted, accent, border,
        }.into_any_element(),
        HifiPanelTab::Lyrics=>lyrics.map(IntoElement::into_any_element).unwrap_or_else(||div().text_color(muted).child(if is_en { "No track playing" } else { "当前没有播放歌曲" }).into_any_element()),
    };

    // Source HiFiSidebar: the shared extension card follows the active tab (including Lyrics).
    let extensions = (!model.player_extension_buttons.is_empty()).then(|| {
        let mut card=div().w_full().mt(px(10.)).p(px(12.)).rounded(px(14.)).bg(soft)
            .border_1().border_color(border).flex().flex_col().gap(px(6.))
            .child(div().flex().justify_between().items_center()
                .child(div().flex().items_center().gap(px(8.)).font_family("Twilight Deck Mono")
                    .text_size(px(10.)).text_color(muted)
                    .child(div().text_color(accent).child("EX")).child("EXTENSIONS"))
                .child(div().text_size(px(10.)).text_color(muted).child(if is_en { "Plugins" } else { "插件" })));
        for item in &model.player_extension_buttons {
            let id=item.contribution_id.clone();
            let plugin_id=item.plugin_id.clone();
            let send=actions.clone();
            let audit_id=format!("player-extension-{plugin_id}-{id}");
            card=card.child(div().on_children_prepainted(move |bounds,_,cx|twilight_ui::audit::record(audit_id.clone(),bounds.to_vec(),cx))
                .id(gpui::SharedString::from(format!("player-extension-{plugin_id}-{id}")))
                .w_full().px(px(12.)).py(px(10.)).rounded(px(12.)).border_1().border_color(border)
                .bg(muted.opacity(0.045)).hover(move|style|style.border_color(accent)).cursor_pointer()
                .flex().flex_col().gap(px(2.)).on_click(move|_,_,_|send.dispatch(&ShellAction::RunPlayerExtension{
                    plugin_id:plugin_id.clone(),contribution_id:id.clone()}))
                .child(div().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(ink).child(item.title.clone()))
                .child(div().text_size(px(10.5)).text_color(muted).child(item.description.clone())));
        }
        card
    });
    let right_scroll = div()
        .id("hifi-right-scroll")
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .overflow_y_scroll()
        .px(px(14.0))
        .pt(px(6.))
        .pb(px(18.))
        .mr(px(10.))
        .child(crate::drawer_motion::ConsoleSections{tab:h.active_tab,body:tab_body,policy_ms:model.bar_motion_ms}).children(extensions);

    panel
        .child(hero_card)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h(px(0.0))
                .on_children_prepainted(|b,_,cx|{if let Some(rect)=b.get(1){twilight_ui::audit::record("hifi-contents".into(),vec![*rect],cx);}})
                .child(rail_col)
                .child(right_scroll),
        )
        .into_any_element()
}

pub(super) fn render_cast_deck_card(
    locale: twilight_core::AppLocale,
    bridge: &CastDeckBridge,
    dark: bool,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    border: Hsla,
) -> AnyElement {
    let is_en = locale == twilight_core::AppLocale::EnUs;
    let tracked = |text: &str, gap: f32| {
        div()
            .flex()
            .items_baseline()
            .gap(px(gap))
            .children(text.chars().map(|c| {
                div().child(if c == ' ' {
                    "\u{a0}".into()
                } else {
                    c.to_string()
                })
            }))
    };

    let well_bg: Hsla = if dark {
        rgba(0xffffff0a).into()
    } else {
        rgba(0x0f172a08).into()
    };
    let hover_bg: Hsla = if dark {
        rgba(0xffffff18).into()
    } else {
        rgba(0x0f172a12).into()
    };

    let mut card = div()
        .id("hifi-cast-dlna-card")
        .w_full()
        .p(px(13.))
        .rounded(px(16.))
        .border_1()
        .border_color(border)
        .bg(if dark {
            rgba(0xffffff0d)
        } else {
            rgba(0xffffffd9)
        })
        .flex()
        .flex_col()
        .gap(px(10.))
        .text_size(px(12.))
        .line_height(px(18.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .font_family("Twilight Deck Mono")
                        .child(div().text_size(px(9.5)).text_color(accent).child("04"))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .text_size(px(11.))
                                .child(tracked("CAST / DLNA", 1.98)),
                        ),
                )
                .child(div().text_color(muted).text_size(px(10.5)).child(if is_en { "Cast to Device" } else { "投送到设备" })),
        );

    let target_label = bridge
        .target_name
        .clone()
        .unwrap_or_else(|| if is_en { "Not casting" } else { "未投送" }.to_string());
    let has_target = bridge.target_name.is_some();
    let busy = bridge.busy;
    let can_cast = bridge.can_cast;

    let refresh_bridge = bridge.clone();
    let mut refresh_btn = div()
        .id("hifi-cast-refresh")
        .px(px(14.))
        .h(px(34.))
        .flex().items_center().justify_center()
        .rounded(px(10.))
        .border_1()
        .border_color(border)
        .bg(well_bg)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .child(if busy {
            if is_en { "Searching…" } else { "搜索中…" }
        } else if is_en {
            "Refresh"
        } else {
            "刷新"
        });
    if busy {
        refresh_btn = refresh_btn.opacity(0.55);
    } else {
        refresh_btn = refresh_btn
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                refresh_bridge.dispatch(CastDeckAction::Refresh, cx);
            });
    }

    let mut actions_row = div().flex().items_center().gap(px(6.)).child(refresh_btn);
    if has_target {
        let stop_bridge = bridge.clone();
        let mut stop_btn = div()
            .on_children_prepainted(|b,_,cx|twilight_ui::audit::record("hifi-cast-stop".into(),b,cx))
            .id("hifi-cast-stop")
            .px(px(14.))
            .h(px(34.))
            .flex().items_center().justify_center()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .child(if is_en { "Stop" } else { "停止" });
        if busy {
            stop_btn = stop_btn.opacity(0.55);
        } else {
            stop_btn = stop_btn
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    stop_bridge.dispatch(CastDeckAction::Stop, cx);
                });
        }
        actions_row = actions_row.child(stop_btn);
    }

    card = card.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(target_label),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(muted)
                            .child(if can_cast {
                                if is_en { "Current track can be cast" } else { "当前曲目可投送" }
                            } else if is_en {
                                "Current track cannot be cast"
                            } else {
                                "当前曲目不可投送"
                            }),
                    ),
            )
            .child(actions_row),
    );

    if busy {
        card = card.child(
            div()
                .text_size(px(11.))
                .line_height(px(17.))
                .text_color(muted)
                .child(if is_en { "Searching for devices…" } else { "正在搜索设备…" }),
        );
    } else if bridge.devices.is_empty() {
        card = card.child(
            div()
                .text_size(px(11.))
                .line_height(px(17.))
                .text_color(muted)
                .child(if is_en {
                    "No cast devices found (DLNA / Chromecast). Make sure the device is online and remote control is enabled."
                } else {
                    "未发现投送设备（DLNA / Chromecast）。请确认设备在线且本机已开启远程控制服务。"
                }),
        );
    } else {
        let mut list = div().flex().flex_col().gap(px(6.));
        for (idx, dev) in bridge.devices.iter().enumerate() {
            let usn = dev.usn.clone();
            let dev_bridge = bridge.clone();
            let meta = dev.meta_label().to_string();
            let disabled = busy || !can_cast;
            let mut row = div()
                .on_children_prepainted(move|b,_,cx|twilight_ui::audit::record(format!("hifi-cast-device-{idx}"),b,cx))
                .id(("hifi-cast-dev", idx))
                .w_full()
                .px(px(12.))
                .py(px(10.))
                .rounded(px(12.))
                .border_1()
                .border_color(border)
                .bg(well_bg)
                .flex()
                .items_center()
                .gap(px(10.))
                .child(ui_svg_icon(
                    SVG_CAST_BROADCAST,
                    px(15.),
                    muted,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(dev.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_family("Twilight Deck Mono")
                        .text_color(muted)
                        .child(meta),
                );
            if disabled {
                row = row.opacity(0.55);
            } else {
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.border_color(accent.opacity(0.55)).bg(accent.opacity(0.12)))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        dev_bridge.dispatch(CastDeckAction::CastTo(usn.clone()), cx);
                    });
            }
            list = list.child(row);
        }
        card = card.child(list);
    }

    if let Some(ref err) = bridge.error {
        let summary=err.trim_start_matches("bridge error: ").trim_start_matches("protocol error: ");
        let note=if let Some(s)=summary.strip_prefix("DLNA SOAP HTTP ") && let Some((status,reason))=s.split_once(": "){
            format!("DLNA SOAP failed ({}): {}",status.split_whitespace().next().unwrap_or(status),reason)
        }else{summary.to_owned()};
        card=card.child(div().text_size(px(11.)).line_height(px(17.)).text_color(rgb(if dark{0xfbbf24}else{0xd97706})).child(note));
    }

    card.into_any_element()
}
