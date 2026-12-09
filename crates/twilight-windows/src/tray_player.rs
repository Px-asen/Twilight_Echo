//! System Tray flyout player window (`tray-player`).
//!
//! Fixed `360×176` card centered on the tray icon (`10px` display edge gap), `18px` radius
//! `155deg` gradient card, `0.1s`-precision seek slider, quick jumps (`local`/`streaming`, `30px`
//! height), `36×36px` play button, hides on blur, destroys GPUI window after `15,000 ms` hidden
//! idle, and supports `rhine-experience-window` override styling.

use crate::common::{
    ExperienceWindowTheme, FrameRefreshGate, LogicalRect, MiniPlayerCommand,
    MiniPlayerCommandCallback, MiniPlayerStateSnapshot, ThemedScrubBar,
    companion_popup_window_options, css_to_hsla, format_time_mm_ss, resolve_window_locale,
    schedule_gpui_refresh_tick,
};
use gpui::prelude::*;
use gpui::{
    BoxShadow, Context, FontWeight, Hsla, KeyDownEvent, Window, WindowOptions, div,
    linear_color_stop, linear_gradient, point, px,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{SmoothedValue, ThemeIcon, hsla_from_rgb_u8, l};
use twilight_win32::tray::{
    TRAY_PLAYER_EDGE_GAP, TRAY_PLAYER_HEIGHT, TRAY_PLAYER_IDLE_UNLOAD_MS, TRAY_PLAYER_WIDTH,
    TrayBounds, tray_player_flyout_bounds,
};

#[cfg(target_os = "windows")]
use crate::common::{apply_win32_topmost_and_taskbar, extract_win32_hwnd};

fn tray_icon(slot: ThemeIconSlot, size: f32, color: Hsla, themed: bool) -> gpui::AnyElement {
    if themed {
        return ThemeIcon::new(slot)
            .size(px(size))
            .color(color)
            .into_any_element();
    }
    let glyph = match slot {
        ThemeIconSlot::PlaybackPlay => "play",
        ThemeIconSlot::PlaybackPause => "pause",
        ThemeIconSlot::PlaybackPrevious => "skip-back",
        ThemeIconSlot::PlaybackNext => "skip-forward",
        ThemeIconSlot::LibraryClear => "x",
        ThemeIconSlot::NavigationHome => "house",
        ThemeIconSlot::NavigationStreaming => "globe",
        _ => "play",
    };
    twilight_ui::ui_svg_icon(
        twilight_ui::phosphor_glyph_svg(glyph, twilight_theme::ThemeIconFamily::Outline)
            .expect("tray Phosphor glyph"),
        px(size),
        color,
    )
}

fn tray_focus_outline(focus: &gpui::FocusHandle, window: &Window) -> Option<gpui::Div> {
    (focus.is_focused(window) && window.last_input_was_keyboard()).then(|| {
        div()
            .absolute()
            .inset(px(-4.))
            .rounded_full()
            .border_2()
            .border_color(css_to_hsla("#2563eb", 1.))
    })
}

/// Fixed tray flyout width (`360px`) & height (`176px`).
pub const TRAY_FLYOUT_WIDTH: i32 = TRAY_PLAYER_WIDTH;
pub const TRAY_FLYOUT_HEIGHT: i32 = TRAY_PLAYER_HEIGHT;
/// Edge margin (`10px`).
pub const TRAY_FLYOUT_EDGE_GAP: i32 = TRAY_PLAYER_EDGE_GAP;
/// Idle unload delay (`15,000 ms`).
pub const TRAY_FLYOUT_IDLE_UNLOAD_MS: u64 = TRAY_PLAYER_IDLE_UNLOAD_MS;

/// Quick-navigation target emitted by Tray Player (`local`, `streaming`, `settings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrayNavigationTarget {
    Local,
    Streaming,
    Settings,
}

