//! Win32 window manipulation helpers for M3 multi-window & system lifecycle:
//! - DWM Acrylic backdrop & neutral border frame (`DwmSetWindowAttribute`)
//! - Desktop Lyrics click-through styles (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW`),
//!   120ms hover-intent cursor hit-test, Taskbar band bounds, and 500ms topmost stacking guard
//! - Dynamic Island `SetWindowRgn` rounded-rect row-band shape & 520ms square-region transition
//! - PowerGuard (`SetThreadExecutionState` + `WM_POWERBROADCAST` + 600ms resume reprobe)
//! - Associated local file argv extraction (`.tep`, `.cue`, audio formats)

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWMSBT_AUTO, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW,
    DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_NONE,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HGDIOBJ, HRGN, RGN_OR, SetWindowRgn,
};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST,
    IsWindowVisible, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows_registry::CURRENT_USER;

use crate::error::{Win32Error, Win32Result};

pub const WINDOWS_ACRYLIC_MIN_BUILD: u32 = 22621;
pub const DESKTOP_LYRICS_HOVER_CHECK_INTERVAL_MS: u64 = 120;
pub const TASKBAR_TOPMOST_GUARD_INTERVAL_MS: u64 = 500;
pub const DYNAMIC_ISLAND_SHAPE_SAFETY_PX: i32 = 6;
pub const DYNAMIC_ISLAND_SHAPE_TRANSITION_MS: f64 = 520.0;
pub const RESUME_AUDIO_REPROBE_DELAY_MS: u64 = 600;

const PERSONALIZE_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Win32Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DwmBackdropKind {
    #[default]
    None,
    Auto,
    Mica,
    Acrylic,
    Tabbed,
}

impl DwmBackdropKind {
    fn to_dwm(self) -> DWM_SYSTEMBACKDROP_TYPE {
        match self {
            Self::None => DWMSBT_NONE,
            Self::Auto => DWMSBT_AUTO,
            Self::Mica => DWMSBT_MAINWINDOW,
            Self::Acrylic => DWMSBT_TRANSIENTWINDOW,
            Self::Tabbed => DWMSBT_TABBEDWINDOW,
        }
    }
}

/// Queries the actual OS build number via `RtlGetVersion` (unshimmed by app compatibility).
pub fn windows_os_build_number() -> u32 {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let status = unsafe { RtlGetVersion(&mut info) };
    if status.0 == 0 { info.dwBuildNumber } else { 0 }
}

/// Returns `true` on Windows 11 22H2 (build 22621) or newer where DWM system backdrop is supported.
pub fn is_windows_acrylic_build() -> bool {
    windows_os_build_number() >= WINDOWS_ACRYLIC_MIN_BUILD
}

/// Reads `HKCU\...\Themes\Personalize\EnableTransparency`. Defaults to `true` if unreadable.
pub fn is_windows_acrylic_backdrop_available() -> bool {
    let Ok(key) = CURRENT_USER.open(PERSONALIZE_SUBKEY) else {
        return true;
    };
    match key.get_u32("EnableTransparency") {
        Ok(v) => v == 1,
        Err(_) => true,
    }
}

pub fn supports_native_window_transparency() -> bool {
    is_windows_acrylic_build() && is_windows_acrylic_backdrop_available()
}

/// Applies a DWM system backdrop (`Acrylic`, `Mica`, `Tabbed`, `None`) and extends the glass
/// frame when enabled.
pub fn apply_dwm_backdrop(hwnd: HWND, backdrop: DwmBackdropKind) -> Win32Result<()> {
    if hwnd.is_invalid() {
        return Err(Win32Error::InvalidArgument("invalid HWND".into()));
    }
    if !matches!(backdrop, DwmBackdropKind::None) {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins)? };
    }
    let val = backdrop.to_dwm();
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&val as *const DWM_SYSTEMBACKDROP_TYPE).cast(),
            std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )?;
    }
    Ok(())
}

/// Disables the forced accent border around borderless dark/transparent windows unless Windows
/// High Contrast mode is active (mirrors Electron `accentColor: false`).
pub fn sync_window_frame_appearance(hwnd: HWND, high_contrast: bool) -> Win32Result<()> {
    if hwnd.is_invalid() {
        return Err(Win32Error::InvalidArgument("invalid HWND".into()));
    }
    let color = if high_contrast {
        DWMWA_COLOR_DEFAULT
    } else {
        DWMWA_COLOR_NONE
    };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&color as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )?;
    }
    Ok(())
}

