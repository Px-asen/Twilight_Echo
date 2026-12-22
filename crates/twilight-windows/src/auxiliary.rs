//! Auxiliary windows & renderer-free Afterglow lifecycle:
//! - [`DspEditorWindow`]: external VST3/CLAP plugin GUI host window (`min(1120,w)×min(800,h)`).
//! - [`AfterglowCoordinator`]: drops all GPUI windows to shed 100% GPU swapchains/atlases to
//!   `<15MB` RAM while preserving `AfterglowAnchorWindow`, `WindowsSmtcService`, global media/restore
//!   hotkeys (`Ctrl+Shift+E`), and `6s` post-stop auto-restore.

use crate::common::{LogicalRect, MiniPlayerCommand, css_to_hsla};

#[path = "dsp_editor.rs"]
pub mod dsp_editor;
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, DisplayId, FontWeight, Pixels, Render, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, px, size,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use twilight_ui::{ActiveLocaleState, l};
use twilight_win32::afterglow::{
    AFTERGLOW_RESTORE_ACCELERATORS, AFTERGLOW_RESTORE_READY_TIMEOUT_MS,
    AFTERGLOW_WINDOWED_AUTO_RESTORE_DELAY_MS, AfterglowAutoRestoreGuard,
    AfterglowEntryMode, AfterglowModePhase, AfterglowTransportCommand,
    register_afterglow_restore_fallback_hotkey,
};
use twilight_win32::hotkeys::{
    GlobalHotkeyManager, HotkeyTriggerEvent, PlayerShortcutAction, ShortcutDefinition,
};
use twilight_win32::smtc::{SmtcEvent, WindowsSmtcService};
#[cfg(windows)]
use twilight_win32::afterglow::{AfterglowAnchorWindow,AnchorWindowEvent};

#[cfg(target_os = "windows")]
use crate::common::extract_win32_hwnd;
#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{HWND, RECT};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetWindowLongPtrW, HWND_TOP, IsWindow, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SetParent, SetWindowLongPtrW, SetWindowPos, WS_CAPTION,
    WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_POPUP, WS_THICKFRAME, WS_VISIBLE,
};

pub const DSP_EDITOR_WINDOW_NAME: &str = "twilight-dsp-editor";
pub const DSP_EDITOR_TITLE: &str = "DSP · Twilight Echo";
pub const DSP_EDITOR_MAX_WIDTH: i32 = 1120;
pub const DSP_EDITOR_MAX_HEIGHT: i32 = 800;
pub const DSP_EDITOR_MIN_WIDTH: i32 = 600;
pub const DSP_EDITOR_MIN_HEIGHT: i32 = 480;
pub const DSP_EDITOR_BACKGROUND_HEX: &str = "#202024";

const AFTERGLOW_MEDIA_KEYS: [(&str, PlayerShortcutAction, &str, &str); 4] = [
    (
        "MediaPlayPause",
        PlayerShortcutAction::PlayPause,
        "播放/暂停",
        "Play / Pause",
    ),
    (
        "MediaPreviousTrack",
        PlayerShortcutAction::Previous,
        "上一首",
        "Previous track",
    ),
    (
        "MediaNextTrack",
        PlayerShortcutAction::Next,
        "下一首",
        "Next track",
    ),
    (
        "MediaStop",
        PlayerShortcutAction::Custom(0xB2),
        "停止",
        "Stop",
    ),
];

/// Computes exact `DspEditorWindow` bounds matching `dspEditorWindowOptions(workArea)`.
pub fn dsp_editor_window_bounds(work_area: LogicalRect) -> (LogicalRect, (i32, i32)) {
    let width = DSP_EDITOR_MAX_WIDTH.min(work_area.width.max(1));
    let height = DSP_EDITOR_MAX_HEIGHT.min(work_area.height.max(1));
    let x = work_area.x + (work_area.width - width) / 2;
    let y = work_area.y + (work_area.height - height) / 2;
    let min_w = DSP_EDITOR_MIN_WIDTH.min(width);
    let min_h = DSP_EDITOR_MIN_HEIGHT.min(height);
    (LogicalRect::new(x, y, width, height), (min_w, min_h))
}

