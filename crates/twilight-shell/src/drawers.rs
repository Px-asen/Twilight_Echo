//! Upward VolumeDrawer, virtualized LibraryQueueDrawer, and drag-resizable PlayerHifiPanel.

use crate::metrics::{ShellCornerRadii, ShellRect, TITLEBAR_HEIGHT_PX};
use crate::view_model::{
    HifiStatusTone, QueueDrawerState, QueueRowViewModel, ShellAction, ShellActions,
    ShellInteractionState, ShellViewModel,
};
use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, Hsla, MouseButton, canvas, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use twilight_theme::ThemeMode;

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
    let bg: Hsla = if model.liquid_glass_chrome || dark {
        rgb(0x151a24).into()
    } else {
        rgb(0xffffff).into()
    };
    let border: Hsla = if dark {
        rgba(0xffffff1a).into()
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
        rgb(0x38bdf8).into()
    } else {
        rgb(0x7c4dff).into()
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
                            "Unmute"
                        } else {
                            "Mute"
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
                        .child("Max"),
                ),
        )
        .into_any_element()
}

fn render_queue_row(
    row: &QueueRowViewModel,
    is_current: bool,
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

    div()
        .id(gpui::SharedString::from(format!(
            "q-row-{}",
            row.queue_entry_id
        )))
        .flex()
        .flex_row()
        .items_center()
        .h(px(PLAYBACK_QUEUE_ROW_HEIGHT_PX))
        .w_full()
        .px(px(12.0))
        .gap(px(10.0))
        .rounded(px(12.0))
        .bg(if is_current {
            accent.opacity(0.14)
        } else {
            rgba(0x00000000).into()
        })
        .hover(move |s| if is_current { s } else { s.bg(soft) })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
            act_play.dispatch(&ShellAction::QueuePlayEntry(play_id.clone()));
        })
        .child(
            div()
                .w(px(26.0))
                .text_size(px(11.0))
                .text_color(if is_current { accent } else { muted })
                .child(format!("{}", row.index + 1)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if is_current {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if is_current { accent } else { ink })
                        .child(row.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(row.artist.clone()),
                ),
        )
        .child(
            div()
                .id(gpui::SharedString::from(format!(
                    "q-rm-{}",
                    row.queue_entry_id
                )))
                .px(px(6.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .text_size(px(11.0))
                .text_color(muted)
                .hover(move |s| s.bg(soft).text_color(ink))
                .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                    cx.stop_propagation();
                    act_rm.dispatch(&ShellAction::QueueRemoveEntry(rm_id.clone()));
                })
                .child("x"),
        )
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

    let act_save = actions.clone();
    let act_clear = actions.clone();
    let act_sess = actions.clone();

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
            .px(px(20.0))
            .pt(px(18.0))
            .pb(px(13.0))
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(17.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child("Playback Queue"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(format!("{} tracks", q.total)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("q-sessions-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(8.0))
                            .bg(soft)
                            .text_size(px(11.0))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_sess.dispatch(&ShellAction::QueueOpenSessions);
                            })
                            .child("Sessions"),
                    )
                    .child(
                        div()
                            .id("q-save-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(8.0))
                            .bg(soft)
                            .text_size(px(11.0))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_save.dispatch(&ShellAction::QueueSavePlaylist);
                            })
                            .child("Save"),
                    )
                    .child(
                        div()
                            .id("q-clear-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(8.0))
                            .bg(soft)
                            .text_size(px(11.0))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_clear.dispatch(&ShellAction::QueueClear);
                            })
                            .child("Clear"),
                    ),
            ),
    );

    let mut list_box = div()
        .flex()
        .flex_col()
        .flex_1()
        .px(px(10.0))
        .py(px(8.0))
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
                .child("Queue is empty"),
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
                row, is_current, ink, muted, accent, soft, actions,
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

/// Renders `PlayerHifiPanel` wired with persistent left-edge drag handle state.
pub fn render_hifi_panel_interactive(
    model: &ShellViewModel,
    bounds: ShellRect,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> AnyElement {
    let (bg, border, ink, muted, accent, soft) = drawer_palette(model);
    let h = &model.hifi;
    let act_close = actions.clone();
    let act_shrink = actions.clone();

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

    // Left-edge drag resize handle (`6px` hit zone) storing `(start_x, start_width)` cleanly.
    let drag_slot = interaction.hifi_resize_drag.clone();
    let start_w = bounds.width;
    let next_narrower = (h.width_px - 40.0).max(HIFI_MIN_WIDTH_PX);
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

    panel = panel.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(20.0))
            .py(px(16.0))
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child("HiFi Signal Console"),
                    )
                    .child(div().text_size(px(12.0)).text_color(muted).child(format!(
                        "{} · {} ({:.0}px)",
                        h.output_backend, h.output_device, bounds.width
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("hifi-narrower-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(8.0))
                            .bg(soft)
                            .text_size(px(11.0))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_shrink.dispatch(&ShellAction::ResizeHifiPanel(next_narrower));
                            })
                            .child("-W"),
                    )
                    .child(
                        div()
                            .id("hifi-close-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(8.0))
                            .bg(soft)
                            .text_size(px(11.0))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_close.dispatch(&ShellAction::ToggleHifiPanel);
                            })
                            .child("Close"),
                    ),
            ),
    );

    let mut chips_row = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for chip in &h.chips {
        let tone_color: Hsla = match chip.tone {
            HifiStatusTone::Success => rgb(0x34d399).into(),
            HifiStatusTone::Warning => rgb(0xfbbf24).into(),
            HifiStatusTone::Muted => muted,
        };
        chips_row = chips_row.child(
            div()
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(8.0))
                .bg(soft)
                .border_1()
                .border_color(tone_color.opacity(0.35))
                .text_size(px(11.0))
                .text_color(tone_color)
                .child(chip.label.clone()),
        );
    }

    panel
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .p(px(20.0))
                .child(chips_row)
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(soft)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child("SIGNAL CHAIN"),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(h.output_chain_summary.clone()),
                        )
                        .child(div().text_size(px(12.0)).text_color(muted).child(format!(
                            "{} · {} Hz / {}-bit · Latency {}",
                            h.codec, h.sample_rate_hz, h.bit_depth, h.output_latency_text
                        ))),
                )
                .child(
                    div()
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(soft)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_row()
                        .justify_between()
                        .child(div().text_size(px(12.0)).text_color(ink).child(format!(
                            "Exclusive: {} · Gapless: {} · DSP: {}",
                            if h.exclusive_mode { "ON" } else { "OFF" },
                            if h.gapless_active { "ON" } else { "OFF" },
                            if h.dsp_active { "ON" } else { "OFF" }
                        )))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(accent)
                                .child(format!("RG: {}", h.replay_gain_mode)),
                        ),
                ),
        )
        .into_any_element()
}
