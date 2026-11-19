//! System Tray flyout player window (`tray-player`).
//!
//! Fixed `360×176` card centered on the tray icon (`10px` display edge gap), `18px` radius
//! `155deg` gradient card, `0.1s`-precision seek slider, quick jumps (`local`/`streaming`, `30px`
//! height), `36×36px` play button, hides on blur, destroys GPUI window after `15,000 ms` hidden
//! idle, and supports `rhine-experience-window` override styling.

use crate::common::{
    ExperienceWindowTheme, FrameRefreshGate, LogicalRect, MiniPlayerCommand,
    MiniPlayerCommandCallback, MiniPlayerStateSnapshot, ThemedScrubBar,
    companion_popup_window_options, css_to_hsla, format_time_mm_ss, schedule_gpui_refresh_tick,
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
use twilight_ui::{SmoothedValue, ThemeIcon, hsla_from_rgb_u8};
use twilight_win32::tray::{
    TRAY_PLAYER_EDGE_GAP, TRAY_PLAYER_HEIGHT, TRAY_PLAYER_IDLE_UNLOAD_MS, TRAY_PLAYER_WIDTH,
    TrayBounds, tray_player_flyout_bounds,
};

#[cfg(target_os = "windows")]
use crate::common::{apply_win32_topmost_and_taskbar, extract_win32_hwnd};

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
            .unwrap_or_else(|| hsla_from_rgb_u8(248, 250, 252, 1.0));
        let muted_color = rhine
            .map(|r| r.muted_hsla())
            .unwrap_or_else(|| text_color.opacity(0.66));
        let border_color = rhine
            .map(|r| r.line_hsla())
            .unwrap_or_else(|| hsla_from_rgb_u8(255, 255, 255, 0.14));
        let radius = rhine.map(|r| r.corner_radius_px).unwrap_or(18.0);
        let grad_start = css_to_hsla("#3f3f46", 0.98);
        let grad_end = css_to_hsla("#18181b", 0.99);

        let title = self
            .state
            .track
            .as_ref()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "暂无播放".into());
        let artist = self
            .state
            .track
            .as_ref()
            .map(|t| t.artist.clone())
            .unwrap_or_else(|| "打开 Twilight Echo 选择音乐".into());

        let shown_secs = self.displayed_seconds(now_ms);
        let duration = self.state.duration.max(0.0);
        let can_seek = self.state.track.is_some() && duration > 0.0;
        let pct = self.progress_smoother.value();
        let play_icon = if self.state.is_playing {
            ThemeIconSlot::PlaybackPause
        } else {
            ThemeIconSlot::PlaybackPlay
        };

        let mut card = div()
            .id("tray-player-root")
            .size_full()
            .pt(px(16.0))
            .px(px(17.0))
            .pb(px(14.0))
            .rounded(px(radius))
            .border_1()
            .border_color(border_color)
            .flex()
            .flex_col()
            .justify_between()
            .text_color(text_color)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.hide(Instant::now());
                    cx.notify();
                } else if event.keystroke.key == "space" {
                    this.emit_command(MiniPlayerCommand::TogglePlay);
                    cx.notify();
                }
            }));

        card = if let Some(r) = rhine {
            card.bg(r.panel_hsla()).font_family("MiSans")
        } else {
            card.bg(linear_gradient(
                155.0,
                linear_color_stop(grad_start, 0.0),
                linear_color_stop(grad_end, 1.0),
            ))
            .shadow(vec![BoxShadow {
                color: hsla_from_rgb_u8(255, 255, 255, 0.08),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            }])
        };

        let is_rhine = rhine.is_some();
        let primary_blue = rhine
            .map(|r| r.accent_hsla())
            .unwrap_or_else(|| css_to_hsla("#60a5fa", 1.0));
        let primary_blue_hover = rhine
            .map(|r| r.accent_hsla().opacity(0.88))
            .unwrap_or_else(|| css_to_hsla("#93c5fd", 1.0));
        let play_icon_fg = rhine
            .map(|r| r.surface_hsla())
            .unwrap_or_else(|| css_to_hsla("#18181b", 1.0));
        let slider_track = rhine
            .map(|r| r.line_hsla())
            .unwrap_or_else(|| hsla_from_rgb_u8(255, 255, 255, 0.16));
        let nav_bg = rhine
            .map(|r| r.surface_hsla())
            .unwrap_or_else(|| hsla_from_rgb_u8(255, 255, 255, 0.08));
        let nav_hover_bg = rhine
            .map(|r| r.line_hsla())
            .unwrap_or_else(|| hsla_from_rgb_u8(255, 255, 255, 0.15));
        let small_radius = if is_rhine { 2.0 } else { 9.0 };
        let close_bg = if is_rhine {
            Hsla::transparent_black()
        } else {
            hsla_from_rgb_u8(255, 255, 255, 0.06)
        };
        let close_fg = rhine
            .map(|r| r.muted_hsla())
            .unwrap_or_else(|| css_to_hsla("#cbd5e1", 1.0));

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
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(muted_color)
                                .truncate()
                                .child(artist),
                        ),
                )
                .child(
                    div()
                        .id("tray-close")
                        .size(px(28.0))
                        .rounded(px(small_radius))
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
                        .child(
                            ThemeIcon::new(ThemeIconSlot::LibraryClear)
                                .size(px(13.0))
                                .color(close_fg),
                        ),
                ),
        );

        let weak_tray_scrub = cx.entity().downgrade();
        // Progress section: 0.1s precision slider + tabular time row.
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    ThemedScrubBar::new("tray-scrub", pct, slider_track, primary_blue)
                        .heights(3.0, 4.0, 14.0)
                        .disabled(!can_seek)
                        .on_scrub(move |next_pct, committed, _, app| {
                            let _ = weak_tray_scrub.update(app, |this, cx| {
                                let secs = (((next_pct / 100.0) * duration) * 10.0).round() / 10.0;
                                this.seek_draft_seconds = secs;
                                this.seeking = !committed;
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
                        .text_color(muted_color)
                        .child(format_time_mm_ss(shown_secs))
                        .child(format_time_mm_ss(duration)),
                ),
        );

        let play_disabled = self.state.track.is_none() || self.state.is_loading;
        let mut play_btn = div()
            .id("tray-play")
            .size(px(36.0))
            .rounded(px(if is_rhine { 2.0 } else { 999.0 }))
            .bg(primary_blue)
            .flex()
            .items_center()
            .justify_center()
            .child(ThemeIcon::new(play_icon).size(px(16.0)).color(play_icon_fg));
        if play_disabled {
            play_btn = play_btn.opacity(0.45);
        } else {
            play_btn = play_btn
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
                                .h(px(30.0))
                                .px(px(11.0))
                                .rounded(px(small_radius))
                                .bg(nav_bg)
                                .border_1()
                                .border_color(border_color)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text_color)
                                .cursor_pointer()
                                .hover(move |s| s.bg(nav_hover_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.emit_navigate(TrayNavigationTarget::Local);
                                    cx.notify();
                                }))
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::NavigationHome)
                                        .size(px(14.0))
                                        .color(text_color),
                                )
                                .child("本地"),
                        )
                        .child(
                            div()
                                .id("tray-nav-streaming")
                                .h(px(30.0))
                                .px(px(11.0))
                                .rounded(px(small_radius))
                                .bg(nav_bg)
                                .border_1()
                                .border_color(border_color)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text_color)
                                .cursor_pointer()
                                .hover(move |s| s.bg(nav_hover_bg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.emit_navigate(TrayNavigationTarget::Streaming);
                                    cx.notify();
                                }))
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::NavigationStreaming)
                                        .size(px(14.0))
                                        .color(text_color),
                                )
                                .child("流媒体"),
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
                                .size(px(30.0))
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
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackPrevious)
                                        .size(px(15.0))
                                        .color(text_color),
                                ),
                        )
                        .child(play_btn)
                        .child(
                            div()
                                .id("tray-next")
                                .size(px(30.0))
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
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackNext)
                                        .size(px(15.0))
                                        .color(text_color),
                                ),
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
}