/// Checks if a URL + frame name matches an external DSP editor child window open request.
pub fn is_dsp_editor_window_request(url: &str, frame_name: &str) -> bool {
    url == "about:blank" && frame_name == DSP_EDITOR_WINDOW_NAME
}

/// Resolves which window (`editor` if alive and currently focused, else `owner`) handles global input.
pub fn dsp_editor_interaction_window(
    owner_id: usize,
    editor_id: Option<(usize, bool)>,
    focused_id: Option<usize>,
) -> usize {
    if let Some((ed_id, alive)) = editor_id
        && alive
        && focused_id == Some(ed_id)
    {
        ed_id
    } else {
        owner_id
    }
}

/// Native VST3/CLAP plugin metadata attached inside `DspEditorWindow`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachedDspPluginInfo {
    pub plugin_id: String,
    pub plugin_name: String,
    pub node_id: String,
    #[serde(default)]
    pub child_hwnd_raw: isize,
    #[serde(default)]
    pub preferred_width: Option<i32>,
    #[serde(default)]
    pub preferred_height: Option<i32>,
    #[serde(default)]
    pub can_resize: bool,
    #[serde(default)]
    pub error_message: Option<String>,
}

/// Computes `WindowOptions` sized from a VST3 plugin's physical `ViewRect` and DPI `scale_factor`.
pub fn dsp_editor_window_options_for_plugin(
    work_area: LogicalRect,
    display_id: Option<DisplayId>,
    scale_factor: f32,
    plugin_physical_size: Option<(i32, i32)>,
    can_resize: bool,
    title: Option<&str>,
) -> WindowOptions {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor.max(0.5)
    } else {
        1.0
    };
    let max_w = work_area.width.max(1);
    let max_h = work_area.height.max(1);
    let (bounds, min_size) = if let Some((phys_w, phys_h)) = plugin_physical_size {
        let logical_w = ((phys_w.max(1) as f32) / scale).round().max(1.0) as i32;
        let logical_h = ((phys_h.max(1) as f32) / scale).round().max(1.0) as i32;
        let width = logical_w.min(max_w).max(1);
        let height = logical_h.min(max_h).max(1);
        let x = work_area.x + (work_area.width - width) / 2;
        let y = work_area.y + (work_area.height - height) / 2;
        let min_sz = if can_resize {
            (320.min(width), 240.min(height))
        } else {
            (width, height)
        };
        (LogicalRect::new(x, y, width, height), min_sz)
    } else {
        dsp_editor_window_bounds(work_area)
    };

    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds.to_gpui_bounds())),
        titlebar: Some(TitlebarOptions {
            title: Some(title.unwrap_or(DSP_EDITOR_TITLE).to_string().into()),
            appears_transparent: false,
            traffic_light_position: None,
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: can_resize,
        is_minimizable: true,
        display_id,
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some(DSP_EDITOR_WINDOW_NAME.to_string()),
        window_min_size: Some(size(px(min_size.0 as f32), px(min_size.1 as f32))),
        ..Default::default()
    }
}

/// GPUI framed container window for external native VST3 / CLAP DSP plugin GUIs.
pub struct DspEditorWindow {
    pub work_area: LogicalRect,
    pub attached_plugin: Option<AttachedDspPluginInfo>,
    #[cfg(target_os = "windows")]
    reparented_child_hwnd: isize,
    last_child_size: (i32, i32),
    pub on_resize: Option<Arc<dyn Fn(i32, i32) + Send + Sync>>,
    pub on_close: Option<Arc<dyn Fn() + Send + Sync>>,
    close_notified: Arc<AtomicBool>,
}

