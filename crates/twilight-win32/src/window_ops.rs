//! Win32 window manipulation helpers for M3 multi-window & system lifecycle:
//! - DWM Acrylic backdrop & neutral border frame (`DwmSetWindowAttribute`)
//! - Desktop Lyrics click-through styles (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW`),
//!   120ms hover-intent cursor hit-test, Taskbar band bounds, and 500ms topmost stacking guard
//! - Dynamic Island `SetWindowRgn` rounded-rect row-band shape & 520ms square-region transition
//! - PowerGuard (`SetThreadExecutionState` + `WM_POWERBROADCAST` + 600ms resume reprobe)
//! - Associated local file argv extraction (`.tep`, `.cue`, audio formats)

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use serde::{Deserialize, Serialize};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, POINT, RECT,
    WAIT_OBJECT_0,
};
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWMSBT_AUTO, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW,
    DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_NONE,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HGDIOBJ, HRGN, RGN_OR, SetWindowRgn,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES, FILE_GENERIC_WRITE,
    FILE_SHARE_NONE, FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_INBOUND, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects,
};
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

/// Widen each 1px row band of a rounded window shape so the binary `SetWindowRgn`
/// mask never trims the GPU-rendered antialiased fringe.
fn pad_window_shape_for_antialias(mut rects: Vec<Win32Rect>, width: i32) -> Vec<Win32Rect> {
    let width = width.max(1);
    for rect in &mut rects {
        let left = (rect.x - DYNAMIC_ISLAND_SHAPE_SAFETY_PX).max(0);
        let right = (rect.x + rect.width + DYNAMIC_ISLAND_SHAPE_SAFETY_PX).min(width);
        rect.x = left;
        rect.width = (right - left).max(0);
    }
    rects
}

/// Carves Dynamic Island's collapsed pill or expanded rounded region using `SetWindowRgn`
/// without clipping the antialiased GPU curve. The authored corner radius is kept and each
/// row band is padded outward by `DYNAMIC_ISLAND_SHAPE_SAFETY_PX` (the padded area is
/// transparent in GPU paint); shrinking the radius used to cut a concave notch in the AA.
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
    let rects = if square_corners {
        create_rounded_window_shape(width, height, 0)
    } else {
        pad_window_shape_for_antialias(
            create_rounded_window_shape(width, height, corner_radius),
            width,
        )
    };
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
    Theme,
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
    } else if ext == ".tetheme" {
        Some(AssociatedFileKind::Theme)
    } else if ext == ".cue" {
        Some(AssociatedFileKind::Cue)
    } else if SUPPORTED_AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        Some(AssociatedFileKind::Audio)
    } else {
        None
    }
}

fn normalize_path_lexical(path: &Path) -> PathBuf {
    use std::path::Component;

    let raw = path.to_string_lossy().replace('/', "\\");
    let mut out = PathBuf::new();
    let mut has_root = false;
    let mut normal_depth = 0usize;
    for comp in Path::new(&raw).components() {
        match comp {
            Component::Prefix(prefix) => {
                out.push(prefix.as_os_str());
            }
            Component::RootDir => {
                has_root = true;
                out.push(Component::RootDir.as_os_str());
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if normal_depth > 0 {
                    out.pop();
                    normal_depth -= 1;
                } else if !has_root {
                    out.push(Component::ParentDir.as_os_str());
                }
            }
            Component::Normal(part) => {
                out.push(part);
                normal_depth += 1;
            }
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn associated_path_dedup_key(resolved: &Path) -> String {
    if let Ok(canon) = std::fs::canonicalize(resolved) {
        let s = canon.to_string_lossy();
        if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}").to_ascii_lowercase();
        }
        if let Some(local) = s.strip_prefix(r"\\?\") {
            return local.to_ascii_lowercase();
        }
        return s.to_ascii_lowercase();
    }
    let s = resolved.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}").to_ascii_lowercase()
    } else if let Some(local) = s.strip_prefix(r"\\?\") {
        local.to_ascii_lowercase()
    } else {
        s.to_ascii_lowercase()
    }
}

