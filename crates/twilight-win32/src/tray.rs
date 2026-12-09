//! Windows system tray (`Shell_NotifyIconW`), native context menu (`CreatePopupMenu`),
//! and `360x176` `TrayPlayer` flyout anchor calculation.

use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_NONE, NIIF_NOSOUND,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, HMENU, MENUITEMINFOW, MF_CHECKED,
    MF_ENABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MFT_RADIOCHECK,
    MIIM_FTYPE, MIIM_STATE, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetMenuItemInfoW, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, TranslateMessage, UnregisterClassW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    WM_RBUTTONUP, WNDCLASSW,
};
use windows_core::PCWSTR;

use crate::error::{OwnedIcon, Win32Error, Win32Result, to_wide_null};
use crate::locale::Win32Locale;
use crate::taskbar::create_hicon_from_ico_bytes;

static DEFAULT_APP_ICON: &[u8] = include_bytes!("../../../build/icon.ico");

const TRAY_WINDOW_CLASS: &str = "TwilightEchoRustTrayWindow";
const TRAY_ICON_ID: u32 = 1;
const WM_TRAY_CALLBACK: u32 = WM_APP + 10;
const WM_TRAY_UPDATE: u32 = WM_APP + 11;
const WM_TRAY_SHUTDOWN: u32 = WM_APP + 12;
const WM_TRAY_BALLOON: u32 = WM_APP + 13;

pub const TRAY_PLAYER_WIDTH: i32 = 360;
pub const TRAY_PLAYER_HEIGHT: i32 = 176;
pub const TRAY_PLAYER_EDGE_GAP: i32 = 10;
pub const TRAY_PLAYER_IDLE_UNLOAD_MS: u64 = 15_000;
pub const TRAY_LABEL_MAX_WIDTH: usize = 18;

// Native HMENU command IDs
const CMD_AFTERGLOW_TOGGLE: u32 = 1001;
const CMD_TRACK_HEADER: u32 = 1002;
const CMD_PREVIOUS: u32 = 1003;
const CMD_TOGGLE_PLAY: u32 = 1004;
const CMD_NEXT: u32 = 1005;
const CMD_TOGGLE_FAVORITE: u32 = 1006;
const CMD_MODE_SEQUENTIAL: u32 = 1010;
const CMD_MODE_LIST_LOOP: u32 = 1011;
const CMD_MODE_REPEAT: u32 = 1012;
const CMD_MODE_SHUFFLE: u32 = 1013;
const CMD_MODE_HEART: u32 = 1014;
const CMD_TOGGLE_DESKTOP_LYRICS: u32 = 1020;
const CMD_TOGGLE_DESKTOP_LYRICS_LOCK: u32 = 1021;
const CMD_OPEN_MINI_PLAYER: u32 = 1030;
const CMD_OPEN_SETTINGS: u32 = 1031;
const CMD_QUIT: u32 = 1099;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum TrayPlayMode {
    #[default]
    Sequential,
    ListLoop,
    Repeat,
    Shuffle,
    Heart,
}

impl TrayPlayMode {
    pub const ALL: [(Self, &'static str, u32); 5] = [
        (Self::Sequential, "顺序播放", CMD_MODE_SEQUENTIAL),
        (Self::ListLoop, "列表循环", CMD_MODE_LIST_LOOP),
        (Self::Repeat, "单曲循环", CMD_MODE_REPEAT),
        (Self::Shuffle, "随机播放", CMD_MODE_SHUFFLE),
        (Self::Heart, "心动模式", CMD_MODE_HEART),
    ];

    pub fn label(self) -> &'static str {
        self.localized_label(Win32Locale::ZhCn)
    }