impl DspEditorWindow {
    pub fn new(work_area: LogicalRect, plugin: Option<AttachedDspPluginInfo>) -> Self {
        Self {
            work_area,
            attached_plugin: plugin,
            #[cfg(target_os = "windows")]
            reparented_child_hwnd: 0,
            last_child_size: (0, 0),
            on_resize: None,
            on_close: None,
            close_notified: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Standard framed child `WindowOptions` (`min(1120,w)×min(800,h)`, `#202024`).
    pub fn window_options(work_area: LogicalRect) -> WindowOptions {
        let (bounds, (min_w, min_h)) = dsp_editor_window_bounds(work_area);
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds.to_gpui_bounds())),
            titlebar: Some(TitlebarOptions {
                title: Some(DSP_EDITOR_TITLE.into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_movable: true,
            is_resizable: true,
            is_minimizable: true,
            app_id: Some(DSP_EDITOR_WINDOW_NAME.to_string()),
            window_min_size: Some(size(px(min_w as f32), px(min_h as f32))),
            ..Default::default()
        }
    }

    pub fn attach_native_child(&mut self, info: AttachedDspPluginInfo) {
        #[cfg(target_os = "windows")]
        {
            if self.reparented_child_hwnd != 0
                && self.reparented_child_hwnd != info.child_hwnd_raw
            {
                let old_child = HWND(self.reparented_child_hwnd as *mut c_void);
                unsafe {
                    if IsWindow(Some(old_child)).as_bool() {
                        let _ = SetParent(old_child, None);
                    }
                }
            }
            if self.reparented_child_hwnd != info.child_hwnd_raw {
                self.reparented_child_hwnd = 0;
            }
        }
        self.attached_plugin = Some(info);
        self.last_child_size = (0, 0);
    }

    /// Resizes the host GPUI window to match a plugin's `IPlugFrame::resizeView` request
    /// without firing a redundant `on_resize` echo back to the plugin.
    pub fn resize_host_for_plugin(&mut self, window: &mut Window, phys_w: i32, phys_h: i32) {
        let pw = phys_w.max(1);
        let ph = phys_h.max(1);
        let scale = window.scale_factor().max(0.5);
        let logical_w = (pw as f32 / scale).round().max(1.0);
        let logical_h = (ph as f32 / scale).round().max(1.0);
        self.last_child_size = (pw, ph);
        window.resize(size(px(logical_w), px(logical_h)));
    }

    /// Reparents and resizes an external VST3/CLAP child `HWND` into this GPUI host window.
    #[cfg(target_os = "windows")]
    pub fn sync_native_child_hwnd(&mut self, window: &Window) {
        let Some(host_hwnd) = extract_win32_hwnd(window) else {
            return;
        };
        let b: Bounds<Pixels> = window.bounds();
        self.sync_native_child_to_host_hwnd(
            host_hwnd.0 as isize,
            (f32::from(b.size.width), f32::from(b.size.height)),
            window.scale_factor(),
        );
    }

    /// Reparents and resizes an external VST3/CLAP child `HWND` into an explicit Win32 host `HWND`.
    #[cfg(target_os = "windows")]
    pub fn sync_native_child_to_host_hwnd(
        &mut self,
        host_hwnd_raw: isize,
        fallback_logical_size: (f32, f32),
        scale_factor: f32,
    ) {
        if host_hwnd_raw == 0 {
            return;
        }
        let host_hwnd = HWND(host_hwnd_raw as *mut c_void);
        if host_hwnd.is_invalid() || unsafe { !IsWindow(Some(host_hwnd)).as_bool() } {
            return;
        }
        let Some(info) = &self.attached_plugin else {
            return;
        };
        if info.child_hwnd_raw == 0 {
            return;
        }
        let child = HWND(info.child_hwnd_raw as *mut c_void);
        if child.is_invalid() || unsafe { !IsWindow(Some(child)).as_bool() } {
            return;
        }
        let mut reparented = false;
        if self.reparented_child_hwnd != info.child_hwnd_raw {
            let host_style = unsafe { GetWindowLongPtrW(host_hwnd, GWL_STYLE) } as u32;
            if (host_style & WS_CLIPCHILDREN.0) == 0 {
                unsafe {
                    SetWindowLongPtrW(
                        host_hwnd,
                        GWL_STYLE,
                        (host_style | WS_CLIPCHILDREN.0) as isize,
                    );
                }
            }
            let style = unsafe { GetWindowLongPtrW(child, GWL_STYLE) } as u32;
            let next_style = (style & !(WS_POPUP.0 | WS_CAPTION.0 | WS_THICKFRAME.0))
                | WS_CHILD.0
                | WS_VISIBLE.0
                | WS_CLIPSIBLINGS.0;
            unsafe {
                SetWindowLongPtrW(child, GWL_STYLE, next_style as isize);
                let _ = SetParent(child, Some(host_hwnd));
            }
            self.reparented_child_hwnd = info.child_hwnd_raw;
            self.last_child_size = (0, 0);
            reparented = true;
        }
        let mut rect = RECT::default();
        let got_rect = unsafe { GetClientRect(host_hwnd, &mut rect).is_ok() };
        let (w, h) = if got_rect && rect.right > rect.left && rect.bottom > rect.top {
            ((rect.right - rect.left).max(1), (rect.bottom - rect.top).max(1))
        } else {
            let sf = scale_factor.max(0.5);
            (
                (fallback_logical_size.0 * sf).round().max(1.0) as i32,
                (fallback_logical_size.1 * sf).round().max(1.0) as i32,
            )
        };
        if reparented || (w, h) != self.last_child_size {
            unsafe {
                let _ = SetWindowPos(
                    child,
                    Some(HWND_TOP),
                    0,
                    0,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
            }
            self.last_child_size = (w, h);
            if let Some(cb) = &self.on_resize {
                cb(w, h);
            }
        }
    }
}

impl Drop for DspEditorWindow {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if self.reparented_child_hwnd != 0 {
            let child = HWND(self.reparented_child_hwnd as *mut c_void);
            unsafe {
                if IsWindow(Some(child)).as_bool() {
                    let _ = SetParent(child, None);
                }
            }
            self.reparented_child_hwnd = 0;
        }
        if !self.close_notified.swap(true, Ordering::AcqRel)
            && let Some(cb) = &self.on_close
        {
            cb();
        }
    }
}

impl Render for DspEditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "windows")]
        self.sync_native_child_hwnd(window);
        let _ = window;
        let locale = ActiveLocaleState::current(cx);

        let bg = css_to_hsla(DSP_EDITOR_BACKGROUND_HEX, 1.0);
        let fg = css_to_hsla("#e4e4e7", 1.0);
        let muted = css_to_hsla("#a1a1aa", 1.0);

        let heading = self
            .attached_plugin
            .as_ref()
            .map(|p| format!("{} ({})", p.plugin_name, p.node_id))
            .unwrap_or_else(|| "VST3 / CLAP Native DSP Editor Host".to_string());

        let subtitle = match &self.attached_plugin {
            Some(p) if p.error_message.as_ref().is_some_and(|e| !e.trim().is_empty()) => {
                p.error_message.clone().unwrap_or_default()
            }
            Some(p) if p.child_hwnd_raw != 0 => {
                if locale.is_en() {
                    format!(
                        "Native plugin editor embedded in host window (HWND 0x{:X})",
                        p.child_hwnd_raw
                    )
                } else {
                    format!("原生插件界面已嵌入宿主窗口 (HWND 0x{:X})", p.child_hwnd_raw)
                }
            }
            Some(_) => l(
                locale,
                "等待原生插件 HWND 就绪…",
                "Waiting for native plugin HWND…",
            )
            .to_string(),
            None => l(locale, "未挂载插件编辑器", "No plugin editor attached").to_string(),
        };

        div()
            .size_full()
            .bg(bg)
            .text_color(fg)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading),
            )
            .child(div().text_size(px(12.0)).text_color(muted).child(subtitle))
    }
}