/// Extracts deduplicated valid local associated file paths (`.tep`, `.tetheme`, `.cue`, audio files)
/// from process `argv` (ignoring `argv[0]`, CLI flags, and URLs).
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
        let mut trimmed = raw.trim();
        if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
            trimmed = trimmed[1..trimmed.len() - 1].trim();
        }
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
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            cwd.join(candidate)
        };
        let resolved = normalize_path_lexical(&joined);
        if !file_exists(&resolved) {
            continue;
        }
        let key = associated_path_dedup_key(&resolved);
        if !seen.insert(key) {
            continue;
        }
        out.push(AssociatedFileEntry {
            path: resolved,
            kind,
        });
    }
    out
}

const SINGLE_INSTANCE_MAX_PAYLOAD_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingleInstanceMessage {
    pub cwd: String,
    pub argv: Vec<String>,
}

fn fnv1a_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in input.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Computes the `(mutex_name, pipe_name)` pair for single-instance exclusion. When `scope` is
/// `Some(...)` (such as `TWILIGHT_GPUI_PROFILE` or a test ID), both names are isolated via a
/// stable FNV-1a hash so isolated profiles never collide with production.
pub fn single_instance_names(scope: Option<&str>) -> (String, String) {
    let normalized = scope
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.replace('/', "\\").to_ascii_lowercase());
    match normalized {
        Some(key) => {
            let tag = fnv1a_hex(&key);
            (
                format!(r"Local\TwilightEchoGPUI_SingleInstance_{tag}"),
                format!(r"\\.\pipe\TwilightEchoGPUI_SingleInstance_{tag}"),
            )
        }
        None => (
            r"Local\TwilightEchoGPUI_SingleInstance".to_string(),
            r"\\.\pipe\TwilightEchoGPUI_SingleInstance".to_string(),
        ),
    }
}

/// Computes the `(mutex_name, pipe_name)` pair honoring `TWILIGHT_GPUI_PROFILE`.
pub fn single_instance_names_for_env() -> (String, String) {
    let profile = std::env::var("TWILIGHT_GPUI_PROFILE").ok();
    single_instance_names(profile.as_deref())
}

/// Result of acquiring the OS-level single-instance named mutex.
pub enum SingleInstanceAcquisition {
    Primary(SingleInstanceLock),
    Secondary { pipe_name: String },
}

/// RAII guard owning the Win32 named mutex (`CreateMutexW`) for the primary desktop instance.
pub struct SingleInstanceLock {
    handle_raw: isize,
    mutex_name: String,
    pipe_name: String,
}

impl SingleInstanceLock {
    /// Attempts to acquire the single-instance mutex for `scope` (or default if `None`).
    pub fn acquire(scope: Option<&str>) -> Win32Result<SingleInstanceAcquisition> {
        let (mutex_name, pipe_name) = single_instance_names(scope);
        let mutex_w = crate::error::to_wide_null(&mutex_name);
        let handle = unsafe {
            CreateMutexW(
                None,
                false,
                windows_core::PCWSTR(mutex_w.as_ptr()),
            )?
        };
        let last_err = unsafe { GetLastError() };
        if last_err == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Ok(SingleInstanceAcquisition::Secondary { pipe_name });
        }
        Ok(SingleInstanceAcquisition::Primary(Self {
            handle_raw: handle.0 as isize,
            mutex_name,
            pipe_name,
        }))
    }

    /// Acquires the single-instance mutex honoring `TWILIGHT_GPUI_PROFILE`.
    pub fn acquire_for_env() -> Win32Result<SingleInstanceAcquisition> {
        let profile = std::env::var("TWILIGHT_GPUI_PROFILE").ok();
        Self::acquire(profile.as_deref())
    }

    pub fn mutex_name(&self) -> &str {
        &self.mutex_name
    }

    pub fn pipe_name(&self) -> &str {
        &self.pipe_name
    }
}

impl Drop for SingleInstanceLock {
    fn drop(&mut self) {
        if self.handle_raw != 0 {
            let handle = HANDLE(self.handle_raw as *mut c_void);
            unsafe {
                let _ = CloseHandle(handle);
            }
            self.handle_raw = 0;
        }
    }
}

struct Win32EventHandle {
    raw: isize,
}

impl Win32EventHandle {
    fn new_manual_reset() -> Win32Result<Self> {
        let h = unsafe { CreateEventW(None, true, false, None)? };
        Ok(Self { raw: h.0 as isize })
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.raw as *mut c_void)
    }
}