    pub const fn localized_label(self, locale: Win32Locale) -> &'static str {
        match (locale, self) {
            (Win32Locale::ZhCn, Self::Sequential) => "顺序播放",
            (Win32Locale::ZhCn, Self::ListLoop) => "列表循环",
            (Win32Locale::ZhCn, Self::Repeat) => "单曲循环",
            (Win32Locale::ZhCn, Self::Shuffle) => "随机播放",
            (Win32Locale::ZhCn, Self::Heart) => "心动模式",
            (Win32Locale::EnUs, Self::Sequential) => "Sequential",
            (Win32Locale::EnUs, Self::ListLoop) => "Repeat All",
            (Win32Locale::EnUs, Self::Repeat) => "Repeat One",
            (Win32Locale::EnUs, Self::Shuffle) => "Shuffle",
            (Win32Locale::EnUs, Self::Heart) => "Heart Mode",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayMenuState {
    pub track_id: Option<String>,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    pub is_playing: bool,
    pub play_mode: TrayPlayMode,
    pub favorite_available: bool,
    pub favorite_liked: bool,
    pub favorite_loading: bool,
    pub desktop_lyrics_enabled: bool,
    pub desktop_lyrics_locked: bool,
    pub afterglow_active: bool,
    pub afterglow_restore_accelerator: String,
    pub core_system_player_active: bool,
    #[serde(default)]
    pub locale: Win32Locale,
}

impl Default for TrayMenuState {
    fn default() -> Self {
        Self {
            track_id: None,
            track_title: None,
            track_artist: None,
            is_playing: false,
            play_mode: TrayPlayMode::Sequential,
            favorite_available: false,
            favorite_liked: false,
            favorite_loading: false,
            desktop_lyrics_enabled: false,
            desktop_lyrics_locked: false,
            afterglow_active: false,
            afterglow_restore_accelerator: "Ctrl+Shift+E".to_string(),
            core_system_player_active: true,
            locale: Win32Locale::ZhCn,
        }
    }
}

impl TrayMenuState {
    pub fn has_track(&self) -> bool {
        self.track_id.is_some() || self.track_title.as_deref().is_some_and(|t| !t.is_empty())
    }

    pub fn signature(&self) -> String {
        format!(
            "{}|{}|{}|{}|{:?}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.track_id.as_deref().unwrap_or(""),
            self.track_title.as_deref().unwrap_or(""),
            self.track_artist.as_deref().unwrap_or(""),
            self.is_playing,
            self.play_mode,
            self.favorite_available,
            self.favorite_liked,
            self.favorite_loading,
            self.desktop_lyrics_enabled,
            self.desktop_lyrics_locked,
            self.afterglow_active,
            self.afterglow_restore_accelerator,
            self.locale.code(),
        )
    }

    pub fn tooltip(&self) -> String {
        let Some(title) = self.track_title.as_deref().filter(|s| !s.is_empty()) else {
            return "Twilight Echo".to_string();
        };
        if let Some(artist) = self.track_artist.as_deref().filter(|s| !s.is_empty()) {
            format!("{title} - {artist}")
        } else {
            title.to_string()
        }
    }

    pub fn truncated_track_label(&self) -> String {
        let Some(title) = self.track_title.as_deref().filter(|s| !s.is_empty()) else {
            return self.locale.l("暂无播放", "Nothing Playing").to_string();
        };
        let full = if let Some(artist) = self.track_artist.as_deref().filter(|s| !s.is_empty()) {
            format!("{title} - {artist}")
        } else {
            title.to_string()
        };
        truncate_tray_label(&full, TRAY_LABEL_MAX_WIDTH)
    }
}

/// Truncates a label using 2-column width for non-ASCII / CJK characters and 1-column width for ASCII,
/// appending `…` when exceeding `max_width` (matching `shortcutsTray.ts` `truncateTrayLabel`).
pub fn truncate_tray_label(label: &str, max_width: usize) -> String {
    let mut width = 0usize;
    let mut result = String::new();
    let limit = max_width.saturating_sub(2);
    for ch in label.chars() {
        let char_width = if (ch as u32) > 0x7f { 2 } else { 1 };
        if width + char_width > limit {
            result.push('…');
            return result;
        }
        result.push(ch);
        width += char_width;
    }
    result
}

pub fn format_restore_accelerator_label(accelerator: &str) -> String {
    accelerator.replace("CommandOrControl", "Ctrl")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Computes the `360x176` `TrayPlayer` flyout bounds anchored near the tray icon and clamped
/// inside `work_area` with a `10px` edge gap (matching `trayPlayer.ts`).
pub fn tray_player_flyout_bounds(
    tray_bounds: Option<TrayBounds>,
    work_area: TrayBounds,
) -> TrayBounds {
    let anchor_x = tray_bounds
        .map(|b| b.x + b.width / 2)
        .unwrap_or(work_area.x + work_area.width);
    let preferred_x = anchor_x - TRAY_PLAYER_WIDTH / 2;
    let min_x = work_area.x + TRAY_PLAYER_EDGE_GAP;
    let max_x =
        (work_area.x + work_area.width - TRAY_PLAYER_WIDTH - TRAY_PLAYER_EDGE_GAP).max(min_x);
    let x = preferred_x.clamp(min_x, max_x);

    let y = if let Some(tb) = tray_bounds
        && tb.y < work_area.y + work_area.height / 2
    {
        work_area.y + TRAY_PLAYER_EDGE_GAP
    } else {
        work_area.y + work_area.height - TRAY_PLAYER_HEIGHT - TRAY_PLAYER_EDGE_GAP
    };

    TrayBounds {
        x,
        y,
        width: TRAY_PLAYER_WIDTH,
        height: TRAY_PLAYER_HEIGHT,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayMenuEntryKind {
    Normal,
    Separator,
    Checkbox { checked: bool },
    Radio { checked: bool },
    Submenu(Vec<TrayMenuEntry>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuEntry {
    pub id: u32,
    pub label: String,
    pub enabled: bool,
    pub kind: TrayMenuEntryKind,
}

/// Builds the full structured tray context menu template from `TrayMenuState`.
pub fn build_tray_menu_entries(state: &TrayMenuState) -> Vec<TrayMenuEntry> {
    let locale = state.locale;
    let has_track = state.has_track();
    let favorite_enabled = has_track && state.favorite_available && !state.favorite_loading;
    let afterglow = state.afterglow_active;

    let afterglow_entry = if afterglow {
        let accel = format_restore_accelerator_label(&state.afterglow_restore_accelerator);
        TrayMenuEntry {
            id: CMD_AFTERGLOW_TOGGLE,
            label: if locale.is_en() {
                format!("Restore Window ({accel})")
            } else {
                format!("恢复界面（{accel}）")
            },
            enabled: true,
            kind: TrayMenuEntryKind::Normal,
        }
    } else {
        TrayMenuEntry {
            id: CMD_AFTERGLOW_TOGGLE,
            label: locale
                .l(
                    "进入余晖模式（后台播放）",
                    "Enter Afterglow Mode (Background Playback)",
                )
                .to_string(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        }
    };

    let play_mode_items = TrayPlayMode::ALL
        .iter()
        .map(|&(mode, _, id)| TrayMenuEntry {
            id,
            label: mode.localized_label(locale).to_string(),
            enabled: state.core_system_player_active
                || !afterglow
                || (mode != TrayPlayMode::Shuffle && mode != TrayPlayMode::Heart),
            kind: TrayMenuEntryKind::Radio {
                checked: mode == state.play_mode,
            },
        })
        .collect();

    vec![
        afterglow_entry,
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_TRACK_HEADER,
            label: state.truncated_track_label(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_PREVIOUS,
            label: locale.l("上一首", "Previous").to_string(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: CMD_TOGGLE_PLAY,
            label: if state.is_playing {
                locale.l("暂停", "Pause")
            } else {
                locale.l("播放", "Play")
            }
            .to_string(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: CMD_NEXT,
            label: locale.l("下一首", "Next").to_string(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: CMD_TOGGLE_FAVORITE,
            label: if state.favorite_liked {
                locale.l("取消喜欢", "Remove Favorite")
            } else {
                locale.l("喜欢", "Favorite")
            }
            .to_string(),
            enabled: favorite_enabled,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: 0,
            label: locale.l("播放模式", "Play Mode").to_string(),
            enabled: true,
            kind: TrayMenuEntryKind::Submenu(play_mode_items),
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_TOGGLE_DESKTOP_LYRICS,
            label: locale.l("桌面歌词", "Desktop Lyrics").to_string(),
            enabled: !afterglow,
            kind: TrayMenuEntryKind::Checkbox {
                checked: state.desktop_lyrics_enabled,
            },
        },
        TrayMenuEntry {
            id: CMD_TOGGLE_DESKTOP_LYRICS_LOCK,
            label: locale.l("锁定桌面歌词", "Lock Desktop Lyrics").to_string(),
            enabled: !afterglow && state.desktop_lyrics_enabled,
            kind: TrayMenuEntryKind::Checkbox {
                checked: state.desktop_lyrics_locked,
            },
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_OPEN_MINI_PLAYER,
            label: locale.l("迷你播放器", "Mini Player").to_string(),
            enabled: !afterglow,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_OPEN_SETTINGS,
            label: locale.l("设置", "Settings").to_string(),
            enabled: true,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_QUIT,
            label: locale.l("退出", "Quit").to_string(),
            enabled: true,
            kind: TrayMenuEntryKind::Normal,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEvent {
    LeftClick { tray_rect: Option<TrayBounds> },
    DoubleClick,
    ToggleAfterglow,
    RestoreMainWindow,
    Previous,
    TogglePlay,
    Next,
    ToggleFavorite,
    SetPlayMode(TrayPlayMode),
    ToggleDesktopLyrics,
    ToggleDesktopLyricsLock,
    OpenMiniPlayer,
    OpenSettings,
    Quit,
}

fn command_id_to_event(cmd_id: u32) -> Option<TrayEvent> {
    match cmd_id {
        CMD_AFTERGLOW_TOGGLE => Some(TrayEvent::ToggleAfterglow),
        CMD_TRACK_HEADER => Some(TrayEvent::RestoreMainWindow),
        CMD_PREVIOUS => Some(TrayEvent::Previous),
        CMD_TOGGLE_PLAY => Some(TrayEvent::TogglePlay),
        CMD_NEXT => Some(TrayEvent::Next),
        CMD_TOGGLE_FAVORITE => Some(TrayEvent::ToggleFavorite),
        CMD_MODE_SEQUENTIAL => Some(TrayEvent::SetPlayMode(TrayPlayMode::Sequential)),
        CMD_MODE_LIST_LOOP => Some(TrayEvent::SetPlayMode(TrayPlayMode::ListLoop)),
        CMD_MODE_REPEAT => Some(TrayEvent::SetPlayMode(TrayPlayMode::Repeat)),
        CMD_MODE_SHUFFLE => Some(TrayEvent::SetPlayMode(TrayPlayMode::Shuffle)),
        CMD_MODE_HEART => Some(TrayEvent::SetPlayMode(TrayPlayMode::Heart)),
        CMD_TOGGLE_DESKTOP_LYRICS => Some(TrayEvent::ToggleDesktopLyrics),
        CMD_TOGGLE_DESKTOP_LYRICS_LOCK => Some(TrayEvent::ToggleDesktopLyricsLock),
        CMD_OPEN_MINI_PLAYER => Some(TrayEvent::OpenMiniPlayer),
        CMD_OPEN_SETTINGS => Some(TrayEvent::OpenSettings),
        CMD_QUIT => Some(TrayEvent::Quit),
        _ => None,
    }
}

/// RAII wrapper around a Win32 `HMENU` built from [`build_tray_menu_entries`].
pub struct NativePopupMenu {
    hmenu: HMENU,
}

impl NativePopupMenu {
    pub fn build(entries: &[TrayMenuEntry]) -> Win32Result<Self> {
        let hmenu = unsafe { CreatePopupMenu() }?;
        if let Err(err) = populate_menu(hmenu, entries) {
            unsafe {
                let _ = DestroyMenu(hmenu);
            }
            return Err(err);
        }
        Ok(Self { hmenu })
    }

    pub fn handle(&self) -> HMENU {
        self.hmenu
    }
}

impl Drop for NativePopupMenu {
    fn drop(&mut self) {
        if !self.hmenu.is_invalid() {
            unsafe {
                let _ = DestroyMenu(self.hmenu);
            }
        }
    }
}

fn populate_menu(hmenu: HMENU, entries: &[TrayMenuEntry]) -> Win32Result<()> {
    for entry in entries {
        match &entry.kind {
            TrayMenuEntryKind::Separator => {
                unsafe { AppendMenuW(hmenu, MF_SEPARATOR, 0, None)? };
            }
            TrayMenuEntryKind::Submenu(children) => {
                let sub = unsafe { CreatePopupMenu() }?;
                if let Err(err) = populate_menu(sub, children) {
                    unsafe {
                        let _ = DestroyMenu(sub);
                    }
                    return Err(err);
                }
                let text_w = to_wide_null(&entry.label);
                let flags = MF_POPUP | if entry.enabled { MF_ENABLED } else { MF_GRAYED };
                if let Err(err) =
                    unsafe { AppendMenuW(hmenu, flags, sub.0 as usize, PCWSTR(text_w.as_ptr())) }
                {
                    unsafe {
                        let _ = DestroyMenu(sub);
                    }
                    return Err(err.into());
                }
            }
            TrayMenuEntryKind::Normal => {
                let text_w = to_wide_null(&entry.label);
                let flags = MF_STRING | if entry.enabled { MF_ENABLED } else { MF_GRAYED };
                unsafe {
                    AppendMenuW(hmenu, flags, entry.id as usize, PCWSTR(text_w.as_ptr()))?;
                }
            }
            TrayMenuEntryKind::Checkbox { checked } => {
                let text_w = to_wide_null(&entry.label);
                let mut flags = MF_STRING | if entry.enabled { MF_ENABLED } else { MF_GRAYED };
                flags |= if *checked { MF_CHECKED } else { MF_UNCHECKED };
                unsafe {
                    AppendMenuW(hmenu, flags, entry.id as usize, PCWSTR(text_w.as_ptr()))?;
                }
            }
            TrayMenuEntryKind::Radio { checked } => {
                let text_w = to_wide_null(&entry.label);
                let mut flags = MF_STRING | if entry.enabled { MF_ENABLED } else { MF_GRAYED };
                if *checked {
                    flags |= MF_CHECKED;
                }
                unsafe {
                    AppendMenuW(hmenu, flags, entry.id as usize, PCWSTR(text_w.as_ptr()))?;
                    let mii = MENUITEMINFOW {
                        cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                        fMask: MIIM_FTYPE | MIIM_STATE,
                        fType: MFT_RADIOCHECK,
                        fState: if *checked {
                            windows::Win32::UI::WindowsAndMessaging::MFS_CHECKED
                        } else {
                            windows::Win32::UI::WindowsAndMessaging::MFS_UNCHECKED
                        } | if !entry.enabled {
                            windows::Win32::UI::WindowsAndMessaging::MFS_GRAYED
                        } else {
                            windows::Win32::UI::WindowsAndMessaging::MFS_ENABLED
                        },
                        ..Default::default()
                    };
                    let _ = SetMenuItemInfoW(hmenu, entry.id, false, &mii);
                }
            }
        }
    }
    Ok(())
}

struct TrayWorkerState {
    hwnd: HWND,
    _icon: OwnedIcon,
    menu_state: TrayMenuState,
    last_signature: String,
    tx: Sender<TrayEvent>,
    taskbar_created_msg: u32,
    icon_added: bool,
}

impl TrayWorkerState {
    fn query_tray_rect(&self) -> Option<TrayBounds> {
        if !self.icon_added {
            return None;
        }
        let ident = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        let rect: RECT = unsafe { Shell_NotifyIconGetRect(&ident) }.ok()?;
        Some(TrayBounds {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        })
    }

    fn apply_tooltip(&self) {
        if !self.icon_added {
            return;
        }
        let mut nid =
            build_notify_icon_data(self.hwnd, self._icon.handle(), &self.menu_state.tooltip());
        nid.uFlags = NIF_TIP | NIF_SHOWTIP;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn show_context_menu(&self) {
        let entries = build_tray_menu_entries(&self.menu_state);
        let Ok(menu) = NativePopupMenu::build(&entries) else {
            return;
        };
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return;
        }
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
        }
        let flags = (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0;
        let cmd = unsafe { TrackPopupMenuEx(menu.handle(), flags, pt.x, pt.y, self.hwnd, None) };
        if cmd.as_bool()
            && let Some(ev) = command_id_to_event(cmd.0 as u32)
        {
            let _ = self.tx.send(ev);
        }
    }
}

fn fill_nid_tip(buf: &mut [u16; 128], tip: &str) {
    buf.fill(0);
    for (dst, unit) in buf.iter_mut().take(127).zip(tip.encode_utf16()) {
        *dst = unit;
    }
}

fn fill_wide_slice(buf: &mut [u16], text: &str) {
    buf.fill(0);
    if let Some((last, head)) = buf.split_last_mut() {
        let _ = last;
        for (dst, unit) in head.iter_mut().zip(text.encode_utf16()) {
            *dst = unit;
        }
    }
}

struct TrayBalloonPayload {
    title: String,
    body: String,
    silent: bool,
}

fn build_notify_icon_data(
    hwnd: HWND,
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
    tooltip: &str,
) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: WM_TRAY_CALLBACK,
        hIcon: hicon,
        ..Default::default()
    };
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    fill_nid_tip(&mut nid.szTip, tooltip);
    nid
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
        )
    } as *mut TrayWorkerState;

    match msg {
        WM_TRAY_CALLBACK => {
            if !ptr.is_null() {
                let state = unsafe { &*ptr };
                let event_code = (lparam.0 & 0xFFFF) as u32;
                match event_code {
                    WM_LBUTTONUP => {
                        let _ = state.tx.send(TrayEvent::LeftClick {
                            tray_rect: state.query_tray_rect(),
                        });
                    }
                    WM_LBUTTONDBLCLK => {
                        let _ = state.tx.send(TrayEvent::DoubleClick);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        state.show_context_menu();
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_TRAY_UPDATE => {
            if lparam.0 != 0 {
                let next_state = unsafe { Box::from_raw(lparam.0 as *mut TrayMenuState) };
                if !ptr.is_null() {
                    let state = unsafe { &mut *ptr };
                    let sig = next_state.signature();
                    if sig != state.last_signature {
                        state.last_signature = sig;
                        state.menu_state = *next_state;
                        state.apply_tooltip();
                    }
                }
            }
            LRESULT(0)
        }
        WM_TRAY_SHUTDOWN | WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_TRAY_BALLOON => {
            if lparam.0 != 0 {
                let payload = unsafe { Box::from_raw(lparam.0 as *mut TrayBalloonPayload) };
                if !ptr.is_null() {
                    let state = unsafe { &*ptr };
                    if state.icon_added {
                        let mut nid = build_notify_icon_data(
                            hwnd,
                            state._icon.handle(),
                            &state.menu_state.tooltip(),
                        );
                        nid.uFlags = NIF_INFO;
                        fill_wide_slice(&mut nid.szInfoTitle, &payload.title);
                        fill_wide_slice(&mut nid.szInfo, &payload.body);
                        nid.dwInfoFlags = if payload.silent {
                            NIIF_INFO | NIIF_NOSOUND
                        } else {
                            NIIF_INFO | NIIF_NONE
                        };
                        unsafe {
                            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        msg if !ptr.is_null()
            && unsafe {
                (*ptr).taskbar_created_msg != 0 && msg == (*ptr).taskbar_created_msg
            } =>
        {
            let state = unsafe { &mut *ptr };
            let nid = build_notify_icon_data(hwnd, state._icon.handle(), &state.menu_state.tooltip());
            if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool() {
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
                }
                state.icon_added = true;
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

struct ActiveTrayWorker {
    hwnd_raw: isize,
    alive: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl ActiveTrayWorker {
    fn shutdown(&mut self) {
        self.alive.store(false, Ordering::Release);
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        if !hwnd.is_invalid() {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_TRAY_SHUTDOWN, WPARAM(0), LPARAM(0)) };
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for ActiveTrayWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Manages the Win32 `Shell_NotifyIconW` system tray icon and native context menu on a dedicated
/// message-loop thread.
pub struct SystemTrayHost {
    event_tx: Sender<TrayEvent>,
    event_rx: Receiver<TrayEvent>,
    worker: Mutex<Option<ActiveTrayWorker>>,
}

impl SystemTrayHost {
    pub fn new() -> Self {
        let (event_tx, event_rx) = unbounded();
        Self {
            event_tx,
            event_rx,
            worker: Mutex::new(None),
        }
    }

    /// Starts the tray icon using `icon_path` if present or the embedded `build/icon.ico`.
    pub fn start(&self, icon_path: Option<&Path>, initial: TrayMenuState) -> Win32Result<()> {
        let mut guard = self.worker.lock();
        if let Some(w) = guard.as_ref()
            && w.alive.load(Ordering::Acquire)
        {
            return Ok(());
        }
        *guard = None;

        let icon_bytes = match icon_path {
            Some(p) if p.is_file() => std::fs::read(p)?,
            _ => DEFAULT_APP_ICON.to_vec(),
        };
        let tx = self.event_tx.clone();
        let alive = Arc::new(AtomicBool::new(true));
        let alive_worker = alive.clone();
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Win32Result<isize>>(1);

        let join = thread::Builder::new()
            .name("twilight-tray-win32".into())
            .spawn(move || {
                run_tray_thread(icon_bytes, initial, tx, alive_worker, ready_tx);
            })
            .map_err(Win32Error::Io)?;

        match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(hwnd_raw)) => {
                *guard = Some(ActiveTrayWorker {
                    hwnd_raw,
                    alive,
                    join: Some(join),
                });
                Ok(())
            }
            Ok(Err(err)) => {
                alive.store(false, Ordering::Release);
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                alive.store(false, Ordering::Release);
                let _ = join.join();
                Err(Win32Error::Timeout("tray host startup timed out".into()))
            }
        }
    }

    pub fn update(&self, state: TrayMenuState) -> bool {
        let guard = self.worker.lock();
        let Some(w) = guard.as_ref() else {
            return false;
        };
        if !w.alive.load(Ordering::Acquire) {
            return false;
        }
        let hwnd = HWND(w.hwnd_raw as *mut c_void);
        if hwnd.is_invalid() {
            return false;
        }
        let raw = Box::into_raw(Box::new(state));
        let res =
            unsafe { PostMessageW(Some(hwnd), WM_TRAY_UPDATE, WPARAM(0), LPARAM(raw as isize)) };
        if res.is_err() {
            unsafe {
                drop(Box::from_raw(raw));
            }
            return false;
        }
        true
    }

    pub fn events(&self) -> &Receiver<TrayEvent> {
        &self.event_rx
    }

    /// Displays a Win32 tray balloon notification (`NIF_INFO`) when WinRT toast delivery is
    /// unavailable (for example in unpackaged/headless environments).
    pub fn show_balloon(&self, title: &str, body: &str, silent: bool) -> bool {
        let guard = self.worker.lock();
        let Some(w) = guard.as_ref() else {
            return false;
        };
        if !w.alive.load(Ordering::Acquire) {
            return false;
        }
        let hwnd = HWND(w.hwnd_raw as *mut c_void);
        if hwnd.is_invalid() {
            return false;
        }
        let raw = Box::into_raw(Box::new(TrayBalloonPayload {
            title: title.to_string(),
            body: body.to_string(),
            silent,
        }));
        let res = unsafe {
            PostMessageW(
                Some(hwnd),
                WM_TRAY_BALLOON,
                WPARAM(0),
                LPARAM(raw as isize),
            )
        };
        if res.is_err() {
            unsafe {
                drop(Box::from_raw(raw));
            }
            return false;
        }
        true
    }

    pub fn stop(&self) {
        let mut w = self.worker.lock().take();
        if let Some(ref mut active) = w {
            active.shutdown();
        }
    }
}

impl Default for SystemTrayHost {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SystemTrayHost {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_tray_thread(
    icon_bytes: Vec<u8>,
    initial: TrayMenuState,
    tx: Sender<TrayEvent>,
    alive: Arc<AtomicBool>,
    ready_tx: Sender<Win32Result<isize>>,
) {
    let icon = match create_hicon_from_ico_bytes(&icon_bytes) {
        Ok(i) => i,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };

    let class_w = to_wide_null(TRAY_WINDOW_CLASS);
    let title_w = to_wide_null("Twilight Echo Tray");
    let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let hinstance: HINSTANCE = hmod.into();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinstance,
        lpszClassName: PCWSTR(class_w.as_ptr()),
        ..Default::default()
    };
    let atom = unsafe { RegisterClassW(&wc) };
    if atom == 0 {
        let last_err = windows_core::Error::from_thread();
        if last_err.code().0 as u32 != 0x8007_0582 {
            let _ = ready_tx.send(Err(Win32Error::Windows(last_err)));
            return;
        }
    }

    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(h) => h,
        Err(err) => {
            let _ = ready_tx.send(Err(Win32Error::Windows(err)));
            return;
        }
    };

    let taskbar_created_w = to_wide_null("TaskbarCreated");
    let taskbar_created_msg = unsafe { RegisterWindowMessageW(PCWSTR(taskbar_created_w.as_ptr())) };

    let nid = build_notify_icon_data(hwnd, icon.handle(), &initial.tooltip());
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
    if added {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
        }
    } else {
        // Isolated desktops (e.g. WinSta0\exebox-*) or pre-Explorer sessions lack Shell_TrayWnd.
        // Keep the message window alive so tray callbacks and TaskbarCreated recovery still work.
        let shell_tray = to_wide_null("Shell_TrayWnd");
        let has_shell_taskbar = unsafe { FindWindowW(PCWSTR(shell_tray.as_ptr()), None) }
            .is_ok_and(|h| !h.is_invalid());
        if has_shell_taskbar {
            let _ = unsafe { DestroyWindow(hwnd) };
            let _ = unsafe { UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance)) };
            let _ = ready_tx.send(Err(Win32Error::Message(
                "Shell_NotifyIconW(NIM_ADD) failed".into(),
            )));
            return;
        }
    }

    let initial_sig = initial.signature();
    let state_ptr = Box::into_raw(Box::new(TrayWorkerState {
        hwnd,
        _icon: icon,
        menu_state: initial,
        last_signature: initial_sig,
        tx,
        taskbar_created_msg,
        icon_added: added,
    }));
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            state_ptr as isize,
        );
    }

    let _ = ready_tx.send(Ok(hwnd.0 as isize));

    let mut msg = MSG::default();
    while alive.load(Ordering::Acquire) {
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    alive.store(false, Ordering::Release);
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            0,
        );
        let state = Box::from_raw(state_ptr);
        if state.icon_added {
            let mut del = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            del.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_DELETE, &del);
        }
        drop(state);
        let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_cjk_labels_by_column_width_and_computes_flyout_bounds() {
        assert_eq!(truncate_tray_label("Hello", 18), "Hello");
        // 8 CJK chars = 16 columns (within limit 18 - 2 = 16)
        assert_eq!(truncate_tray_label("夜曲周杰伦专辑", 18), "夜曲周杰伦专辑");
        // Exceeding 16 columns gets truncated with ellipsis
        assert_eq!(
            truncate_tray_label("夜曲 - 周杰伦（十一月的萧邦）", 18),
            "夜曲 - 周杰伦（…"
        );

        let work = TrayBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        let tray_bottom = TrayBounds {
            x: 1750,
            y: 1040,
            width: 32,
            height: 40,
        };
        let flyout = tray_player_flyout_bounds(Some(tray_bottom), work);
        assert_eq!(flyout.width, 360);
        assert_eq!(flyout.height, 176);
        assert_eq!(flyout.x, 1920 - 360 - 10);
        assert_eq!(flyout.y, 1032 - 176 - 10);

        // Top taskbar placement
        let tray_top = TrayBounds {
            x: 900,
            y: 10,
            width: 32,
            height: 40,
        };
        let flyout_top = tray_player_flyout_bounds(Some(tray_top), work);
        assert_eq!(flyout_top.y, 10);
        assert_eq!(flyout_top.x, 916 - 180);
    }

    #[test]
    fn builds_and_destroys_native_hmenu_with_afterglow_and_radio_rules() {
        let mut state = TrayMenuState {
            track_id: Some("t1".into()),
            track_title: Some("Starlight".into()),
            track_artist: Some("Muse".into()),
            is_playing: true,
            play_mode: TrayPlayMode::Shuffle,
            favorite_available: true,
            favorite_liked: true,
            desktop_lyrics_enabled: true,
            afterglow_active: true,
            core_system_player_active: false,
            ..Default::default()
        };
        let entries = build_tray_menu_entries(&state);
        assert!(entries[0].label.contains("恢复界面"));
        assert!(!entries[11].enabled); // desktop lyrics disabled during afterglow
        let menu = NativePopupMenu::build(&entries).expect("HMENU creation");
        assert!(!menu.handle().is_invalid());
        drop(menu);

        state.afterglow_active = false;
        let entries2 = build_tray_menu_entries(&state);
        assert_eq!(entries2[0].label, "进入余晖模式（后台播放）");
        assert!(entries2[11].enabled);
        let menu2 = NativePopupMenu::build(&entries2).expect("HMENU creation 2");
        assert!(!menu2.handle().is_invalid());

        let en_empty = TrayMenuState {
            locale: Win32Locale::EnUs,
            ..Default::default()
        };
        assert_eq!(en_empty.truncated_track_label(), "Nothing Playing");
        let en_entries = build_tray_menu_entries(&en_empty);
        assert_eq!(
            en_entries[0].label,
            "Enter Afterglow Mode (Background Playback)"
        );
        assert_eq!(en_entries[2].label, "Nothing Playing");
        assert_eq!(en_entries[4].label, "Previous");
        assert_eq!(en_entries[5].label, "Play");
        assert_eq!(en_entries[9].label, "Play Mode");
        assert_eq!(en_entries[11].label, "Desktop Lyrics");
        assert_eq!(en_entries[14].label, "Mini Player");
        assert_eq!(en_entries[16].label, "Settings");
        assert_eq!(en_entries[18].label, "Quit");
        assert_eq!(
            TrayPlayMode::ListLoop.localized_label(Win32Locale::EnUs),
            "Repeat All"
        );
    }
}