impl TrayNavigationTarget {
    pub fn parse_wire(raw: &str) -> Option<Self> {
        match raw.trim() {
            "local" => Some(Self::Local),
            "streaming" => Some(Self::Streaming),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }
}

/// Computes `360×176` Tray Player screen bounds anchored around `tray_icon_rect` (`10px` edge gap).
pub fn resolve_tray_player_bounds(
    tray_icon_rect: Option<LogicalRect>,
    work_area: LogicalRect,
) -> LogicalRect {
    let anchor = tray_icon_rect.map(|r| TrayBounds {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    });
    let res = tray_player_flyout_bounds(
        anchor,
        TrayBounds {
            x: work_area.x,
            y: work_area.y,
            width: work_area.width,
            height: work_area.height,
        },
    );
    LogicalRect::new(res.x, res.y, res.width, res.height)
}

/// Blur-hide and `15,000 ms` idle window-destruction lifecycle tracker (`trayPlayer.ts`).
#[derive(Debug, Clone)]
pub struct TrayPlayerLifecycle {
    pub visible: bool,
    pub hidden_since: Option<Instant>,
    pub idle_unload_delay: Duration,
}

impl Default for TrayPlayerLifecycle {
    fn default() -> Self {
        Self {
            visible: false,
            hidden_since: None,
            idle_unload_delay: Duration::from_millis(TRAY_FLYOUT_IDLE_UNLOAD_MS),
        }
    }
}

impl TrayPlayerLifecycle {
    pub fn on_show(&mut self) {
        self.visible = true;
        self.hidden_since = None;
    }

    pub fn on_blur_or_hide(&mut self, now: Instant) {
        self.visible = false;
        self.hidden_since.get_or_insert(now);
    }

    pub fn should_destroy_after_idle(&self, now: Instant) -> bool {
        if self.visible {
            return false;
        }
        self.hidden_since
            .is_some_and(|hidden| now.duration_since(hidden) >= self.idle_unload_delay)
    }
}

#[derive(Clone, Default)]
pub struct TrayPlayerCallbacks {
    pub on_command: Option<MiniPlayerCommandCallback>,
    pub on_navigate: Option<Arc<dyn Fn(TrayNavigationTarget) + Send + Sync>>,
    pub on_hide: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_destroy_idle: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// GPUI view + blur/idle lifecycle controller for the `360×176` `tray-player` flyout.
pub struct TrayPlayerWindow {
    focus_handle: Option<gpui::FocusHandle>,
    controls: std::collections::BTreeMap<&'static str, gpui::FocusHandle>,
    pub state: MiniPlayerStateSnapshot,
    pub state_received_at_ms: u64,
    pub experience_theme: ExperienceWindowTheme,
    pub progress_smoother: SmoothedValue,
    pub seeking: bool,
    pub seek_draft_seconds: f64,
    pub lifecycle: TrayPlayerLifecycle,
    last_frame_instant: Instant,
    pub callbacks: TrayPlayerCallbacks,
    refresh_gate: FrameRefreshGate,
    #[cfg(target_os = "windows")]
    win32_styled: bool,
}

impl TrayPlayerWindow {
    pub fn new(callbacks: TrayPlayerCallbacks) -> Self {
        let mut lifecycle = TrayPlayerLifecycle::default();
        lifecycle.on_show();
        Self {
            focus_handle: None,
            controls: Default::default(),
            state: MiniPlayerStateSnapshot::default(),
            state_received_at_ms: 0,
            experience_theme: ExperienceWindowTheme::Default,
            progress_smoother: SmoothedValue::for_progress(0.0),
            seeking: false,
            seek_draft_seconds: 0.0,
            lifecycle,
            last_frame_instant: Instant::now(),
            callbacks,
            refresh_gate: FrameRefreshGate::default(),
            #[cfg(target_os = "windows")]
            win32_styled: false,
        }
    }

    /// Fixed `360×176` non-resizable, frameless, transparent popup `WindowOptions`.
    pub fn window_options(
        tray_icon_rect: Option<LogicalRect>,
        work_area: LogicalRect,
    ) -> WindowOptions {
        let bounds = resolve_tray_player_bounds(tray_icon_rect, work_area);
        companion_popup_window_options(bounds, false, None, true, true, "tray-player")
    }