impl Drop for Win32EventHandle {
    fn drop(&mut self) {
        if self.raw != 0 {
            unsafe {
                let _ = CloseHandle(self.handle());
            }
            self.raw = 0;
        }
    }
}

/// Named-pipe IPC server receiving `{ cwd, argv }` activation payloads from secondary instances.
pub struct SingleInstanceServer {
    pipe_name: String,
    alive: Arc<AtomicBool>,
    stop_event: Arc<Win32EventHandle>,
    events_rx: Receiver<SingleInstanceMessage>,
    join: Option<JoinHandle<()>>,
}

impl SingleInstanceServer {
    pub fn start(pipe_name: impl Into<String>) -> Win32Result<Self> {
        let pipe_name = pipe_name.into();
        let (tx, rx) = unbounded();
        let alive = Arc::new(AtomicBool::new(true));
        let stop_event = Arc::new(Win32EventHandle::new_manual_reset()?);
        let alive_worker = alive.clone();
        let stop_worker = stop_event.clone();
        let pipe_worker = pipe_name.clone();
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Win32Result<()>>(1);

        let join = thread::Builder::new()
            .name("twilight-single-instance-ipc".into())
            .spawn(move || {
                run_single_instance_pipe_server(
                    &pipe_worker,
                    tx,
                    alive_worker,
                    stop_worker,
                    ready_tx,
                );
            })
            .map_err(Win32Error::Io)?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(Self {
                pipe_name,
                alive,
                stop_event,
                events_rx: rx,
                join: Some(join),
            }),
            Ok(Err(err)) => {
                alive.store(false, Ordering::Release);
                unsafe {
                    let _ = SetEvent(stop_event.handle());
                }
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                alive.store(false, Ordering::Release);
                unsafe {
                    let _ = SetEvent(stop_event.handle());
                }
                let _ = join.join();
                Err(Win32Error::Timeout(
                    "single-instance pipe server startup timed out".into(),
                ))
            }
        }
    }

    pub fn pipe_name(&self) -> &str {
        &self.pipe_name
    }

    pub fn events(&self) -> &Receiver<SingleInstanceMessage> {
        &self.events_rx
    }

    pub fn stop(&mut self) {
        if self.alive.swap(false, Ordering::AcqRel) {
            unsafe {
                let _ = SetEvent(self.stop_event.handle());
            }
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for SingleInstanceServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn create_inbound_pipe_instance(pipe_w: &[u16]) -> Win32Result<HANDLE> {
    let handle = unsafe {
        CreateNamedPipeW(
            windows_core::PCWSTR(pipe_w.as_ptr()),
            PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            8,
            64 * 1024,
            64 * 1024,
            0,
            None,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(Win32Error::Windows(windows_core::Error::from_thread()));
    }
    Ok(handle)
}

fn connect_pipe_or_stop(
    pipe: HANDLE,
    connect_event: &Win32EventHandle,
    stop_event: &Win32EventHandle,
) -> Option<bool> {
    unsafe {
        let _ = ResetEvent(connect_event.handle());
    }
    let mut overlapped = OVERLAPPED {
        hEvent: connect_event.handle(),
        ..Default::default()
    };
    let res = unsafe { ConnectNamedPipe(pipe, Some(&mut overlapped)) };
    if res.is_ok() {
        return Some(true);
    }
    let code = unsafe { GetLastError() };
    if code == ERROR_PIPE_CONNECTED {
        return Some(true);
    }
    if code != ERROR_IO_PENDING {
        return Some(false);
    }
    let handles = [connect_event.handle(), stop_event.handle()];
    let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
    if wait == WAIT_OBJECT_0 {
        let mut transferred = 0u32;
        let ok = unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, true) }.is_ok();
        Some(ok)
    } else {
        unsafe {
            let _ = CancelIoEx(pipe, Some(&overlapped));
            let mut transferred = 0u32;
            let _ = GetOverlappedResult(pipe, &overlapped, &mut transferred, true);
        }
        None
    }
}

fn read_pipe_chunk_or_stop(
    pipe: HANDLE,
    buf: &mut [u8],
    io_event: &Win32EventHandle,
    stop_event: &Win32EventHandle,
) -> Option<u32> {
    unsafe {
        let _ = ResetEvent(io_event.handle());
    }
    let mut overlapped = OVERLAPPED {
        hEvent: io_event.handle(),
        ..Default::default()
    };
    let mut read_bytes = 0u32;
    let res = unsafe { ReadFile(pipe, Some(buf), Some(&mut read_bytes), Some(&mut overlapped)) };
    if res.is_ok() {
        return Some(read_bytes);
    }
    let code = unsafe { GetLastError() };
    if code != ERROR_IO_PENDING {
        return Some(0);
    }
    let handles = [io_event.handle(), stop_event.handle()];
    let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
    if wait == WAIT_OBJECT_0 {
        let mut transferred = 0u32;
        if unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, true) }.is_ok() {
            Some(transferred)
        } else {
            Some(0)
        }
    } else {
        unsafe {
            let _ = CancelIoEx(pipe, Some(&overlapped));
            let mut transferred = 0u32;
            let _ = GetOverlappedResult(pipe, &overlapped, &mut transferred, true);
        }
        None
    }
}

