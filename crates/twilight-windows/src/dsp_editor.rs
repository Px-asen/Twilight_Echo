//! Detached GPUI DSP workspace window helpers, Electron-parity placeholder copy,
//! and Win32 restore / focus / close utilities.
//!
//! Note: Native VST3/CLAP `IPlugView` child-HWND embedding continues to live on
//! [`super::DspEditorWindow`] in `auxiliary.rs` so M1-C remains decoupled.

use super::{
    DSP_EDITOR_BACKGROUND_HEX, DSP_EDITOR_TITLE, DSP_EDITOR_WINDOW_NAME, dsp_editor_window_bounds,
};
use crate::common::{LogicalRect, css_to_hsla};
use gpui::{
    DisplayId, Hsla, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, px, size,
};

#[cfg(target_os = "windows")]
use crate::common::extract_win32_hwnd;
#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, IsWindow, IsWindowVisible, PostMessageW, SW_RESTORE, SW_SHOW, ShowWindow, WM_CLOSE,
};

/// Electron-parity placeholder copy displayed in the main window while the DSP workspace
/// is hosted inside the detached secondary window (`AudioWorkspace.vue:220-228`).
pub const DETACHED_PLACEHOLDER_TITLE: &str = "DSP 工作台已在独立窗口中打开";
pub const DETACHED_PLACEHOLDER_BODY: &str =
    "草稿、试听与监测都在独立窗口中继续运行；收回后保持不变。";
pub const DETACHED_PLACEHOLDER_FOCUS_LABEL: &str = "显示窗口";
pub const DETACHED_PLACEHOLDER_DOCK_LABEL: &str = "收回主窗口";
pub const DETACHED_HEADER_DOCK_LABEL: &str = "❐  收回";
pub const DETACHED_HEADER_POPOUT_LABEL: &str = "❐  弹出窗口";

/// Localized detached-DSP placeholder title (`AudioWorkspace.vue:220-228`).
pub const fn detached_placeholder_title(locale: twilight_ui::UiLocale) -> &'static str {
    twilight_ui::l(
        locale,
        DETACHED_PLACEHOLDER_TITLE,
        "DSP workspace is open in a separate window",
    )
}

/// Localized detached-DSP placeholder body copy.
pub const fn detached_placeholder_body(locale: twilight_ui::UiLocale) -> &'static str {
    twilight_ui::l(
        locale,
        DETACHED_PLACEHOLDER_BODY,
        "Drafts, auditioning, and meters keep running in the detached window and remain intact when docked back.",
    )
}

/// Localized detached-DSP placeholder "show window" button label.
pub const fn detached_placeholder_focus_label(locale: twilight_ui::UiLocale) -> &'static str {
    twilight_ui::l(locale, DETACHED_PLACEHOLDER_FOCUS_LABEL, "Show Window")
}

/// Localized detached-DSP placeholder "dock back" button label.
pub const fn detached_placeholder_dock_label(locale: twilight_ui::UiLocale) -> &'static str {
    twilight_ui::l(
        locale,
        DETACHED_PLACEHOLDER_DOCK_LABEL,
        "Dock to Main Window",
    )
}

/// Localized detached-DSP header "dock" button label.
pub const fn detached_header_dock_label(locale: twilight_ui::UiLocale) -> &'static str {
    twilight_ui::l(locale, DETACHED_HEADER_DOCK_LABEL, "❐  Dock")
}

/// Localized detached-DSP header "pop out" button label.
pub const fn detached_header_popout_label(locale: twilight_ui::UiLocale) -> &'static str {
    twilight_ui::l(locale, DETACHED_HEADER_POPOUT_LABEL, "❐  Pop Out")
}

/// Fallback opaque dark background color (`#202024`) matching Electron `dspEditorWindowOptions`.
pub fn detached_dsp_fallback_bg() -> Hsla {
    css_to_hsla(DSP_EDITOR_BACKGROUND_HEX, 1.0)
}

/// Constructs `WindowOptions` for the detached GPUI DSP workspace window matching
/// Electron `dspEditorWindowOptions(workArea)`:
/// - `width = min(1120, workArea.width)`, `height = min(800, workArea.height)`, centered
/// - `minWidth = min(600, width)`, `minHeight = min(480, height)`
/// - framed native titlebar `"DSP · Twilight Echo"`, `app_id = "twilight-dsp-editor"`, `Opaque`
pub fn detached_dsp_window_options(work_area: LogicalRect) -> WindowOptions {
    detached_dsp_window_options_with_display(work_area, None)
}

/// Same as [`detached_dsp_window_options`], pinning the initial target [`DisplayId`] when known.
pub fn detached_dsp_window_options_with_display(
    work_area: LogicalRect,
    display_id: Option<DisplayId>,
) -> WindowOptions {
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
        display_id,
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some(DSP_EDITOR_WINDOW_NAME.to_string()),
        window_min_size: Some(size(px(min_w as f32), px(min_h as f32))),
        ..Default::default()
    }
}

/// Extracts the raw Win32 `HWND` integer handle for an open GPUI `Window`.
#[cfg(target_os = "windows")]
pub fn extract_hwnd_raw(window: &Window) -> Option<isize> {
    extract_win32_hwnd(window).map(|hwnd| hwnd.0 as isize)
}

#[cfg(not(target_os = "windows"))]
pub fn extract_hwnd_raw(_window: &Window) -> Option<isize> {
    None
}

/// Returns `true` when the GPUI window's native OS window is currently minimized (`IsIconic`).
#[cfg(target_os = "windows")]
pub fn is_window_minimized(window: &Window) -> bool {
    extract_win32_hwnd(window).is_some_and(|hwnd| unsafe { IsIconic(hwnd).as_bool() })
}

#[cfg(not(target_os = "windows"))]
pub fn is_window_minimized(_window: &Window) -> bool {
    false
}

/// Returns `true` when a raw native `HWND` handle refers to an existing minimized window.
#[cfg(target_os = "windows")]
pub fn is_hwnd_iconic_raw(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe { IsWindow(Some(hwnd)).as_bool() && IsIconic(hwnd).as_bool() }
}

#[cfg(not(target_os = "windows"))]
pub fn is_hwnd_iconic_raw(_hwnd_raw: isize) -> bool {
    false
}

/// Restores (if minimized / hidden) and activates a GPUI window (`IsIconic` -> `SW_RESTORE`).
pub fn restore_and_activate_window(window: &mut Window) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = extract_win32_hwnd(window) {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        }
    }
    window.activate_window();
}

/// Posts `WM_CLOSE` to a raw native `HWND` when valid (`Drop` teardown safety net).
#[cfg(target_os = "windows")]
pub fn post_close_hwnd_raw(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok()
    }
}

#[cfg(not(target_os = "windows"))]
pub fn post_close_hwnd_raw(_hwnd_raw: isize) -> bool {
    false
}
