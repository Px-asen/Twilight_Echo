//! Reconcile the plugin host's requested overlay with the HWND owned by the current
//! presentation (or detached desktop session). Never borrow the main view during paint.
use crate::app_controller::window_integrations_controller::try_live_mini_snapshot;
use anyhow::Context as _;
use gpui::{App, AppContext as _, DisplayId, WindowHandle};
use twilight_core::TwilightRuntime;
use twilight_windows::{
    DynamicIslandCallbacks, DynamicIslandConfig, DynamicIslandDisplayTarget, DynamicIslandWindow,
    common::LogicalRect,
    dynamic_island::{
        DYNAMIC_ISLAND_EDGE_MARGIN, resolve_dynamic_island_layout,
        resolve_dynamic_island_window_bounds, should_show_dynamic_island,
    },
};

pub fn reconcile(
    slot: &mut Option<WindowHandle<DynamicIslandWindow>>,
    rt: &TwilightRuntime,
    main_display: Option<DisplayId>,
    callbacks: DynamicIslandCallbacks,
    show_window: bool,
    cx: &mut App,
) -> anyhow::Result<()> {
    reconcile_with_lyrics(slot,rt,main_display,callbacks,show_window,None,cx)
}

#[cfg(feature="visual-tests")]
pub(crate) struct HiddenTestOverlay;
#[cfg(feature="visual-tests")]
impl gpui::Global for HiddenTestOverlay {}

pub fn reconcile_with_lyrics(
    slot: &mut Option<WindowHandle<DynamicIslandWindow>>, rt:&TwilightRuntime,
    main_display:Option<DisplayId>, callbacks:DynamicIslandCallbacks, show_window:bool,
    lyrics:Option<&twilight_windows::DynamicIslandLyricsPayload>, cx:&mut App,
) -> anyhow::Result<()> {
    #[cfg(feature="visual-tests")]
    let show_window=show_window && !cx.has_global::<HiddenTestOverlay>();
    let overlay = rt.experience_host().overlay_state();
    if !overlay.visible || overlay.owner_plugin_id.is_none() {
        if let Some(h) = slot.take() {
            let _ = h.update(cx, |_, w, _| w.remove_window());
        }
        return Ok(());
    }
    let cfg: DynamicIslandConfig = serde_json::from_value(overlay.config)?;
    let display = if cfg.layout.display == DynamicIslandDisplayTarget::MainWindow {
        cx.displays()
            .into_iter()
            .find(|d| Some(d.id()) == main_display)
    } else {
        None
    }
    .or_else(|| cx.primary_display())
    .context("没有可用显示器")?;
    let b = display.visible_bounds();
    let area = LogicalRect::new(
        b.left().as_f32().round() as i32,
        b.top().as_f32().round() as i32,
        b.size.width.as_f32().round() as i32,
        b.size.height.as_f32().round() as i32,
    );
    let mut expanded = false;
    if let Some(h) = *slot {
        let result = h.update(cx, |v, _, cx| {
            expanded = v.expanded;
            if !should_show_dynamic_island(&cfg, &v.state, v.expanded) {
                return false;
            }
            let layout =
                resolve_dynamic_island_layout(&cfg, area.width - 2 * DYNAMIC_ISLAND_EDGE_MARGIN);
            if v.window_bounds() != resolve_dynamic_island_window_bounds(&cfg, &layout, area) {
                return false;
            }
            if v.config != cfg || v.display_bounds != area {
                v.config = cfg.clone();
                v.display_bounds = area;
                cx.notify();
            }
            true
        });
        if result.unwrap_or(false) {
            return Ok(());
        }
        if let Some(h) = slot.take() {
            let _ = h.update(cx, |_, w, _| w.remove_window());
        }
    }
    let Some(snap) = try_live_mini_snapshot(rt) else {
        return Ok(());
    };
    if !should_show_dynamic_island(&cfg, &snap, expanded) {
        return Ok(());
    }
    let mut opts = DynamicIslandWindow::window_options(&cfg, area);
    opts.display_id = Some(display.id());
    opts.show = show_window;
    opts.focus = false;
    *slot = Some(cx.open_window_sync(opts, |_, cx| {
        cx.new(|_| {
            let mut island = DynamicIslandWindow::new(cfg, area, callbacks);
            island.set_state(snap, chrono::Utc::now().timestamp_millis().max(0) as u64);
            if let Some(payload)=lyrics.filter(|p|p.track_id.as_deref()==island.state.track.as_ref().map(|t|t.id.as_str())){
                island.lyrics=payload.clone();
            }
            if expanded {
                island.set_expanded(true, std::time::Instant::now())
            };
            island
        })
    })?);
    Ok(())
}