/// Companion-window state preserved across an Afterglow GPU-unload cycle (`AfterglowModeService.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AfterglowSecondaryWindowMemory {
    pub mini_player_was_open: bool,
    pub desktop_lyrics_was_visible: bool,
    pub dynamic_island_was_open: bool,
}

/// Diagnostic snapshot exposed to UI settings & Tray status (`AfterglowModeStatus`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AfterglowStatus {
    pub phase: AfterglowModePhase,
    pub active: bool,
    pub entry_mode: Option<AfterglowEntryMode>,
    pub restore_accelerator: String,
    pub anchor_hwnd_active: bool,
    pub windowed_queue: bool,
    pub error: Option<String>,
}

/// Lifecycle hooks decoupling `AfterglowCoordinator` from concrete M4 `twilight-app` window handles.
#[derive(Clone, Default)]
pub struct AfterglowHooks {
    /// Drops ALL active GPUI windows (`main`, `mini_player`, `desktop_lyrics`,
    /// `dynamic_island`, `dsp_editor`) so D3D11 swapchains and glyph/texture atlases drop to `<15MB`.
    pub on_drop_all_gpui_windows: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Recreates primary/companion GPUI windows when exiting Afterglow; returns new primary `HWND` raw handle.
    pub on_restore_gpui_windows:
        Option<Arc<dyn Fn(AfterglowSecondaryWindowMemory) -> isize + Send + Sync>>,
    /// Dispatches transport command to `AppCore` (`twilight-core`) while renderer windows are destroyed.
    pub on_transport: Option<Arc<dyn Fn(AfterglowTransportCommand) + Send + Sync>>,
}