/// Sets `DWMWA_USE_IMMERSIVE_DARK_MODE` on a window handle.
pub fn set_window_immersive_dark_mode(hwnd: HWND, dark: bool) -> Win32Result<()> {
    if hwnd.is_invalid() {
        return Err(Win32Error::InvalidArgument("invalid HWND".into()));
    }
    let flag: i32 = if dark { 1 } else { 0 };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&flag as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        )?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopLyricsWindowConfig {
    pub taskbar: bool,
    pub always_on_top: bool,
    pub locked: bool,
    pub interaction_active: bool,
    pub paused_hidden: bool,
}

impl DesktopLyricsWindowConfig {
    pub fn should_ignore_mouse(&self) -> bool {
        self.taskbar || self.paused_hidden || (self.locked && !self.interaction_active)
    }

    pub fn effective_always_on_top(&self) -> bool {
        self.taskbar || self.always_on_top
    }
}

/// Applies Win32 extended styles (`WS_EX_LAYERED`, `WS_EX_TOOLWINDOW`, and `WS_EX_TRANSPARENT`
/// when click-through) and `HWND_TOPMOST`/`HWND_NOTOPMOST` Z-order without activating the window.
pub fn apply_desktop_lyrics_window_styles(
    hwnd: HWND,
    cfg: DesktopLyricsWindowConfig,
) -> Win32Result<()> {
    if hwnd.is_invalid() {
        return Err(Win32Error::InvalidArgument("invalid HWND".into()));
    }
    let current_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let mut next_ex = current_ex | WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0;
    if cfg.should_ignore_mouse() {
        next_ex |= WS_EX_TRANSPARENT.0;
    } else {
        next_ex &= !WS_EX_TRANSPARENT.0;
    }
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex as isize);
    }
    let insert_after = if cfg.effective_always_on_top() {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )?;
    }
    Ok(())
}

/// Re-asserts topmost Z-order for taskbar-embedded desktop lyrics every 500ms if visible.
pub fn enforce_taskbar_topmost(hwnd: HWND) -> Win32Result<bool> {
    if hwnd.is_invalid() || !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return Ok(false);
    }
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )?;
    }
    Ok(true)
}

/// Returns `true` when the global screen cursor currently sits inside `hwnd`'s window rectangle.
pub fn is_cursor_inside_hwnd(hwnd: HWND) -> bool {
    if hwnd.is_invalid() || !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    let mut pt = POINT::default();
    let mut rect = RECT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err()
        || unsafe { GetWindowRect(hwnd, &mut rect) }.is_err()
    {
        return false;
    }
    pt.x >= rect.left && pt.x < rect.right && pt.y >= rect.top && pt.y < rect.bottom
}

/// 120ms hover-intent state machine for locked click-through Desktop Lyrics unlock controls.
#[derive(Debug, Default)]
pub struct DesktopLyricsHoverTracker {
    pointer_inside: bool,
    last_checked: Option<Instant>,
}

impl DesktopLyricsHoverTracker {
    pub fn poll(&mut self, hwnd: HWND, enabled: bool) -> Option<bool> {
        if !enabled {
            if self.pointer_inside {
                self.pointer_inside = false;
                return Some(false);
            }
            return None;
        }
        let now = Instant::now();
        if let Some(prev) = self.last_checked
            && now.duration_since(prev)
                < Duration::from_millis(DESKTOP_LYRICS_HOVER_CHECK_INTERVAL_MS)
        {
            return None;
        }
        self.last_checked = Some(now);
        let inside = is_cursor_inside_hwnd(hwnd);
        if inside != self.pointer_inside {
            self.pointer_inside = inside;
            return Some(inside);
        }
        None
    }

    pub fn is_pointer_inside(&self) -> bool {
        self.pointer_inside
    }
}

/// Computes the Windows Taskbar band placement rectangle for Desktop Lyrics
/// (`src/shared/taskbarLyricsLayout.ts`).
pub fn taskbar_lyrics_bounds(
    bounds: Win32Rect,
    work_area: Win32Rect,
    width: i32,
    offset_percent: i32,
) -> Win32Rect {
    let bottom = bounds.y + bounds.height - work_area.y - work_area.height;
    let top = work_area.y - bounds.y;
    let raw_bar_height = if bottom > 0 {
        bottom
    } else if top > 0 {
        top
    } else {
        40
    };
    let height = raw_bar_height.clamp(28, 48);
    let safe_width = width.max(160).min(bounds.width.max(1));
    let clamped_offset = offset_percent.clamp(0, 100) as f64;
    let x = (f64::from(bounds.x) + (f64::from(bounds.width - safe_width) * clamped_offset) / 100.0)
        .round() as i32;
    let y = if bottom > 0 || top <= 0 {
        bounds.y + bounds.height - height
    } else {
        bounds.y
    };
    Win32Rect {
        x,
        y,
        width: safe_width,
        height,
    }
}