fn run_single_instance_pipe_server(
    pipe_name: &str,
    tx: Sender<SingleInstanceMessage>,
    alive: Arc<AtomicBool>,
    stop_event: Arc<Win32EventHandle>,
    ready_tx: Sender<Win32Result<()>>,
) {
    let io_event = match Win32EventHandle::new_manual_reset() {
        Ok(ev) => ev,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };
    let pipe_w = crate::error::to_wide_null(pipe_name);
    let mut initial_pipe = match create_inbound_pipe_instance(&pipe_w) {
        Ok(h) => Some(h),
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };
    let _ = ready_tx.send(Ok(()));

    while alive.load(Ordering::Acquire) {
        let pipe = match initial_pipe.take() {
            Some(h) => h,
            None => match create_inbound_pipe_instance(&pipe_w) {
                Ok(h) => h,
                Err(_) => break,
            },
        };
        match connect_pipe_or_stop(pipe, &io_event, &stop_event) {
            Some(true) => {}
            Some(false) => {
                unsafe {
                    let _ = CloseHandle(pipe);
                }
                continue;
            }
            None => {
                unsafe {
                    let _ = CloseHandle(pipe);
                }
                break;
            }
        }
        if !alive.load(Ordering::Acquire) {
            unsafe {
                let _ = DisconnectNamedPipe(pipe);
                let _ = CloseHandle(pipe);
            }
            break;
        }

        let mut payload = Vec::new();
        let mut buf = [0u8; 4096];
        let mut aborted = false;
        loop {
            if !alive.load(Ordering::Acquire) {
                aborted = true;
                break;
            }
            let Some(read_bytes) = read_pipe_chunk_or_stop(pipe, &mut buf, &io_event, &stop_event)
            else {
                aborted = true;
                break;
            };
            if read_bytes == 0 {
                break;
            }
            let next_len = payload.len() + (read_bytes as usize);
            if next_len > SINGLE_INSTANCE_MAX_PAYLOAD_BYTES {
                payload.clear();
                break;
            }
            payload.extend_from_slice(&buf[..read_bytes as usize]);
        }

        unsafe {
            let _ = DisconnectNamedPipe(pipe);
            let _ = CloseHandle(pipe);
        }

        if !aborted
            && !payload.is_empty()
            && let Ok(msg) = serde_json::from_slice::<SingleInstanceMessage>(&payload)
        {
            let _ = tx.send(msg);
        }
    }
    if let Some(leftover) = initial_pipe.take() {
        unsafe {
            let _ = CloseHandle(leftover);
        }
    }
}