/// Native Afterglow lifecycle coordinator managing:
/// 1. Dropping all GPUI windows & swapchains (`on_drop_all_gpui_windows`)
/// 2. Spawning `<15MB` `AfterglowAnchorWindow` (`-32000,-32000`) + rebinding `WindowsSmtcService`
/// 3. Fallback `Ctrl+Shift+E` restore hotkey + 4 hardware media keys
/// 4. Windowed-queue `6,000 ms` post-stop auto-restore (`AfterglowAutoRestoreGuard`)
/// 5. `15,000 ms` restore readiness timeout guard & SMTC HWND handback
pub struct AfterglowCoordinator {
    pub phase: AfterglowModePhase,
    pub entry_mode: Option<AfterglowEntryMode>,
    pub restore_accelerator: String,
    pub error: Option<String>,
    pub memory: AfterglowSecondaryWindowMemory,
    pub windowed_queue: bool,
    #[cfg(windows)]
    pub anchor: Option<AfterglowAnchorWindow>,
    media_hotkeys: GlobalHotkeyManager,
    pub fallback_hotkeys: GlobalHotkeyManager,
    pub auto_restore_guard: AfterglowAutoRestoreGuard,
    restore_started_at: Option<Instant>,
    hooks: AfterglowHooks,
}

impl AfterglowCoordinator {
    pub fn new(hooks: AfterglowHooks) -> Self {
        Self {
            phase: AfterglowModePhase::Inactive,
            entry_mode: None,
            restore_accelerator: AFTERGLOW_RESTORE_ACCELERATORS[0].to_string(),
            error: None,
            memory: AfterglowSecondaryWindowMemory::default(),
            windowed_queue: false,
            #[cfg(windows)]
            anchor: None,
            media_hotkeys: GlobalHotkeyManager::new(),
            fallback_hotkeys: GlobalHotkeyManager::new(),
            auto_restore_guard: AfterglowAutoRestoreGuard::default(),
            restore_started_at: None,
            hooks,
        }
    }

    pub fn is_active(&self) -> bool {
        self.phase != AfterglowModePhase::Inactive
    }

    pub fn status(&self) -> AfterglowStatus {
        AfterglowStatus {
            phase: self.phase,
            active: self.is_active(),
            entry_mode: self.entry_mode,
            restore_accelerator: self.restore_accelerator.clone(),
            #[cfg(windows)]
            anchor_hwnd_active: self.anchor.as_ref().and_then(|a| a.hwnd()).is_some(),
            #[cfg(unix)]
            anchor_hwnd_active: false,
            windowed_queue: self.windowed_queue,
            error: self.error.clone(),
        }
    }