/// Constrains requested desktop lyrics bounds inside `area` (`desktopLyrics.ts`).
pub fn constrain_desktop_lyrics_bounds(requested: Win32Rect, area: Win32Rect) -> Win32Rect {
    let width = requested.width.max(1).min(area.width.max(1));
    let height = requested.height.max(1).min(area.height.max(1));
    let min_x = area.x;
    let max_x = (area.x + area.width - width).max(min_x);
    let min_y = area.y;
    let max_y = (area.y + area.height - height).max(min_y);
    Win32Rect {
        x: requested.x.clamp(min_x, max_x),
        y: requested.y.clamp(min_y, max_y),
        width,
        height,
    }
}

/// Approximates a rounded rectangle using 1px row bands (`createMiniPlayerWindowShape`).
pub fn create_rounded_window_shape(width: i32, height: i32, corner_radius: i32) -> Vec<Win32Rect> {
    let w = width.max(1);
    let h = height.max(1);
    let r = corner_radius.max(0).min(w / 2).min(h / 2);
    if r == 0 {
        return vec![Win32Rect {
            x: 0,
            y: 0,
            width: w,
            height: h,
        }];
    }

    let mut shape = Vec::with_capacity((r as usize) * 2 + 1);
    let middle_height = h - r * 2;
    if middle_height > 0 {
        shape.push(Win32Rect {
            x: 0,
            y: r,
            width: w,
            height: middle_height,
        });
    }
    let rf = f64::from(r);
    for y in 0..r {
        let dist = rf - f64::from(y) - 0.5;
        let geom_inset = rf - (rf * rf - dist * dist).max(0.0).sqrt();
        let inset = (geom_inset.ceil() as i32 + 1).min(r);
        let row_width = w - inset * 2;
        if row_width <= 0 {
            continue;
        }
        shape.push(Win32Rect {
            x: inset,
            y,
            width: row_width,
            height: 1,
        });
        let mirrored_y = h - y - 1;
        if mirrored_y != y {
            shape.push(Win32Rect {
                x: inset,
                y: mirrored_y,
                width: row_width,
                height: 1,
            });
        }
    }
    shape
}

/// Builds a combined Win32 `HRGN` from a slice of shape rectangles shifted by `x_offset`.
/// Note: when passed to `SetWindowRgn`, Windows takes ownership of the `HRGN`.
pub fn create_hrgn_from_shape(rects: &[Win32Rect], x_offset: i32) -> Win32Result<HRGN> {
    let combined = unsafe { CreateRectRgn(0, 0, 0, 0) };
    if combined.is_invalid() {
        return Err(Win32Error::Message("CreateRectRgn(0,0,0,0) failed".into()));
    }
    for r in rects {
        if r.width <= 0 || r.height <= 0 {
            continue;
        }
        let part = unsafe {
            CreateRectRgn(
                r.x + x_offset,
                r.y,
                r.x + x_offset + r.width,
                r.y + r.height,
            )
        };
        if part.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(combined.0));
            }
            return Err(Win32Error::Message("CreateRectRgn failed".into()));
        }
        unsafe {
            let _ = CombineRgn(Some(combined), Some(combined), Some(part), RGN_OR);
            let _ = DeleteObject(HGDIOBJ(part.0));
        }
    }
    Ok(combined)
}

/// Carves Dynamic Island's collapsed pill or expanded rounded region using `SetWindowRgn` while
/// leaving the `6px` `DYNAMIC_ISLAND_SHAPE_SAFETY_PX` transparent rim around antialiased GPU clips.
pub fn apply_dynamic_island_window_region(
    hwnd: HWND,
    x_offset: i32,
    width: i32,
    height: i32,
    corner_radius: i32,
    square_corners: bool,
) -> Win32Result<()> {
    if hwnd.is_invalid() {
        return Err(Win32Error::InvalidArgument("invalid HWND".into()));
    }
    let effective_radius = if square_corners {
        0
    } else {
        (corner_radius - DYNAMIC_ISLAND_SHAPE_SAFETY_PX).max(0)
    };
    let rects = create_rounded_window_shape(width, height, effective_radius);
    let hrgn = create_hrgn_from_shape(&rects, x_offset)?;
    let applied = unsafe { SetWindowRgn(hwnd, Some(hrgn), true) };
    if applied == 0 {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hrgn.0));
        }
        return Err(Win32Error::Message("SetWindowRgn returned 0".into()));
    }
    Ok(())
}

