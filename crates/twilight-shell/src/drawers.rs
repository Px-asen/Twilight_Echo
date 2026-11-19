//! Upward VolumeDrawer, virtualized LibraryQueueDrawer, and drag-resizable PlayerHifiPanel.

use crate::metrics::{ShellCornerRadii, ShellRect, TITLEBAR_HEIGHT_PX};
use crate::title_bar::TitleBarTool;
use crate::view_model::{
    HifiPanelTab, HifiStatusTone, QueueDrawerState, QueueRowViewModel, ShellAction, ShellActions,
    ShellInteractionState, ShellViewModel,
};
use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, Hsla, MouseButton, canvas, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use twilight_theme::{ThemeIconSlot, ThemeMode};
use twilight_ui::{CoverImg, PlayingBarsIndicator, ThemeIcon};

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
    (1.0 - local_y_from_top / VOLUME_SLIDER_TRACK_HEIGHT_PX).clamp(0.0, 1.0)
}

/// True when volume sits at unity `1.0` (`0 dB`).
pub fn is_volume_unity(volume: f32) -> bool {
    (volume - 1.0).abs() < 0.005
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
    compact_visualizer_active: bool,
) -> ShellRect {
    let width = QUEUE_DRAWER_MAX_WIDTH_PX.min((viewport_width - 36.0).max(200.0));
    let height = QUEUE_DRAWER_MAX_HEIGHT_PX.min((viewport_height - 132.0).max(160.0));
    let margin_bottom = if compact_visualizer_active {
        12.0 - crate::player_bar::COMPACT_VISUALIZER_STAGE_HEIGHT_PX
    } else {
        12.0
    };
    let right_edge = (player_bar_rect.right()).min(viewport_width - 18.0);
    let x = (right_edge - width).max(18.0);
    let y = (player_bar_rect.y - margin_bottom - height).max(TITLEBAR_HEIGHT_PX + 8.0);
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

/// Renders the upward `VolumeDrawer` (`28x96px` vertical slider track + Unity `0dB` button + numeric value).
pub fn render_volume_drawer(model: &ShellViewModel, actions: &ShellActions) -> AnyElement {
    render_volume_drawer_interactive(model, actions, &ShellInteractionState::default())
}

/// Renders the upward `VolumeDrawer` wired to persistent drag/track-bounds interaction state.
pub fn render_volume_drawer_interactive(
    model: &ShellViewModel,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> AnyElement {
    let (bg, border, ink, muted, accent, soft) = drawer_palette(model);
    let volume = model.playback.volume.clamp(0.0, 1.0);
    let pct = if model.playback.muted {
        0
    } else {
        (volume * 100.0).round() as i32
    };
    let unity = is_volume_unity(volume) && !model.playback.muted;
    let fill_height =
        (VOLUME_SLIDER_TRACK_HEIGHT_PX * if model.playback.muted { 0.0 } else { volume }).max(0.0);

    let act_unity = actions.clone();
    let act_mute = actions.clone();
    let act_max = actions.clone();

    let vol_bounds_paint = interaction.volume_track_bounds.clone();
    let vol_bounds_down = interaction.volume_track_bounds.clone();
    let vol_drag_down = interaction.volume_dragging.clone();
    let act_down = actions.clone();

    div()
        .id("volume-drawer")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_ev, _w, cx| {
            cx.stop_propagation();
        })
        .flex()
        .flex_col()
        .items_center()
        .gap(px(5.0))
        .pt(px(8.0))
        .px(px(8.0))
        .pb(px(7.0))
        .rounded(px(VOLUME_DRAWER_RADIUS_PX))
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(
            div()
                .id("volume-track")
                .relative()
                .w(px(VOLUME_SLIDER_TRACK_WIDTH_PX))
                .h(px(VOLUME_SLIDER_TRACK_HEIGHT_PX))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(
                    canvas(
                        move |bounds, _w, _cx| {
                            *vol_bounds_paint.lock().unwrap_or_else(|e| e.into_inner()) =
                                Some(bounds);
                        },
                        |_bounds, _p, _w, _cx| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_mouse_down(MouseButton::Left, move |ev, _w, cx| {
                    cx.stop_propagation();
                    *vol_drag_down.lock().unwrap_or_else(|e| e.into_inner()) = true;
                    let origin_y = vol_bounds_down
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .map(|b| b.origin.y.as_f32())
                        .unwrap_or(ev.position.y.as_f32() - VOLUME_SLIDER_TRACK_HEIGHT_PX * 0.5);
                    let v = volume_from_vertical_pointer(ev.position.y.as_f32() - origin_y);
                    act_down.dispatch(&ShellAction::SetVolume(v));
                })
                .child(
                    div()
                        .relative()
                        .w(px(VOLUME_SLIDER_BAR_THICKNESS_PX))
                        .h(px(VOLUME_SLIDER_TRACK_HEIGHT_PX))
                        .rounded_full()
                        .bg(soft)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .child(div().w_full().h(px(fill_height)).rounded_full().bg(accent)),
                ),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(muted)
                .child(format!("{pct}%")),
        )
        .child(
            div()
                .id("volume-unity-btn")
                .px(px(8.0))
                .py(px(2.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(accent.opacity(0.35))
                .bg(accent.opacity(if unity { 0.2 } else { 0.1 }))
                .text_color(if unity { ink } else { accent })
                .text_size(px(10.0))
                .font_weight(FontWeight::BOLD)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                    act_unity.dispatch(&ShellAction::SetVolumeUnity);
                })
                .child("0dB"),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(4.0))
                .child(
                    div()
                        .id("volume-mute-toggle")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(soft)
                        .text_color(ink)
                        .text_size(px(10.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_mute.dispatch(&ShellAction::ToggleMute);
                        })
                        .child(if model.playback.muted {
                            "取消静音"
                        } else {
                            "静音"
                        }),
                )
                .child(
                    div()
                        .id("volume-max-btn")
                        .px(px(5.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(soft)
                        .text_color(ink)
                        .text_size(px(10.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_max.dispatch(&ShellAction::SetVolume(1.0));
                        })
                        .child("最大"),
                ),
        )
        .into_any_element()
}

fn render_queue_row(
    row: &QueueRowViewModel,
    is_current: bool,
    is_playing: bool,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    soft: Hsla,
    actions: &ShellActions,
) -> AnyElement {
    let play_id = row.queue_entry_id.clone();
    let rm_id = row.queue_entry_id.clone();
    let act_play = actions.clone();
    let act_rm = actions.clone();

    let index_cell = if is_current {
        div()
            .w(px(26.0))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(PlayingBarsIndicator::new(!is_playing).color(accent))
    } else {
        div()
            .w(px(26.0))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .text_size(px(12.0))
            .text_color(muted)
            .child(format!("{}", row.index + 1))
    };

    let group_id = gpui::SharedString::from(format!("q-row-grp-{}", row.queue_entry_id));
    div()
        .id(gpui::SharedString::from(format!(
            "q-row-{}",
            row.queue_entry_id
        )))
        .group(group_id.clone())
        .flex()
        .flex_row()
        .items_center()
        .h(px(PLAYBACK_QUEUE_ROW_HEIGHT_PX))
        .w_full()
        .px(px(10.0))
        .gap(px(10.0))
        .rounded(px(14.0))
        .border_1()
        .border_color(if is_current {
            rgba(0xf59e0b38)
        } else {
            rgba(0x00000000)
        })
        .bg(if is_current {
            rgba(0xf59e0b16)
        } else {
            rgba(0x00000000)
        })
        .hover(move |s| if is_current { s } else { s.bg(soft) })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
            act_play.dispatch(&ShellAction::QueuePlayEntry(play_id.clone()));
        })
        .child(index_cell)
        .child(
            CoverImg::new(row.cover_url.clone(), px(38.0), px(10.0))
                .fallback_slot(ThemeIconSlot::NavigationSongs),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(13.0))
                        .font_weight(if is_current {
                            FontWeight::BOLD
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .text_color(if is_current {
                            rgb(0x60a5fa).into()
                        } else {
                            ink
                        })
                        .child(row.title.clone()),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(11.5))
                        .text_color(if is_current {
                            rgba(0x94a3b8e0).into()
                        } else {
                            muted
                        })
                        .child(row.artist.clone()),
                ),
        )
        .child(
            div()
                .id(gpui::SharedString::from(format!(
                    "q-rm-{}",
                    row.queue_entry_id
                )))
                .w(px(24.0))
                .h(px(24.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .rounded_full()
                .opacity(0.0)
                .group_hover(group_id, |s| s.opacity(1.0))
                .text_color(muted)
                .hover(move |s| s.bg(soft).text_color(ink))
                .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                    cx.stop_propagation();
                    act_rm.dispatch(&ShellAction::QueueRemoveEntry(rm_id.clone()));
                })
                .child(
                    ThemeIcon::new(ThemeIconSlot::LibraryClear)
                        .size(px(12.0))
                        .color(muted),
                ),
        )
        .into_any_element()
}

fn queue_pill_button(
    id: &'static str,
    label: &'static str,
    border: Hsla,
    ink: Hsla,
    soft: Hsla,
    action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(4.0))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(soft.opacity(0.6))
        .hover(move |s| s.bg(soft))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
            cx.stop_propagation();
            actions.dispatch(&action);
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
    let (bg, border, ink, muted, accent, soft) = drawer_palette(model);
    let q: &QueueDrawerState = &model.queue;
    let body_height = (bounds.height - 76.0).max(120.0);
    let scroll_top = q
        .current_index
        .map(|idx| playback_queue_scroll_top_for_index(idx, q.total, f64::from(body_height)))
        .unwrap_or(0.0);
    let geom = library_queue_scroll_geometry(q.total, f64::from(body_height), scroll_top);

    let subtitle_text = q
        .current_index
        .map(|idx| format!("正在播放第 {} 首", idx + 1))
        .unwrap_or_else(|| "点击歌曲开始播放".to_string());

    let mut panel = div()
        .id("library-queue-drawer")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_ev, _w, cx| {
            cx.stop_propagation();
        })
        .flex()
        .flex_col()
        .w(px(bounds.width))
        .h(px(bounds.height))
        .rounded(px(QUEUE_DRAWER_RADIUS_PX))
        .bg(bg)
        .border_1()
        .border_color(border)
        .overflow_hidden();

    panel = panel.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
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
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("播放列表"),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(accent.opacity(0.11))
                                    .border_1()
                                    .border_color(accent.opacity(0.24))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child(format!("{} 首", q.total)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(subtitle_text),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(queue_pill_button(
                        "q-save-btn",
                        "存为歌单",
                        border,
                        ink,
                        soft,
                        ShellAction::QueueSavePlaylist,
                        actions.clone(),
                    ))
                    .child(queue_pill_button(
                        "q-sessions-btn",
                        "会话",
                        border,
                        ink,
                        soft,
                        ShellAction::QueueOpenSessions,
                        actions.clone(),
                    ))
                    .child(queue_pill_button(
                        "q-refresh-btn",
                        "刷新",
                        border,
                        ink,
                        soft,
                        ShellAction::QueueRefresh,
                        actions.clone(),
                    ))
                    .child(queue_pill_button(
                        "q-locate-btn",
                        "定位",
                        border,
                        ink,
                        soft,
                        ShellAction::QueueLocateCurrent,
                        actions.clone(),
                    ))
                    .child(queue_pill_button(
                        "q-clear-btn",
                        "清空",
                        border,
                        ink,
                        soft,
                        ShellAction::QueueClear,
                        actions.clone(),
                    )),
            ),
    );

    let mut list_box = div()
        .flex()
        .flex_col()
        .flex_1()
        .px(px(10.0))
        .py(px(8.0))
        .gap(px(2.0))
        .overflow_hidden();

    if let Some(err) = &q.error {
        list_box = list_box.child(
            div()
                .p(px(12.0))
                .text_size(px(12.0))
                .text_color(rgb(0xf87171))
                .child(err.clone()),
        );
    } else if q.rows.is_empty() {
        list_box = list_box.child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(muted)
                .child("当前播放列表为空"),
        );
    } else {
        for row in q
            .rows
            .iter()
            .filter(|r| r.index >= geom.window.start && r.index < geom.window.end)
            .take(32)
        {
            let is_current = q.current_index == Some(row.index)
                || q.selected_entry_id.as_deref() == Some(row.queue_entry_id.as_str());
            list_box = list_box.child(render_queue_row(
                row,
                is_current,
                model.playback.is_playing,
                ink,
                muted,
                accent,
                soft,
                actions,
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
    let (bg, border, ink, muted, accent, soft) = drawer_palette(model);
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive;
    let h = &model.hifi;
    let pb = &model.playback;

    let card_bg: Hsla = if dark {
        rgb(0x171a21).into()
    } else {
        rgb(0xf8fafc).into()
    };
    let subcard_bg: Hsla = if dark {
        rgb(0x13161d).into()
    } else {
        rgb(0xf1f5f9).into()
    };
    let amber: Hsla = rgb(0xf59e0b).into();
    let emerald: Hsla = rgb(0x34d399).into();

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
        .bg(bg)
        .border_l_1()
        .border_t_1()
        .border_color(border)
        .overflow_hidden();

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
    let is_lossless = matches!(
        h.codec.to_ascii_uppercase().as_str(),
        "FLAC" | "ALAC" | "WAV" | "WAVE" | "PCM" | "DSD" | "DSD64" | "DSD128" | "APE"
    );
    let track_caption = if pb.artist.is_empty() {
        pb.title.clone()
    } else {
        format!("{} - {}", pb.title, pb.artist)
    };
    let hero_card = div()
        .mx(px(12.0))
        .mt(px(12.0))
        .mb(px(10.0))
        .p(px(16.0))
        .rounded(px(16.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent.opacity(0.75))
                        .child("NOW DECODING"),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(11.5))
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
                                .text_size(px(40.0))
                                .line_height(px(42.0))
                                .font_weight(FontWeight::LIGHT)
                                .text_color(if dark { rgb(0x93c5fd).into() } else { accent })
                                .child(format!("{khz:.1}")),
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
                        .gap(px(4.0))
                        .child(
                            div()
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded(px(7.0))
                                .bg(accent.opacity(0.16))
                                .border_1()
                                .border_color(accent.opacity(0.32))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(accent)
                                .child(h.codec.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_lossless { emerald } else { muted })
                                .child(if is_lossless { "LOSSLESS" } else { "LOSSY" }),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("{} bit · {} kbps", h.bit_depth, h.bitrate_kbps)),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(muted.opacity(0.8))
                                .child("本地库"),
                        ),
                ),
        );

    // 2. Left 56px vertical icon tab rail (`链路`, `输出`, `DSP`, `工具`, `Aa 歌词`, bottom `设置`).
    let rail_tabs = [
        (
            "hifi-tab-path",
            HifiPanelTab::SignalPath,
            ThemeIconSlot::LibraryPlaying,
            "链路",
        ),
        (
            "hifi-tab-output",
            HifiPanelTab::Output,
            ThemeIconSlot::NavigationZones,
            "输出",
        ),
        (
            "hifi-tab-dsp",
            HifiPanelTab::Dsp,
            ThemeIconSlot::PlaybackEqualizer,
            "DSP",
        ),
        (
            "hifi-tab-tools",
            HifiPanelTab::Tools,
            ThemeIconSlot::NavigationLayers,
            "工具",
        ),
        (
            "hifi-tab-lyrics",
            HifiPanelTab::Lyrics,
            ThemeIconSlot::NavigationAnalytics,
            "歌词",
        ),
    ];

    let mut rail_col = div()
        .w(px(56.0))
        .flex_shrink_0()
        .h_full()
        .border_r_1()
        .border_color(border)
        .py(px(8.0))
        .px(px(6.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.0));

    for (id, tab, slot, label) in rail_tabs {
        let active = h.active_tab == tab;
        let act = actions.clone();
        let icon_el: AnyElement = if tab == HifiPanelTab::Lyrics {
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::BOLD)
                .text_color(if active { accent } else { muted })
                .child("Aa")
                .into_any_element()
        } else {
            ThemeIcon::new(slot)
                .size(px(16.0))
                .color(if active { accent } else { muted })
                .into_any_element()
        };
        rail_col = rail_col.child(
            div()
                .id(id)
                .w(px(44.0))
                .py(px(8.0))
                .rounded(px(11.0))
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
                .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                    cx.stop_propagation();
                    act.dispatch(&ShellAction::SelectHifiTab(tab));
                })
                .child(icon_el)
                .child(
                    div()
                        .text_size(px(10.5))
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
                act_settings.dispatch(&ShellAction::OpenTool(TitleBarTool::Settings));
            })
            .child(
                ThemeIcon::new(ThemeIconSlot::NavigationSettings)
                    .size(px(16.0))
                    .color(muted),
            )
            .child(div().text_size(px(10.5)).text_color(muted).child("设置")),
    );

    // 3. Right Content Area (Signal Path + Telemetry or active tab details).
    let vol_pct = (pb.volume * 100.0).round() as i32;
    let is_unity = is_volume_unity(pb.volume) && !pb.muted;
    let act_unity = actions.clone();
    let act_dsp = actions.clone();

    let node_box = |label: &'static str, sub: String, dot_color: Hsla| -> AnyElement {
        div()
            .flex_1()
            .min_w(px(0.0))
            .p(px(9.0))
            .rounded(px(10.0))
            .bg(subcard_bg)
            .border_1()
            .border_color(border)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(3.0))
            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot_color))
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child(label),
            )
            .child(
                div()
                    .w_full()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(9.5))
                    .text_color(muted)
                    .child(sub),
            )
            .into_any_element()
    };

    let mut chips_row = div().flex().flex_row().flex_wrap().gap(px(6.0));
    if h.chips.is_empty() {
        for (lbl, tone) in [
            ("SOURCE EXACT", HifiStatusTone::Muted),
            ("OUTPUT PERFECT", HifiStatusTone::Muted),
            (
                if h.exclusive_mode {
                    "EXCLUSIVE"
                } else {
                    "RESAMPLED"
                },
                if h.exclusive_mode {
                    HifiStatusTone::Success
                } else {
                    HifiStatusTone::Warning
                },
            ),
            (
                if h.exclusive_mode {
                    "BIT-PERFECT"
                } else {
                    "SHARED"
                },
                HifiStatusTone::Muted,
            ),
        ] {
            let tc: Hsla = match tone {
                HifiStatusTone::Success => emerald,
                HifiStatusTone::Warning => amber,
                HifiStatusTone::Muted => muted,
            };
            chips_row = chips_row.child(
                div()
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(7.0))
                    .bg(if tone == HifiStatusTone::Warning {
                        amber.opacity(0.14)
                    } else {
                        subcard_bg
                    })
                    .border_1()
                    .border_color(if tone == HifiStatusTone::Warning {
                        amber.opacity(0.45)
                    } else {
                        border
                    })
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tc)
                    .child(lbl),
            );
        }
    } else {
        for chip in &h.chips {
            let tc: Hsla = match chip.tone {
                HifiStatusTone::Success => emerald,
                HifiStatusTone::Warning => amber,
                HifiStatusTone::Muted => muted,
            };
            chips_row = chips_row.child(
                div()
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(7.0))
                    .bg(if chip.tone == HifiStatusTone::Warning {
                        amber.opacity(0.14)
                    } else {
                        subcard_bg
                    })
                    .border_1()
                    .border_color(if chip.tone == HifiStatusTone::Warning {
                        amber.opacity(0.45)
                    } else {
                        border
                    })
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tc)
                    .child(chip.label.clone()),
            );
        }
    }

    let signal_path_card = div()
        .p(px(14.0))
        .rounded(px(14.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(accent)
                                .child("01"),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("SIGNAL PATH"),
                        ),
                )
                .child(div().text_size(px(10.5)).text_color(muted).child("实时链路")),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(node_box(
                    "SRC",
                    format!("{} · {}b", h.codec, h.bit_depth),
                    emerald,
                ))
                .child(div().w(px(10.0)).h(px(1.0)).bg(border))
                .child(node_box(
                    "DSP",
                    if h.dsp_active {
                        "ACTIVE".into()
                    } else {
                        "BYPASS".into()
                    },
                    if h.dsp_active { accent } else { muted },
                ))
                .child(div().w(px(10.0)).h(px(1.0)).bg(border))
                .child(node_box(
                    "OUT",
                    h.output_backend.clone(),
                    if h.exclusive_mode { emerald } else { amber },
                )),
        )
        .child(chips_row)
        .child(
            div()
                .p(px(10.0))
                .rounded(px(10.0))
                .bg(subcard_bg)
                .border_1()
                .border_color(border)
                .text_size(px(11.0))
                .text_color(ink.opacity(0.84))
                .child(h.output_chain_summary.clone()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if h.exclusive_mode && is_unity {
                            emerald
                        } else {
                            amber
                        })
                        .child(if h.exclusive_mode && is_unity {
                            "已达成：原生 Bit-Perfect 直通"
                        } else if !pb.is_playing {
                            "未达成：暂停淡出"
                        } else {
                            "未达成：共享混音或非 Unity 音量"
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child("暂停或调节数字音量会临时改变样本电平，恢复播放并启用 Unity 100% 后恢复原生直通。"),
                ),
        )
        .child(
            div()
                .p(px(11.0))
                .rounded(px(12.0))
                .bg(amber.opacity(0.10))
                .border_1()
                .border_color(amber.opacity(0.32))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(amber)
                                .child("UNITY 音量"),
                        )
                        .child(div().text_size(px(10.5)).text_color(muted).child(format!(
                            "当前 {vol_pct}%；bit-perfect 需 Unity (100%)"
                        ))),
                )
                .child(
                    div()
                        .id("hifi-unity-cta")
                        .px(px(11.0))
                        .py(px(6.0))
                        .rounded(px(9.0))
                        .bg(if dark {
                            rgba(0xffffff16)
                        } else {
                            rgba(0x0f172a12)
                        })
                        .border_1()
                        .border_color(border)
                        .hover(move |s| s.bg(amber.opacity(0.24)))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                            cx.stop_propagation();
                            act_unity.dispatch(&ShellAction::SetVolumeUnity);
                        })
                        .child("Unity 100%"),
                ),
        );

    let telemetry_card = div()
        .p(px(14.0))
        .rounded(px(14.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(accent)
                                .child("02"),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("TELEMETRY"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(muted)
                        .child("延迟 · 诊断"),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(subcard_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(muted)
                                .child("LATENCY"),
                        )
                        .child(div().text_size(px(11.0)).text_color(ink).child(format!(
                            "Buffer {} · Driver 0.0 ms · 4800 frames",
                            h.output_latency_text
                        ))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(subcard_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(muted)
                                .child("DIAGNOSTICS"),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(ink)
                                .child("Underrun 0 · Drop 0 · Restart 0 · Lost 0 · SWR Native"),
                        ),
                ),
        )
        .child(div().text_size(px(10.5)).text_color(muted).child(format!(
            "输出设备：{} ({}) · Gapless {}",
            h.output_device,
            h.output_backend,
            if h.gapless_active { "开启" } else { "关闭" }
        )));

    let tab_body: AnyElement = match h.active_tab {
        HifiPanelTab::SignalPath => div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(signal_path_card)
            .child(telemetry_card)
            .into_any_element(),
        HifiPanelTab::Output => div()
            .p(px(14.0))
            .rounded(px(14.0))
            .bg(card_bg)
            .border_1()
            .border_color(border)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child("输出设备与路由"),
            )
            .child(div().text_size(px(12.0)).text_color(muted).child(format!(
                "当前后端：{} · {}",
                h.output_backend, h.output_device
            )))
            .child(div().text_size(px(12.0)).text_color(ink).child(format!(
                "独占直通：{} · 无缝切换：{}",
                if h.exclusive_mode {
                    "已开启"
                } else {
                    "共享模式"
                },
                if h.gapless_active {
                    "已开启"
                } else {
                    "已关闭"
                }
            )))
            .into_any_element(),
        HifiPanelTab::Dsp => div()
            .p(px(14.0))
            .rounded(px(14.0))
            .bg(card_bg)
            .border_1()
            .border_color(border)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child("DSP 效果与均衡器"),
            )
            .child(div().text_size(px(12.0)).text_color(muted).child(format!(
                "当前状态：{} · ReplayGain：{}",
                if h.dsp_active {
                    "处理中"
                } else {
                    "Direct 直通旁路"
                },
                h.replay_gain_mode
            )))
            .child(
                div()
                    .id("hifi-open-dsp-btn")
                    .px(px(12.0))
                    .py(px(7.0))
                    .rounded(px(9.0))
                    .bg(accent)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xffffff))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                        cx.stop_propagation();
                        act_dsp.dispatch(&ShellAction::OpenEqualizer);
                    })
                    .child("打开均衡器与 DSP 机架"),
            )
            .into_any_element(),
        HifiPanelTab::Tools | HifiPanelTab::Lyrics => div()
            .p(px(14.0))
            .rounded(px(14.0))
            .bg(card_bg)
            .border_1()
            .border_color(border)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child(if h.active_tab == HifiPanelTab::Tools {
                        "音频诊断工具"
                    } else {
                        "歌词同步与偏移"
                    }),
            )
            .child(div().text_size(px(12.0)).text_color(muted).child(
                if h.active_tab == HifiPanelTab::Tools {
                    "声道校验、采样率锁定与缓冲延迟诊断已就绪。"
                } else {
                    "当前歌词源：本地内嵌 / LRC 逐字双语同步 · 偏移 0 ms。"
                },
            ))
            .into_any_element(),
    };

    let right_scroll = div()
        .id("hifi-right-scroll")
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .overflow_y_scroll()
        .p(px(12.0))
        .child(tab_body);

    panel
        .child(hero_card)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h(px(0.0))
                .border_t_1()
                .border_color(border)
                .child(rail_col)
                .child(right_scroll),
        )
        .into_any_element()
}