    /// Enters Afterglow mode:
    /// 1. Spawns off-screen `AfterglowAnchorWindow` (`show_in_taskbar` when `Minimize`)
    /// 2. Rebinds active `WindowsSmtcService` to anchor HWND (preserving OS media controls)
    /// 3. Registers fallback `Ctrl+Shift+E` restore accelerator & media keys
    /// 4. Drops all GPUI windows via `on_drop_all_gpui_windows`
    pub fn enter(
        &mut self,
        entry_mode: AfterglowEntryMode,
        memory: AfterglowSecondaryWindowMemory,
        windowed_queue: bool,
        smtc: Option<&WindowsSmtcService>,
    ) -> AfterglowStatus {
        if self.phase != AfterglowModePhase::Inactive {
            return self.status();
        }
        self.phase = AfterglowModePhase::Entering;
        self.entry_mode = Some(entry_mode);
        self.memory = memory;
        self.windowed_queue = windowed_queue;
        self.error = None;
        self.auto_restore_guard.on_playback_active();

        #[cfg(windows)]
        let show_in_taskbar = entry_mode == AfterglowEntryMode::Minimize;
        #[cfg(windows)]
        let anchor = match AfterglowAnchorWindow::spawn(show_in_taskbar) {
            Ok(a) => a,
            Err(err) => {
                self.phase = AfterglowModePhase::Inactive;
                self.entry_mode = None;
                self.error = Some(err.to_string());
                return self.status();
            }
        };

        #[cfg(windows)]
        if let Some(smtc_service) = smtc
            && let Some(hwnd) = anchor.hwnd()
        {
            if smtc_service.status().active {
                if let Err(err) = smtc_service.rebind_hwnd(Some(hwnd)) {
                    tracing::warn!(error = %err, "SMTC rebind to AfterglowAnchorWindow failed");
                }
            } else if let Err(err) = smtc_service.start(Some(hwnd)) {
                tracing::warn!(error = %err, "SMTC start on AfterglowAnchorWindow failed");
            }
        }

        self.restore_accelerator.clear();
        if let Ok(chosen) = register_afterglow_restore_fallback_hotkey(
            &self.fallback_hotkeys,
            &AFTERGLOW_RESTORE_ACCELERATORS,
        ) {
            self.restore_accelerator = chosen;
        }
        #[cfg(unix)]
        if self.restore_accelerator.is_empty() {
            self.phase = AfterglowModePhase::Inactive;
            self.entry_mode = None;
            self.error = Some("afterglow_restore_shortcut_unavailable".into());
            return self.status();
        }
        if !smtc.is_some_and(|service|service.status().active) {self.register_media_fallback_keys();}
        #[cfg(windows)]
        {self.anchor = Some(anchor);}
        if let Some(drop_cb) = &self.hooks.on_drop_all_gpui_windows {
            drop_cb();
        }
        self.phase = AfterglowModePhase::Active;
        self.status()
    }