    pub fn set_state(&mut self, next: MiniPlayerStateSnapshot, now_ms: u64) {
        self.state = next.normalized();
        self.state_received_at_ms = now_ms;
        if !self.seeking {
            self.seek_draft_seconds = self.state.current_time;
        }
        let pct = self.displayed_progress_percent(now_ms);
        self.progress_smoother
            .set_target(pct, self.state.is_playing);
    }

    pub fn displayed_seconds(&self, now_ms: u64) -> f64 {
        if self.seeking {
            self.seek_draft_seconds
        } else {
            self.state
                .estimate_playback_time(now_ms, self.state_received_at_ms)
        }
    }

    pub fn displayed_progress_percent(&self, now_ms: u64) -> f64 {
        if self.state.is_live {
            return 100.0;
        }
        if self.state.duration <= 0.0 {
            return 0.0;
        }
        ((self.displayed_seconds(now_ms) / self.state.duration) * 100.0).clamp(0.0, 100.0)
    }

    /// Hides the flyout on blur / Escape and starts the `15,000 ms` idle destruction clock.
    pub fn hide(&mut self, now: Instant) {
        self.lifecycle.on_blur_or_hide(now);
        if let Some(cb) = &self.callbacks.on_hide {
            cb();
        }
    }

    pub fn show(&mut self) {
        self.lifecycle.on_show();
    }

    /// Advances `15,000 ms` idle destruction deadline and progress smoother.
    pub fn tick(&mut self, now: Instant, now_ms: u64) -> bool {
        if self.lifecycle.should_destroy_after_idle(now) {
            if let Some(cb) = &self.callbacks.on_destroy_idle {
                cb();
            }
            return true;
        }
        let dt_ms = now
            .duration_since(self.last_frame_instant)
            .as_secs_f64()
            .clamp(0.0, 0.25)
            * 1000.0;
        self.last_frame_instant = now;
        let pct = self.displayed_progress_percent(now_ms);
        self.progress_smoother.set_target(pct, !self.seeking);
        let _ = self.progress_smoother.step(dt_ms, !self.seeking);
        false
    }

    fn emit_command(&self, cmd: MiniPlayerCommand) {
        if let Some(cb) = &self.callbacks.on_command {
            cb(cmd);
        }
    }

    fn emit_navigate(&self, target: TrayNavigationTarget) {
        if let Some(cb) = &self.callbacks.on_navigate {
            cb(target);
        }
    }

    #[cfg(target_os = "windows")]
    fn ensure_win32_styles(&mut self, window: &Window) {
        if self.win32_styled {
            return;
        }
        if let Some(hwnd) = extract_win32_hwnd(window) {
            let _ = apply_win32_topmost_and_taskbar(hwnd, true, false);
            self.win32_styled = true;
        }
    }
}

impl Render for TrayPlayerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_handle.is_none() {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            self.focus_handle = Some(focus);
        }
        for id in [
            "tray-close",
            "tray-scrub",
            "tray-nav-local",
            "tray-nav-streaming",
            "tray-prev",
            "tray-play",
            "tray-next",
        ] {
            self.controls
                .entry(id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true));
        }
        #[cfg(target_os = "windows")]
        self.ensure_win32_styles(window);

        let now = Instant::now();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let _ = self.tick(now, now_ms);

        if self.state.is_playing || !self.lifecycle.visible {
            let interval = if self.state.is_playing {
                Duration::from_millis(16)
            } else {
                Duration::from_millis(500)
            };
            schedule_gpui_refresh_tick(
                &self.refresh_gate,
                interval,
                cx,
                |this, _window, _cx| {
                    let ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    this.tick(Instant::now(), ms);
                },
                window,
            );
        }