/// Forwards `{ cwd, argv }` to an active primary instance over the single-instance named pipe.
pub fn send_single_instance_message(
    pipe_name: &str,
    msg: &SingleInstanceMessage,
) -> Win32Result<()> {
    let bytes = serde_json::to_vec(msg)?;
    if bytes.len() > SINGLE_INSTANCE_MAX_PAYLOAD_BYTES {
        return Err(Win32Error::InvalidArgument(
            "single-instance payload exceeds 256 KiB".into(),
        ));
    }
    let pipe_w = crate::error::to_wide_null(pipe_name);
    let deadline = Instant::now() + Duration::from_secs(2);
    let handle = loop {
        match unsafe {
            CreateFileW(
                windows_core::PCWSTR(pipe_w.as_ptr()),
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        } {
            Ok(h) => break h,
            Err(err) => {
                let last = unsafe { GetLastError() };
                if (last == ERROR_PIPE_BUSY || last == ERROR_FILE_NOT_FOUND)
                    && Instant::now() < deadline
                {
                    if last == ERROR_PIPE_BUSY {
                        unsafe {
                            let _ = WaitNamedPipeW(windows_core::PCWSTR(pipe_w.as_ptr()), 200);
                        }
                    } else {
                        thread::sleep(Duration::from_millis(30));
                    }
                    continue;
                }
                return Err(Win32Error::Windows(err));
            }
        }
    };

    let mut written = 0u32;
    let write_res = unsafe { WriteFile(handle, Some(&bytes), Some(&mut written), None) };
    unsafe {
        let _ = FlushFileBuffers(handle);
        let _ = CloseHandle(handle);
    }
    write_res?;
    if written as usize != bytes.len() {
        return Err(Win32Error::Message(
            "incomplete write to single-instance pipe".into(),
        ));
    }
    Ok(())
}

/// Validates an external `http://` or `https://` URL before opening it with the OS shell.
pub fn validate_external_http_url(url: &str) -> Win32Result<&str> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() >= 4096 {
        return Err(Win32Error::InvalidArgument("invalid external URL length".into()));
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(Win32Error::InvalidArgument(
            "only http:// and https:// URLs can be opened externally".into(),
        ));
    }
    Ok(trimmed)
}

/// Opens an `http://` or `https://` URL in the user's default Windows browser via `ShellExecuteW`.
pub fn open_external_url(url: &str) -> Win32Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_core::{PCWSTR, w};

    let validated = validate_external_http_url(url)?;
    let url_w = crate::error::to_wide_null(validated);
    let hinst = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (hinst.0 as isize) <= 32 {
        return Err(Win32Error::Message(format!(
            "ShellExecuteW failed with code {}",
            hinst.0 as isize
        )));
    }
    Ok(())
}

/// Opens a directory in Windows Explorer via `ShellExecuteW("open")`.
pub fn open_directory_in_explorer(dir: &Path) -> Win32Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_core::{PCWSTR, w};

    if !dir.is_dir() {
        return Err(Win32Error::InvalidArgument(format!(
            "directory does not exist: {}",
            dir.display()
        )));
    }
    let dir_w = crate::error::to_wide_null(&dir.to_string_lossy());
    let hinst = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(dir_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (hinst.0 as isize) <= 32 {
        return Err(Win32Error::Message(format!(
            "ShellExecuteW failed with code {}",
            hinst.0 as isize
        )));
    }
    Ok(())
}

/// Use one absolute shell item so commas and spaces are never command-line separators.
pub fn reveal_file_in_explorer(path: &Path) -> Win32Result<()> {
    use windows::Win32::UI::Shell::SHOpenFolderAndSelectItems;

    let path = std::path::absolute(path)?;
    if path.metadata()?.is_dir() {
        return open_directory_in_explorer(&path);
    }
    // With no child array, the shell opens this item's parent and selects the item.
    with_shell_item(&path, |item| unsafe { SHOpenFolderAndSelectItems(item, None, 0) })?;
    // A newly created Explorer view can drop the selection while enumerating files.
    // Never wait for it on a UI thread or reopen the directory.
    let _ = thread::Builder::new().name("explorer-selection".into()).spawn(move || {
        thread::sleep(Duration::from_millis(350));
        let _ = with_shell_item(&path, |item| unsafe { settle_explorer_selection(item) });
    });
    Ok(())
}