    /// Exits Afterglow mode, restores GPUI windows, rebinds SMTC back to the primary GPUI HWND,
    /// unregisters fallback hotkeys, and destroys the anchor window.
    pub fn restore(
        &mut self,
        primary_gpui_hwnd_override: isize,
        smtc: Option<&WindowsSmtcService>,
    ) -> AfterglowStatus {
        if self.phase == AfterglowModePhase::Inactive {
            return self.status();
        }
        self.phase = AfterglowModePhase::Restoring;
        self.restore_started_at = Some(Instant::now());
        self.auto_restore_guard.on_playback_active();

        let restored_hwnd_raw = if primary_gpui_hwnd_override != 0 {
            primary_gpui_hwnd_override
        } else if let Some(restore_cb) = &self.hooks.on_restore_gpui_windows {
            restore_cb(self.memory)
        } else {
            0
        };

        #[cfg(target_os = "windows")]
        if let Some(smtc_service) = smtc
            && restored_hwnd_raw != 0
            && smtc_service.status().active
        {
            let hwnd = HWND(restored_hwnd_raw as *mut c_void);
            if let Err(err) = smtc_service.rebind_hwnd(Some(hwnd)) {
                tracing::warn!(error = %err, "SMTC rebind back to restored GPUI HWND failed");
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = (smtc, restored_hwnd_raw);

        self.fallback_hotkeys.stop();
        self.media_hotkeys.stop();
        #[cfg(windows)]
        if let Some(anchor) = self.anchor.take() {
            anchor.destroy();
        }
        self.phase = AfterglowModePhase::Inactive;
        self.entry_mode = None;
        self.restore_started_at = None;
        self.status()
    }

    /// Drains anchor HWND events, fallback hotkeys, SMTC transport commands, and `6s` windowed
    /// stop auto-restore timer. Returns `true` when Afterglow initiated a restore.
    pub fn poll(&mut self, playback_is_playing: bool, smtc: Option<&WindowsSmtcService>) -> bool {
        if self.phase == AfterglowModePhase::Restoring
            && let Some(started) = self.restore_started_at
            && Instant::now().duration_since(started)
                >= Duration::from_millis(AFTERGLOW_RESTORE_READY_TIMEOUT_MS)
        {
            self.error = Some("afterglow_restore_ready_timeout".into());
        }

        if self.phase != AfterglowModePhase::Active {
            return false;
        }

        if self.windowed_queue {
            if playback_is_playing {
                self.auto_restore_guard.on_playback_active();
            } else {
                self.auto_restore_guard
                    .on_playback_stopped(Duration::from_millis(
                        AFTERGLOW_WINDOWED_AUTO_RESTORE_DELAY_MS,
                    ));
            }
            if self.auto_restore_guard.poll_should_restore() {
                self.restore(0, smtc);
                return true;
            }
        }

        let mut wants_restore = false;
        let mut dispatched_cmds = Vec::new();

        #[cfg(windows)]
        if let Some(anchor) = &self.anchor {
            while let Ok(ev) = anchor.events().try_recv() {
                match ev {
                    AnchorWindowEvent::RestoreRequested => wants_restore = true,
                    AnchorWindowEvent::Taskbar(event) => {
                        use twilight_win32::taskbar::{TaskbarEvent, ThumbbarCommand};
                        match event {
                            TaskbarEvent::Command(ThumbbarCommand::Previous) => {
                                dispatched_cmds.push(AfterglowTransportCommand::Previous)
                            }
                            TaskbarEvent::Command(ThumbbarCommand::Next) => {
                                dispatched_cmds.push(AfterglowTransportCommand::Next)
                            }
                            TaskbarEvent::Command(ThumbbarCommand::TogglePlay) => {
                                dispatched_cmds.push(AfterglowTransportCommand::TogglePlay)
                            }
                            TaskbarEvent::Command(ThumbbarCommand::ToggleFavorite) => {
                                wants_restore = true
                            }
                            TaskbarEvent::Created | TaskbarEvent::BrowserHistory { .. } => {}
                        }
                    }
                }
            }
        }

        for hev in self.fallback_hotkeys.events().try_iter().chain(self.media_hotkeys.events().try_iter()) {
            let HotkeyTriggerEvent { action, .. } = hev;
            if action == PlayerShortcutAction::RestoreAfterglow {
                wants_restore = true;
            } else if let Some(cmd) = transport_for_shortcut_action(action) {
                dispatched_cmds.push(cmd);
            }
        }

        for cmd in dispatched_cmds {
            if let Some(cb) = &self.hooks.on_transport {
                cb(cmd);
            }
        }

        if wants_restore {
            self.restore(0, smtc);
            return true;
        }
        false
    }

    fn register_media_fallback_keys(&self) {
        let locale = twilight_win32::locale::active_locale();
        let defs: Vec<ShortcutDefinition> = AFTERGLOW_MEDIA_KEYS
            .iter()
            .enumerate()
            .map(|(i, (accel, action, zh, en))| ShortcutDefinition {
                id: format!("afterglow-media-{i}"),
                accelerator: (*accel).to_string(),
                action: *action,
                label: locale.pick(zh, en).to_string(),
                enabled: true,
            })
            .collect();
        let _ = self.media_hotkeys.register_shortcuts(defs, true);
    }
}

impl Drop for AfterglowCoordinator {
    fn drop(&mut self) {
        self.fallback_hotkeys.stop();
        self.media_hotkeys.stop();
        #[cfg(windows)]
        if let Some(anchor) = self.anchor.take() {
            anchor.destroy();
        }
    }
}

/// Maps `twilight_win32` hotkey actions to `AfterglowTransportCommand`.
pub fn transport_for_shortcut_action(
    action: PlayerShortcutAction,
) -> Option<AfterglowTransportCommand> {
    match action {
        PlayerShortcutAction::PlayPause => Some(AfterglowTransportCommand::TogglePlay),
        PlayerShortcutAction::Previous => Some(AfterglowTransportCommand::Previous),
        PlayerShortcutAction::Next => Some(AfterglowTransportCommand::Next),
        PlayerShortcutAction::Pause => Some(AfterglowTransportCommand::Pause),
        PlayerShortcutAction::Custom(0xB2) => Some(AfterglowTransportCommand::Stop),
        PlayerShortcutAction::VolumeUp => {
            Some(AfterglowTransportCommand::VolumeStep { delta: 0.05 })
        }
        PlayerShortcutAction::VolumeDown => {
            Some(AfterglowTransportCommand::VolumeStep { delta: -0.05 })
        }
        _ => None,
    }
}

/// Helper converting `AfterglowTransportCommand` into shared [`MiniPlayerCommand`] where applicable.
pub fn to_mini_player_command(cmd: AfterglowTransportCommand) -> Option<MiniPlayerCommand> {
    match cmd {
        AfterglowTransportCommand::TogglePlay => Some(MiniPlayerCommand::TogglePlay),
        AfterglowTransportCommand::Previous => Some(MiniPlayerCommand::Previous),
        AfterglowTransportCommand::Next => Some(MiniPlayerCommand::Next),
        AfterglowTransportCommand::Pause => Some(MiniPlayerCommand::Pause),
        AfterglowTransportCommand::Play => Some(MiniPlayerCommand::Play),
        _ => None,
    }
}

/// Unused marker referencing `SmtcEvent` / `App` cleanly for external callers wiring SMTC streams.
#[inline]
pub fn _auxiliary_markers(_: Option<SmtcEvent>, _: Option<&App>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use twilight_win32::smtc::SmtcUpdate;

    #[test]
    fn dsp_editor_bounds_and_interaction_window() {
        let large = LogicalRect::new(0, 0, 1920, 1040);
        let (bounds, (min_w, min_h)) = dsp_editor_window_bounds(large);
        assert_eq!(bounds.width, 1120);
        assert_eq!(bounds.height, 800);
        assert_eq!(min_w, 600);
        assert_eq!(min_h, 480);

        let small = LogicalRect::new(0, 0, 800, 600);
        let (sb, (smin_w, smin_h)) = dsp_editor_window_bounds(small);
        assert_eq!(sb.width, 800);
        assert_eq!(sb.height, 600);
        assert_eq!(smin_w, 600);
        assert_eq!(smin_h, 480);

        assert!(is_dsp_editor_window_request(
            "about:blank",
            DSP_EDITOR_WINDOW_NAME
        ));
        assert_eq!(
            dsp_editor_interaction_window(10, Some((20, true)), Some(20)),
            20
        );
        assert_eq!(
            dsp_editor_interaction_window(10, Some((20, false)), Some(20)),
            10
        );
    }

    #[cfg(windows)]
    #[test]
    fn afterglow_coordinator_drops_windows_spawns_anchor_binds_smtc_and_auto_restores() {
        let dropped = Arc::new(AtomicBool::new(false));
        let restored = Arc::new(AtomicBool::new(false));
        let d_flag = dropped.clone();
        let r_flag = restored.clone();

        let smtc = WindowsSmtcService::with_default_identity();
        let mut coord = AfterglowCoordinator::new(AfterglowHooks {
            on_drop_all_gpui_windows: Some(Arc::new(move || {
                d_flag.store(true, Ordering::Release);
            })),
            on_restore_gpui_windows: Some(Arc::new(move |_| {
                r_flag.store(true, Ordering::Release);
                0
            })),
            on_transport: None,
        });

        let status = coord.enter(
            AfterglowEntryMode::Hide,
            AfterglowSecondaryWindowMemory {
                mini_player_was_open: true,
                desktop_lyrics_was_visible: true,
                ..Default::default()
            },
            true,
            Some(&smtc),
        );
        assert_eq!(status.phase, AfterglowModePhase::Active);
        assert!(status.active);
        assert!(status.anchor_hwnd_active);
        assert!(dropped.load(Ordering::Acquire));
        assert!(smtc.status().active);
        assert!(smtc.update(SmtcUpdate {
            enabled: true,
            has_track: true,
            is_playing: true,
            title: "Afterglow M3 Track".into(),
            artist: "Twilight Echo".into(),
            duration_seconds: 180.0,
            ..Default::default()
        }));

        // Verify 6s windowed stop auto-restore timing logic using guard directly + coordinator poll.
        coord
            .auto_restore_guard
            .on_playback_stopped(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(35));
        assert!(coord.poll(false, Some(&smtc)));
        assert_eq!(coord.phase, AfterglowModePhase::Inactive);
        assert!(restored.load(Ordering::Acquire));
        assert!(coord.anchor.is_none());

        smtc.stop();
    }
}