        let rhine = self.experience_theme.palette();
        let text_color = rhine
            .map(|r| r.ink_hsla())
            .unwrap_or_else(|| hsla_from_rgb_u8(255, 255, 255, 1.0));
        let muted_color = rhine
            .map(|r| r.muted_hsla())
            .unwrap_or_else(|| css_to_hsla("#d1d5db", 1.0));
        let border_color = rhine
            .map(|r| r.line_hsla())
            .unwrap_or_else(|| hsla_from_rgb_u8(15, 23, 42, 0.1));
        let radius = rhine.map(|r| r.corner_radius_px).unwrap_or(18.0);
        let grad_start = css_to_hsla("#334155", 1.0);
        let grad_end = css_to_hsla("#0f172a", 1.0);
        // Match CSS's projected gradient length; GPUI normalizes its direction
        // against the shorter side of a non-square box.
        let gradient_width = window.viewport_size().width.as_f32();
        let gradient_height = window.viewport_size().height.as_f32().max(182.375);
        let (dx, dy) = (155_f32.to_radians().sin(), -155_f32.to_radians().cos());
        let aspect = gradient_height / gradient_width;
        let gradient_angle = (dy / aspect).atan2(dx).to_degrees() + 90.;
        let gradient_span =
            (gradient_width * dx.abs() + gradient_height * dy.abs()) / gradient_height;