unsafe fn settle_explorer_selection(
    item: *const windows::Win32::UI::Shell::Common::ITEMIDLIST,
) -> windows_core::Result<()> {
    use windows::Win32::{
        System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree, IServiceProvider},
        UI::Shell::{
            IFolderView, ILFindLastID, ILIsParent, IPersistFolder2, IShellBrowser, IShellWindows,
            SID_STopLevelBrowser, SVGIO_ALLVIEW, SVGIO_SELECTION, SVSI_ENSUREVISIBLE, SVSI_FOCUSED,
            SVSI_SELECT, ShellWindows,
        },
    };
    use windows_core::Interface;

    // Shell automation may be unavailable even when the original request succeeded.
    let windows: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)? };
    let select = |i: i32| -> windows_core::Result<bool> {
        unsafe {
            let provider: IServiceProvider = windows.Item(&i.into())?.cast()?;
            let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser)?;
            let view = browser.QueryActiveShellView()?;
            let folder: IFolderView = view.cast()?;
            let parent = folder.GetFolder::<IPersistFolder2>()?.GetCurFolder()?;
            let matches = ILIsParent(parent, item, true).as_bool();
            CoTaskMemFree(Some(parent.cast()));
            if !matches || folder.ItemCount(SVGIO_ALLVIEW)? == 0 {
                return Ok(false);
            }
            if folder.ItemCount(SVGIO_SELECTION)? == 0 {
                let flags = SVSI_SELECT.0 | SVSI_FOCUSED.0 | SVSI_ENSUREVISIBLE.0;
                view.SelectItem(ILFindLastID(item), flags as u32)?;
            }
            Ok(true)
        }
    };
    for delay in [0, 300, 600, 900] {
        thread::sleep(Duration::from_millis(delay));
        let count = unsafe { windows.Count()? };
        if (0..count).rev().any(|i| select(i).unwrap_or(false)) {
            break;
        }
    }
    Ok(())
}