/// Tracks the 520ms square-region transition guard while Dynamic Island expands so the OS's binary
/// corner mask never clips the antialiased GPU curve mid-animation.
#[derive(Debug, Default)]
pub struct DynamicIslandShapeTransition {
    expanded: bool,
    square_until: Option<Instant>,
}

impl DynamicIslandShapeTransition {
    pub fn set_expanded(&mut self, expanded: bool, motion_scale: f64) -> bool {
        self.expanded = expanded;
        let ms = (DYNAMIC_ISLAND_SHAPE_TRANSITION_MS * motion_scale.max(0.0)).round() as u64;
        if expanded && ms > 0 {
            self.square_until = Some(Instant::now() + Duration::from_millis(ms));
            true
        } else {
            self.square_until = None;
            false
        }
    }

    pub fn should_use_square_corners(&mut self) -> bool {
        if !self.expanded {
            self.square_until = None;
            return false;
        }
        if let Some(deadline) = self.square_until {
            if Instant::now() < deadline {
                return true;
            }
            self.square_until = None;
        }
        false
    }
}

/// Controls Windows thread sleep/display-off prevention during playback or library scanning.
pub fn set_execution_state_active(prevent_sleep: bool, prevent_display_sleep: bool) -> bool {
    let mut flags = ES_CONTINUOUS;
    if prevent_sleep {
        flags |= ES_SYSTEM_REQUIRED;
    }
    if prevent_display_sleep {
        flags |= ES_DISPLAY_REQUIRED;
    }
    let prev = unsafe { SetThreadExecutionState(flags) };
    prev.0 != 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerBroadcastEvent {
    Suspend,
    Resume,
}

impl PowerBroadcastEvent {
    pub fn from_wparam(wparam: usize) -> Option<Self> {
        let code = wparam as u32;
        if code == PBT_APMSUSPEND {
            Some(Self::Suspend)
        } else if code == PBT_APMRESUMEAUTOMATIC || code == PBT_APMRESUMESUSPEND {
            Some(Self::Resume)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssociatedFileKind {
    Plugin,
    Cue,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssociatedFileEntry {
    pub path: PathBuf,
    pub kind: AssociatedFileKind,
}

const SUPPORTED_AUDIO_EXTENSIONS: &[&str] = &[
    ".mp3", ".flac", ".wav", ".ogg", ".opus", ".aac", ".m4a", ".alac", ".ape", ".wv", ".dsf",
    ".dff", ".wma", ".aiff", ".aif", ".mpc", ".tta",
];

pub fn classify_associated_extension(path: &Path) -> Option<AssociatedFileKind> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))?;
    if ext == ".tep" {
        Some(AssociatedFileKind::Plugin)
    } else if ext == ".cue" {
        Some(AssociatedFileKind::Cue)
    } else if SUPPORTED_AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        Some(AssociatedFileKind::Audio)
    } else {
        None
    }
}

/// Extracts deduplicated valid local associated file paths (`.tep`, `.cue`, audio files) from
/// process `argv` (ignoring `argv[0]`, CLI flags, and URLs).
pub fn extract_associated_file_paths<F>(
    argv: &[String],
    cwd: &Path,
    file_exists: F,
) -> Vec<AssociatedFileEntry>
where
    F: Fn(&Path) -> bool,
{
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in argv.iter().skip(1) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
            continue;
        }
        if let Some(idx) = trimmed.find("://")
            && idx > 0
            && trimmed[..idx]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        {
            continue;
        }
        let candidate = Path::new(trimmed);
        let Some(kind) = classify_associated_extension(candidate) else {
            continue;
        };
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            cwd.join(candidate)
        };
        let key = resolved.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) || !file_exists(&resolved) {
            continue;
        }
        out.push(AssociatedFileEntry {
            path: resolved,
            kind,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::to_wide_null;
    use std::ffi::c_void;
    use windows::Win32::Foundation::HINSTANCE;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, RegisterClassW,
        UnregisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
    };
    use windows_core::PCWSTR;

    unsafe extern "system" fn test_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    #[test]
    fn taskbar_lyrics_bounds_and_dynamic_island_shape_match_spec() {
        let full = Win32Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let work_bottom = Win32Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        let tb = taskbar_lyrics_bounds(full, work_bottom, 320, 50);
        assert_eq!(tb.height, 48);
        assert_eq!(tb.width, 320);
        assert_eq!(tb.x, (1920 - 320) / 2);
        assert_eq!(tb.y, 1080 - 48);

        let shape = create_rounded_window_shape(250, 48, 19);
        assert!(!shape.is_empty());
        // Middle non-corner band spans full width
        assert_eq!(shape[0].width, 250);
        assert_eq!(shape[0].height, 48 - 38);

        let mut trans = DynamicIslandShapeTransition::default();
        assert!(trans.set_expanded(true, 1.0));
        assert!(trans.should_use_square_corners());
        assert!(!trans.set_expanded(false, 1.0));
        assert!(!trans.should_use_square_corners());
    }

    #[test]
    fn applies_real_win32_styles_dwm_and_window_region_to_hidden_window() {
        let class_name = format!("TwilightWin32OpsTest_{}", std::process::id());
        let class_w = to_wide_null(&class_name);
        let title_w = to_wide_null("TestWindow");
        let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let hinst: HINSTANCE = hmod.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(test_wnd_proc),
            hInstance: hinst,
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };
        assert_ne!(unsafe { RegisterClassW(&wc) }, 0);

        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WINDOW_STYLE(0),
                0,
                0,
                300,
                100,
                None,
                None,
                Some(hinst),
                None,
            )
        }
        .expect("CreateWindowExW");

        apply_desktop_lyrics_window_styles(
            hwnd,
            DesktopLyricsWindowConfig {
                taskbar: false,
                always_on_top: true,
                locked: true,
                interaction_active: false,
                paused_hidden: false,
            },
        )
        .expect("apply click-through styles");
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(ex & WS_EX_LAYERED.0, 0);
        assert_ne!(ex & WS_EX_TOOLWINDOW.0, 0);
        assert_ne!(ex & WS_EX_TRANSPARENT.0, 0);

        // Unlock -> WS_EX_TRANSPARENT cleared
        apply_desktop_lyrics_window_styles(
            hwnd,
            DesktopLyricsWindowConfig {
                taskbar: false,
                always_on_top: true,
                locked: false,
                interaction_active: false,
                paused_hidden: false,
            },
        )
        .expect("unlock styles");
        let ex_unlocked = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(ex_unlocked & WS_EX_TRANSPARENT.0, 0);

        // Dynamic Island region
        apply_dynamic_island_window_region(hwnd, 0, 250, 48, 25, false)
            .expect("SetWindowRgn rounded pill");
        apply_dynamic_island_window_region(hwnd, 0, 430, 120, 58, true)
            .expect("SetWindowRgn square guard");

        // DWM border color / backdrop smoke calls (ignore unsupported attribute on headless/Server SKUs)
        let _ = sync_window_frame_appearance(hwnd, false);
        let _ = apply_dwm_backdrop(hwnd, DwmBackdropKind::Acrylic);

        unsafe {
            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinst));
        }

        // Suppress unused import lint on c_void if not referenced directly
        let _: *const c_void = std::ptr::null();
    }

    #[test]
    fn extracts_associated_files_and_power_state() {
        assert_eq!(
            PowerBroadcastEvent::from_wparam(PBT_APMSUSPEND as usize),
            Some(PowerBroadcastEvent::Suspend)
        );
        assert_eq!(
            PowerBroadcastEvent::from_wparam(PBT_APMRESUMEAUTOMATIC as usize),
            Some(PowerBroadcastEvent::Resume)
        );
        assert!(set_execution_state_active(false, false));

        let argv = vec![
            "twilight-echo-gpui.exe".into(),
            "--safe-mode".into(),
            "https://example.com/song.flac".into(),
            "tracks/demo.flac".into(),
            "tracks/demo.flac".into(),
            "skin.tep".into(),
            "disc.cue".into(),
            "notes.txt".into(),
        ];
        let cwd = Path::new(r"D:\Music");
        let found = extract_associated_file_paths(&argv, cwd, |_| true);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].kind, AssociatedFileKind::Audio);
        assert_eq!(found[1].kind, AssociatedFileKind::Plugin);
        assert_eq!(found[2].kind, AssociatedFileKind::Cue);
    }
}