        let locale = resolve_window_locale(cx, self.state.locale);
        let title = self
            .state
            .track
            .as_ref()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| l(locale, "暂无播放", "Nothing Playing").into());
        let artist = self
            .state
            .track
            .as_ref()
            .map(|t| t.artist.clone())
            .unwrap_or_else(|| {
                l(
                    locale,
                    "打开 Twilight Echo 选择音乐",
                    "Open Twilight Echo to choose music",
                )
                .into()
            });

        let shown_secs = self.displayed_seconds(now_ms);
        let duration = self.state.duration.max(0.0);
        let can_seek = self.state.track.is_some() && !self.state.is_live && duration > 0.0;
        let pct = self.progress_smoother.value();
        let play_icon = if self.state.is_playing {
            ThemeIconSlot::PlaybackPause
        } else {
            ThemeIconSlot::PlaybackPlay
        };

        let scrub_focus = self.controls["tray-scrub"].clone();
        let is_loading = self.state.track.is_none() || self.state.is_loading;
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            use gpui::BorrowAppContext;
            let focused = self
                .controls
                .iter()
                .find_map(|(id, focus)| focus.is_focused(window).then_some(*id));
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
                audit
                    .elements
                    .retain(|id, _| !id.starts_with("tray-focused-"));
                if let Some(id) = focused {
                    audit
                        .elements
                        .insert(format!("tray-focused-{id}"), Vec::new());
                }
            });
        }
        let mut card = div()
            .id("tray-player-root")
            .track_focus(self.focus_handle.as_ref().expect("tray focus initialized"))
            .size_full()
            .when(rhine.is_none(), |d| d.min_h(px(182.375)))
            .pt(px(16.0))
            .px(px(17.0))
            .pb(px(14.0))
            .rounded(px(radius))
            .border_1()
            .border_color(border_color)
            .flex()
            .flex_col()
            .text_color(text_color)
            .font_family("Inter")
            .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform {
                    return;
                }
                if stroke.key == "space" {
                    if !scrub_focus.is_focused(w) {
                        this.emit_command(MiniPlayerCommand::TogglePlay);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" {
                    this.hide(Instant::now());
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                } else if event.keystroke.key == "tab" {
                    let order: Vec<_> = [
                        "tray-close",
                        "tray-scrub",
                        "tray-nav-local",
                        "tray-nav-streaming",
                        "tray-prev",
                        "tray-play",
                        "tray-next",
                    ]
                    .into_iter()
                    .filter(|id| {
                        !(*id == "tray-scrub" && !can_seek || *id == "tray-play" && is_loading)
                    })
                    .collect();
                    let current = order.iter().position(|id| this.controls[id].is_focused(w));
                    let index = if event.keystroke.modifiers.shift {
                        current.map_or(order.len() - 1, |i| (i + order.len() - 1) % order.len())
                    } else {
                        current.map_or(0, |i| (i + 1) % order.len())
                    };
                    w.focus(&this.controls[order[index]], cx);
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }));

        card = if let Some(r) = rhine {
            card.bg(r.panel_hsla()).font_family("MiSans")
        } else {
            card.bg(linear_gradient(
                gradient_angle,
                linear_color_stop(grad_start, 0.5 - gradient_span * 0.5),
                linear_color_stop(grad_end, 0.5 + gradient_span * 0.5),
            ))
            .shadow(vec![BoxShadow {
                color: hsla_from_rgb_u8(15, 23, 42, 0.04),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            }])
        };

        let is_rhine = rhine.is_some();
        let mut focus_rings = self
            .controls
            .iter()
            .filter_map(|(id, focus)| tray_focus_outline(focus, window).map(|ring| (*id, ring)))
            .collect::<std::collections::BTreeMap<_, _>>();
        let primary_blue = rhine
            .map(|r| r.accent_hsla())
            .unwrap_or_else(|| css_to_hsla("#3b82f6", 1.0));
        let primary_blue_hover = rhine
            .map(|r| r.accent_hsla().opacity(0.88))
            .unwrap_or_else(|| css_to_hsla("#60a5fa", 1.0));
        let play_icon_fg = rhine
            .map(|r| r.surface_hsla())
            .unwrap_or_else(|| css_to_hsla("#0f172a", 1.0));
        let slider_track = rhine
            .map(|r| r.line_hsla())
            .unwrap_or_else(|| css_to_hsla("#efefef", 1.0));
        let nav_bg = rhine
            .map(|r| r.surface_hsla())
            .unwrap_or_else(|| hsla_from_rgb_u8(15, 23, 42, 0.04));
        let nav_hover_bg = rhine
            .map(|r| r.line_hsla())
            .unwrap_or_else(|| hsla_from_rgb_u8(15, 23, 42, 0.04));
        let small_radius = if is_rhine { 2.0 } else { 9.0 };
        let close_bg = Hsla::transparent_black();
        let close_fg = rhine
            .map(|r| r.muted_hsla())
            .unwrap_or_else(|| css_to_hsla("#d1d5db", 1.0));

        // Header: Title/Artist + 28px Close icon.
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight(650.))
                                .line_height(px(23.1))
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .line_height(px(18.15))
                                .text_color(muted_color)
                                .truncate()
                                .child(artist),
                        ),
                )
                .child(
                    div()
                        .id("tray-close")
                        .relative()
                        .children(focus_rings.remove("tray-close"))
                        .role(gpui::Role::Button)
                        .aria_label(l(locale, "关闭播放控制", "Close playback controls"))
                        .track_focus(&self.controls["tray-close"])
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(move |s| s.bg(nav_hover_bg))
                        .size(px(28.0))
                        .rounded_full()
                        .bg(close_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(nav_hover_bg))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hide(Instant::now());
                            cx.notify();
                        }))
                        .child(tray_icon(
                            ThemeIconSlot::LibraryClear,
                            17.,
                            close_fg,
                            is_rhine,
                        )),
                ),
        );

        let weak_tray_scrub = cx.entity().downgrade();
        // Progress section: 0.1s precision slider + tabular time row.
        card = card.child(
            div()
                .flex()
                .flex_col()
                .mt(px(12.))
                .gap(px(6.0))
                .flex_shrink_0()
                .child(
                    ThemedScrubBar::new("tray-scrub", pct, slider_track, primary_blue)
                        .heights(8.0, 8.0, 24.0)
                        .thumb(primary_blue, 14.)
                        .persistent_thumb()
                        .track_focus(&self.controls["tray-scrub"])
                        .keyboard(
                            l(locale, "拖动播放进度", "Seek playback"),
                            if duration > 0. { 10. / duration } else { 1. },
                        )
                        .disabled(!can_seek)
                        .on_scrub(move |next_pct, committed, _, app| {
                            let _ = weak_tray_scrub.update(app, |this, cx| {
                                if this.state.is_live {
                                    return;
                                }
                                let secs = (((next_pct / 100.0) * duration) * 10.0).round() / 10.0;
                                this.seek_draft_seconds = secs;
                                this.seeking = !committed;
                                this.progress_smoother.snap_to(next_pct);
                                if committed {
                                    this.state.current_time = secs;
                                    this.emit_command(MiniPlayerCommand::Seek { value: secs });
                                }
                                cx.notify();
                            });
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.0))
                        .line_height(px(18.15))
                        .text_color(muted_color)
                        .child(if self.state.is_live {
                            "LIVE".to_string()
                        } else {
                            format_time_mm_ss(shown_secs)
                        })
                        .child(if self.state.is_live {
                            "LIVE".to_string()
                        } else {
                            format_time_mm_ss(duration)
                        }),
                ),
        );

        let play_disabled = self.state.track.is_none() || self.state.is_loading;
        let mut play_btn = div()
            .id("tray-play")
            .relative()
            .children(focus_rings.remove("tray-play"))
            .role(gpui::Role::Button)
            .aria_label(if self.state.is_playing {
                l(locale, "暂停", "Pause")
            } else {
                l(locale, "播放", "Play")
            })
            .size(px(36.0))
            .rounded(px(if is_rhine { 2.0 } else { 999.0 }))
            .bg(primary_blue)
            .flex()
            .items_center()
            .justify_center()
            .child(tray_icon(play_icon, 18., play_icon_fg, is_rhine));
        if play_disabled {
            play_btn = play_btn.opacity(0.45);
        } else {
            play_btn = play_btn
                .track_focus(&self.controls["tray-play"])
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.bg(primary_blue_hover))
                .cursor_pointer()
                .hover(move |s| s.bg(primary_blue_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_command(MiniPlayerCommand::TogglePlay);
                    cx.notify();
                }));
        }

        // Action row: quick-jump navigation buttons (30px height) + transport (prev / 36x36 play / next).
        card = card.child(
            div()
                .mt(px(10.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("tray-nav-local")
                                .relative()
                                .children(focus_rings.remove("tray-nav-local"))
                                .role(gpui::Role::Button)
                                .aria_label(l(locale, "本地", "Local"))
                                .track_focus(&self.controls["tray-nav-local"])
                                .focusable()
                                .tab_stop(true)
                                .focus_visible(move |s| s.bg(nav_hover_bg))
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded(px(small_radius))
                                .bg(nav_bg)
                                .border_1()
                                .border_color(border_color)
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(text_color)
                                .cursor_pointer()
                                .hover(move |s| s.bg(nav_hover_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.emit_navigate(TrayNavigationTarget::Local);
                                    cx.notify();
                                }))
                                .child(tray_icon(
                                    ThemeIconSlot::NavigationHome,
                                    12.,
                                    text_color,
                                    is_rhine,
                                ))
                                .child(l(locale, "本地", "Local")),
                        )
                        .child(
                            div()
                                .id("tray-nav-streaming")
                                .relative()
                                .children(focus_rings.remove("tray-nav-streaming"))
                                .role(gpui::Role::Button)
                                .aria_label(l(locale, "流媒体", "Streaming"))
                                .track_focus(&self.controls["tray-nav-streaming"])
                                .focusable()
                                .tab_stop(true)
                                .focus_visible(move |s| s.bg(nav_hover_bg))
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded(px(small_radius))
                                .bg(nav_bg)
                                .border_1()
                                .border_color(border_color)
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(text_color)
                                .cursor_pointer()
                                .hover(move |s| s.bg(nav_hover_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.emit_navigate(TrayNavigationTarget::Streaming);
                                    cx.notify();
                                }))
                                .child(tray_icon(
                                    ThemeIconSlot::NavigationStreaming,
                                    12.,
                                    text_color,
                                    is_rhine,
                                ))
                                .child(l(locale, "流媒体", "Streaming")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("tray-prev")
                                .relative()
                                .children(focus_rings.remove("tray-prev"))
                                .role(gpui::Role::Button)
                                .aria_label(l(locale, "上一首", "Previous track"))
                                .track_focus(&self.controls["tray-prev"])
                                .focusable()
                                .tab_stop(true)
                                .focus_visible(move |s| s.bg(nav_hover_bg))
                                .size(px(28.0))
                                .rounded(px(if is_rhine { 2.0 } else { 999.0 }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(nav_hover_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.emit_command(MiniPlayerCommand::Previous);
                                    cx.notify();
                                }))
                                .child(tray_icon(
                                    ThemeIconSlot::PlaybackPrevious,
                                    17.,
                                    text_color,
                                    is_rhine,
                                )),
                        )
                        .child(play_btn)
                        .child(
                            div()
                                .id("tray-next")
                                .relative()
                                .children(focus_rings.remove("tray-next"))
                                .role(gpui::Role::Button)
                                .aria_label(l(locale, "下一首", "Next track"))
                                .track_focus(&self.controls["tray-next"])
                                .focusable()
                                .tab_stop(true)
                                .focus_visible(move |s| s.bg(nav_hover_bg))
                                .size(px(28.0))
                                .rounded(px(if is_rhine { 2.0 } else { 999.0 }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(nav_hover_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.emit_command(MiniPlayerCommand::Next);
                                    cx.notify();
                                }))
                                .child(tray_icon(
                                    ThemeIconSlot::PlaybackNext,
                                    17.,
                                    text_color,
                                    is_rhine,
                                )),
                        ),
                ),
        );

        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_player_bounds_360x176_and_15s_idle_destroy_lifecycle() {
        let work = LogicalRect::new(0, 0, 1920, 1032);
        let anchor = Some(LogicalRect::new(1720, 1036, 24, 40));
        let bounds = resolve_tray_player_bounds(anchor, work);
        assert_eq!(bounds.width, 360);
        assert_eq!(bounds.height, 176);
        // Right edge clamps at 1920 - 360 - 10 = 1550, bottom 1032 - 176 - 10 = 846.
        assert_eq!(bounds.x, 1550);
        assert_eq!(bounds.y, 846);

        let opts = TrayPlayerWindow::window_options(anchor, work);
        assert!(!opts.is_resizable);
        assert!(opts.titlebar.is_none());

        let destroyed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = destroyed.clone();
        let mut win = TrayPlayerWindow::new(TrayPlayerCallbacks {
            on_destroy_idle: Some(Arc::new(move || {
                flag.store(true, std::sync::atomic::Ordering::Release);
            })),
            ..Default::default()
        });
        let t0 = Instant::now();
        win.hide(t0);
        assert!(!win.tick(t0 + Duration::from_millis(14_999), 0));
        assert!(!destroyed.load(std::sync::atomic::Ordering::Acquire));

        assert!(win.tick(t0 + Duration::from_millis(15_000), 0));
        assert!(destroyed.load(std::sync::atomic::Ordering::Acquire));
    }

    #[test]
    fn tray_player_live_stream_forces_100_percent_and_blocks_seek() {
        use crate::common::MiniPlayerTrackSnapshot;
        let mut win = TrayPlayerWindow::new(TrayPlayerCallbacks::default());
        win.set_state(
            MiniPlayerStateSnapshot {
                track: Some(MiniPlayerTrackSnapshot {
                    id: "radio:coast".into(),
                    title: "Coast Loopback".into(),
                    artist: "Radio".into(),
                    ..Default::default()
                }),
                is_playing: true,
                is_live: true,
                current_time: 5.0,
                duration: 24.0,
                ..Default::default()
            },
            1_000,
        );
        assert_eq!(win.displayed_progress_percent(1_000), 100.0);

        // On-demand track computes normal ratio
        win.set_state(
            MiniPlayerStateSnapshot {
                track: Some(MiniPlayerTrackSnapshot {
                    id: "local:song".into(),
                    title: "Song".into(),
                    artist: "Artist".into(),
                    ..Default::default()
                }),
                is_playing: false,
                is_live: false,
                current_time: 12.0,
                duration: 24.0,
                ..Default::default()
            },
            2_000,
        );
        assert!((win.displayed_progress_percent(2_000) - 50.0).abs() < 1e-6);
    }
}