fn with_shell_item(
    path: &Path,
    select: impl FnOnce(*const windows::Win32::UI::Shell::Common::ITEMIDLIST) -> windows_core::Result<()>,
) -> Win32Result<()> {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::SHParseDisplayName};

    let _com = crate::error::ComApartmentGuard::init_sta()?;
    let name = windows_core::HSTRING::from(path.as_os_str());
    let mut item = std::ptr::null_mut();
    unsafe { SHParseDisplayName(&name, None, &mut item, 0, None)? };
    let result = select(item);
    unsafe { CoTaskMemFree(Some(item.cast())) };
    Ok(result?)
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

    #[test]
    fn explorer_resolves_portable_audio_path_as_one_shell_item() {
        use windows::Win32::UI::Shell::SHGetPathFromIDListW;
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("曲目 01, [live] #1.wav");
        std::fs::write(&file, []).unwrap();
        let portable = file.to_string_lossy().replace('\\', "/");
        let path = std::path::absolute(portable).unwrap();
        let mut buffer = [0u16; 260];
        with_shell_item(&path, |item| unsafe {
            SHGetPathFromIDListW(item, &mut buffer).ok()
        }).unwrap();
        let resolved = PathBuf::from(crate::error::wide_buf_to_string(&buffer));
        assert_eq!(resolved.canonicalize().unwrap(), file.canonicalize().unwrap());
    }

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
    fn dynamic_island_region_padding_keeps_the_antialiased_envelope() {
        let shape = create_rounded_window_shape(212, 48, 25);
        let top_plain = shape.iter().find(|rect| rect.y == 0).unwrap().width;
        let padded = pad_window_shape_for_antialias(shape, 212);
        let top_padded = padded.iter().find(|rect| rect.y == 0).unwrap();
        assert!(top_padded.width > top_plain);
        assert_eq!(top_padded.x + top_padded.width, 212 - top_padded.x);
        assert!(padded.iter().all(|rect| rect.x >= 0 && rect.x + rect.width <= 212));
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
            "aurora.tetheme".into(),
            "disc.cue".into(),
            "notes.txt".into(),
        ];
        let cwd = Path::new(r"D:\Music");
        let found = extract_associated_file_paths(&argv, cwd, |_| true);
        assert_eq!(found.len(), 4);
        assert_eq!(found[0].kind, AssociatedFileKind::Audio);
        assert_eq!(found[1].kind, AssociatedFileKind::Plugin);
        assert_eq!(found[2].kind, AssociatedFileKind::Theme);
        assert_eq!(found[3].kind, AssociatedFileKind::Cue);
    }

    #[test]
    fn single_instance_mutex_and_named_pipe_forward_roundtrip() {
        let scope = format!(
            "test-profile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let (default_mutex, default_pipe) = single_instance_names(None);
        let (scoped_mutex, scoped_pipe) = single_instance_names(Some(&scope));
        assert_ne!(default_mutex, scoped_mutex);
        assert_ne!(default_pipe, scoped_pipe);

        let primary = match SingleInstanceLock::acquire(Some(&scope)).expect("acquire primary") {
            SingleInstanceAcquisition::Primary(lock) => lock,
            SingleInstanceAcquisition::Secondary { .. } => panic!("expected primary"),
        };

        // Second acquisition with the same scope must detect ERROR_ALREADY_EXISTS.
        let secondary_pipe =
            match SingleInstanceLock::acquire(Some(&scope)).expect("acquire secondary") {
                SingleInstanceAcquisition::Primary(_) => panic!("expected secondary"),
                SingleInstanceAcquisition::Secondary { pipe_name } => pipe_name,
            };
        assert_eq!(secondary_pipe, primary.pipe_name());

        let mut server =
            SingleInstanceServer::start(primary.pipe_name()).expect("start named pipe server");
        let msg = SingleInstanceMessage {
            cwd: r"D:\Music".into(),
            argv: vec![
                "twilight-echo-gpui.exe".into(),
                "tracks/hello.flac".into(),
                "custom.tetheme".into(),
            ],
        };
        send_single_instance_message(&secondary_pipe, &msg).expect("send forward message");

        let received = server
            .events()
            .recv_timeout(Duration::from_secs(2))
            .expect("receive forwarded message");
        assert_eq!(received, msg);

        server.stop();
        drop(primary);

        // Re-acquiring after dropping primary must succeed again as Primary.
        match SingleInstanceLock::acquire(Some(&scope)).expect("re-acquire primary") {
            SingleInstanceAcquisition::Primary(_) => {}
            SingleInstanceAcquisition::Secondary { .. } => panic!("expected primary after drop"),
        }
    }

    #[test]
    fn extract_associated_file_paths_strips_quotes_and_deduplicates_normalized_paths() {
        let cwd = Path::new(r"D:\Music");
        let quoted_argv = vec![
            "twilight-echo-gpui.exe".into(),
            "\"--safe-mode\"".into(),
            "\"https://example.com/stream.flac\"".into(),
            "\"D:\\path\\demo.flac\"".into(),
            "\"aurora.tetheme\"".into(),
        ];
        let quoted = extract_associated_file_paths(&quoted_argv, cwd, |_| true);
        assert_eq!(quoted.len(), 2);
        assert_eq!(quoted[0].path, PathBuf::from(r"D:\path\demo.flac"));
        assert_eq!(quoted[0].kind, AssociatedFileKind::Audio);
        assert_eq!(quoted[1].path, PathBuf::from(r"D:\Music\aurora.tetheme"));
        assert_eq!(quoted[1].kind, AssociatedFileKind::Theme);

        let dup_argv = vec![
            "twilight-echo-gpui.exe".into(),
            "song.flac".into(),
            r".\SONG.FLAC".into(),
            "sub/../song.flac".into(),
            "D:/Music/song.flac".into(),
        ];
        let deduped = extract_associated_file_paths(&dup_argv, cwd, |_| true);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].path, PathBuf::from(r"D:\Music\song.flac"));
        assert_eq!(deduped[0].kind, AssociatedFileKind::Audio);
    }

    #[test]
    fn single_instance_server_start_connect_stop_stress_loop() {
        let base_scope = format!(
            "stress-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        for iter in 0..40u32 {
            let scope = format!("{base_scope}-{iter}");
            let (_, pipe_name) = single_instance_names(Some(&scope));
            let mut server =
                SingleInstanceServer::start(&pipe_name).expect("start pipe server");
            if iter % 2 == 0 {
                let msg = SingleInstanceMessage {
                    cwd: r"D:\Music".into(),
                    argv: vec!["twilight-echo-gpui.exe".into(), format!("track-{iter}.flac")],
                };
                send_single_instance_message(&pipe_name, &msg).expect("send message");
                let got = server
                    .events()
                    .recv_timeout(Duration::from_secs(2))
                    .expect("receive message");
                assert_eq!(got, msg);
            }
            server.stop();
        }
    }

    #[test]
    fn external_url_and_explorer_reveal_validate_inputs() {
        assert_eq!(
            validate_external_http_url("  https://github.com/Px-asen/Twilight_Echo  ").unwrap(),
            "https://github.com/Px-asen/Twilight_Echo"
        );
        assert!(validate_external_http_url("").is_err());
        assert!(validate_external_http_url("javascript:alert(1)").is_err());
        assert!(validate_external_http_url("file:///C:/Windows/System32/cmd.exe").is_err());

        let missing = Path::new(r"D:\__nonexistent_twilight_probe_dir__\file.bin");
        assert!(open_directory_in_explorer(missing).is_err());
        assert!(reveal_file_in_explorer(missing).is_err());
    }
}
