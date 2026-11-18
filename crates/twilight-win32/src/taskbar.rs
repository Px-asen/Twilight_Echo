//! Windows `ITaskbarList3` thumbnail toolbar (4 buttons: previous, play/pause, next, like).
//!
//! Loads the light/dark `.ico` pairs from disk or embedded `build/smtc/*.ico` assets, queries
//! Windows `UISettings` for system theme polarity, deduplicates updates, and routes `WM_COMMAND`
//! `THBN_CLICKED` button notifications.

use std::collections::HashMap;
use std::path::Path;

use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    ITaskbarList3, THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_ENABLED, THBN_CLICKED,
    THUMBBUTTON, TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, LR_DEFAULTCOLOR, RegisterWindowMessageW,
};
use windows_core::PCWSTR;

use crate::error::{ComApartmentGuard, OwnedIcon, Win32Error, Win32Result, to_wide_null};

pub const THUMBBAR_BTN_PREVIOUS: u32 = 0;
pub const THUMBBAR_BTN_PLAY_PAUSE: u32 = 1;
pub const THUMBBAR_BTN_NEXT: u32 = 2;
pub const THUMBBAR_BTN_FAVORITE: u32 = 3;

static ICO_PREVIOUS: &[u8] = include_bytes!("../../../build/smtc/previous.ico");
static ICO_PREVIOUS_DARK: &[u8] = include_bytes!("../../../build/smtc/previous-dark.ico");
static ICO_PLAY: &[u8] = include_bytes!("../../../build/smtc/play.ico");
static ICO_PLAY_DARK: &[u8] = include_bytes!("../../../build/smtc/play-dark.ico");
static ICO_PAUSE: &[u8] = include_bytes!("../../../build/smtc/pause.ico");
static ICO_PAUSE_DARK: &[u8] = include_bytes!("../../../build/smtc/pause-dark.ico");
static ICO_NEXT: &[u8] = include_bytes!("../../../build/smtc/next.ico");
static ICO_NEXT_DARK: &[u8] = include_bytes!("../../../build/smtc/next-dark.ico");
static ICO_HEART: &[u8] = include_bytes!("../../../build/smtc/heart.ico");
static ICO_HEART_DARK: &[u8] = include_bytes!("../../../build/smtc/heart-dark.ico");
static ICO_HEART_FILLED: &[u8] = include_bytes!("../../../build/smtc/heart-filled.ico");
static ICO_HEART_FILLED_DARK: &[u8] = include_bytes!("../../../build/smtc/heart-filled-dark.ico");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbbarCommand {
    Previous,
    TogglePlay,
    Next,
    ToggleFavorite,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThumbbarState {
    pub enabled: bool,
    pub track_id: Option<String>,
    pub is_playing: bool,
    pub favorite_available: bool,
    pub favorite_liked: bool,
    pub favorite_loading: bool,
    pub dark_system_ui: bool,
}

impl ThumbbarState {
    pub fn has_track(&self) -> bool {
        self.track_id.is_some()
    }

    pub fn signature(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}:{}:{}",
            self.enabled,
            self.track_id.as_deref().unwrap_or(""),
            self.is_playing,
            self.favorite_available,
            self.favorite_liked,
            self.favorite_loading,
            self.dark_system_ui
        )
    }
}

/// Returns the registered `TaskbarButtonCreated` message ID. Windows sends this to a top-level
/// window whenever its taskbar button is created or recreated (e.g. after Explorer restarts).
pub fn taskbar_button_created_message() -> u32 {
    let w = to_wide_null("TaskbarButtonCreated");
    unsafe { RegisterWindowMessageW(PCWSTR(w.as_ptr())) }
}

/// Parses a `WM_COMMAND` `wparam` and returns the corresponding thumbbar command if `HIWORD == THBN_CLICKED`.
pub fn parse_thumbbar_command(wparam: usize) -> Option<ThumbbarCommand> {
    let hi = ((wparam >> 16) & 0xFFFF) as u32;
    if hi != THBN_CLICKED {
        return None;
    }
    let id = (wparam & 0xFFFF) as u32;
    match id {
        THUMBBAR_BTN_PREVIOUS => Some(ThumbbarCommand::Previous),
        THUMBBAR_BTN_PLAY_PAUSE => Some(ThumbbarCommand::TogglePlay),
        THUMBBAR_BTN_NEXT => Some(ThumbbarCommand::Next),
        THUMBBAR_BTN_FAVORITE => Some(ThumbbarCommand::ToggleFavorite),
        _ => None,
    }
}

/// Detects whether Windows Shell / Integrated UI prefers dark colors (`UISettings` Background luminance < 0.5).
pub fn is_system_integrated_ui_dark() -> bool {
    if let Ok(settings) = UISettings::new()
        && let Ok(bg) = settings.GetColorValue(UIColorType::Background)
    {
        let luma = (0.2126 * f32::from(bg.R) + 0.7152 * f32::from(bg.G) + 0.0722 * f32::from(bg.B))
            / 255.0;
        return luma < 0.5;
    }
    true
}

fn embedded_icon_bytes(variant: &str) -> Option<&'static [u8]> {
    match variant {
        "previous" => Some(ICO_PREVIOUS),
        "previous-dark" => Some(ICO_PREVIOUS_DARK),
        "play" => Some(ICO_PLAY),
        "play-dark" => Some(ICO_PLAY_DARK),
        "pause" => Some(ICO_PAUSE),
        "pause-dark" => Some(ICO_PAUSE_DARK),
        "next" => Some(ICO_NEXT),
        "next-dark" => Some(ICO_NEXT_DARK),
        "heart" => Some(ICO_HEART),
        "heart-dark" => Some(ICO_HEART_DARK),
        "heart-filled" => Some(ICO_HEART_FILLED),
        "heart-filled-dark" => Some(ICO_HEART_FILLED_DARK),
        _ => None,
    }
}

/// Parses an `.ico` container and creates a Win32 `HICON` from the best image entry (prefers 32x32 or largest).
pub fn create_hicon_from_ico_bytes(ico: &[u8]) -> Win32Result<OwnedIcon> {
    if ico.len() < 6 {
        return Err(Win32Error::InvalidArgument("ICO header truncated".into()));
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 {
        return Err(Win32Error::InvalidArgument("invalid ICO header".into()));
    }
    let dir_end = 6 + count * 16;
    if ico.len() < dir_end {
        return Err(Win32Error::InvalidArgument(
            "ICO directory truncated".into(),
        ));
    }

    let mut best_slice: Option<&[u8]> = None;
    let mut best_score = 0u32;
    for i in 0..count {
        let entry = &ico[6 + i * 16..6 + (i + 1) * 16];
        let w = if entry[0] == 0 { 256 } else { entry[0] as u32 };
        let h = if entry[1] == 0 { 256 } else { entry[1] as u32 };
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        if offset.checked_add(size).is_some_and(|end| end <= ico.len()) && size > 0 {
            let score = if w == 32 && h == 32 {
                u32::MAX
            } else {
                w.saturating_mul(h)
            };
            if score >= best_score {
                best_score = score;
                best_slice = Some(&ico[offset..offset + size]);
            }
        }
    }

    let payload = best_slice
        .ok_or_else(|| Win32Error::InvalidArgument("ICO contains no valid image entries".into()))?;
    let hicon =
        unsafe { CreateIconFromResourceEx(payload, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR) }?;
    Ok(OwnedIcon(hicon))
}

fn fill_tooltip(buf: &mut [u16; 260], text: &str) {
    buf.fill(0);
    for (dst, unit) in buf.iter_mut().take(259).zip(text.encode_utf16()) {
        *dst = unit;
    }
}

/// Manages `ITaskbarList3` thumbbar buttons for a single main window `HWND`.
pub struct TaskbarThumbbar {
    list: ITaskbarList3,
    hr_initialized: bool,
    icons: HashMap<String, OwnedIcon>,
    asset_dir: Option<std::path::PathBuf>,
    added_for_hwnd: Option<isize>,
    last_signature: String,
    // Must stay last so `list` (and any COM state) is released before `CoUninitialize`.
    _com: ComApartmentGuard,
}

impl TaskbarThumbbar {
    pub fn new(asset_dir: Option<&Path>) -> Win32Result<Self> {
        let com = ComApartmentGuard::init_sta()?;
        let list: ITaskbarList3 =
            unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }?;
        let hr_initialized = unsafe { list.HrInit() }.is_ok();
        Ok(Self {
            list,
            hr_initialized,
            icons: HashMap::new(),
            asset_dir: asset_dir.map(Path::to_path_buf),
            added_for_hwnd: None,
            last_signature: String::new(),
            _com: com,
        })
    }

    fn icon_for(
        &mut self,
        name: &str,
        dark_system_ui: bool,
    ) -> Win32Result<windows::Win32::UI::WindowsAndMessaging::HICON> {
        let variant = if dark_system_ui {
            name.to_string()
        } else {
            format!("{name}-dark")
        };
        if let Some(existing) = self.icons.get(&variant) {
            return Ok(existing.handle());
        }
        let icon = if let Some(dir) = &self.asset_dir {
            let disk_path = dir.join(format!("{variant}.ico"));
            if disk_path.is_file() {
                let bytes = std::fs::read(&disk_path)?;
                create_hicon_from_ico_bytes(&bytes)?
            } else if let Some(embedded) = embedded_icon_bytes(&variant) {
                create_hicon_from_ico_bytes(embedded)?
            } else {
                return Err(Win32Error::InvalidArgument(format!(
                    "missing taskbar icon variant {variant}"
                )));
            }
        } else if let Some(embedded) = embedded_icon_bytes(&variant) {
            create_hicon_from_ico_bytes(embedded)?
        } else {
            return Err(Win32Error::InvalidArgument(format!(
                "missing taskbar icon variant {variant}"
            )));
        };
        let handle = icon.handle();
        self.icons.insert(variant, icon);
        Ok(handle)
    }

    /// Returns `true` when `ITaskbarList3::HrInit` succeeded (Explorer taskbar shell is ready).
    pub fn is_shell_ready(&self) -> bool {
        self.hr_initialized
    }

    /// Resets cached `added_for_hwnd` when Explorer emits `TaskbarButtonCreated` so the next refresh
    /// calls `ThumbBarAddButtons` instead of `ThumbBarUpdateButtons`.
    pub fn on_taskbar_button_created(&mut self) {
        self.hr_initialized = false;
        self.added_for_hwnd = None;
        self.last_signature.clear();
    }

    /// Applies or updates the 4 thumbbar buttons for `hwnd`. Returns `Ok(true)` if the taskbar was
    /// updated, `Ok(false)` if skipped due to identical signature or if Explorer shell is not ready.
    pub fn refresh(&mut self, hwnd: HWND, state: &ThumbbarState, force: bool) -> Win32Result<bool> {
        if hwnd.is_invalid() {
            return Err(Win32Error::InvalidArgument("invalid HWND".into()));
        }
        if !self.hr_initialized {
            if unsafe { self.list.HrInit() }.is_err() {
                return Ok(false);
            }
            self.hr_initialized = true;
        }
        let sig = state.signature();
        let hwnd_raw = hwnd.0 as isize;
        let needs_add = self.added_for_hwnd != Some(hwnd_raw);
        if !force && !needs_add && sig == self.last_signature {
            return Ok(false);
        }

        let dark = state.dark_system_ui;
        let has_track = state.has_track();
        let enabled = state.enabled;

        let prev_icon = self.icon_for("previous", dark)?;
        let play_icon = self.icon_for(if state.is_playing { "pause" } else { "play" }, dark)?;
        let next_icon = self.icon_for("next", dark)?;
        let fav_icon = self.icon_for(
            if state.favorite_liked {
                "heart-filled"
            } else {
                "heart"
            },
            dark,
        )?;

        let mut buttons = [THUMBBUTTON::default(); 4];

        let hidden_or_disabled = |active: bool| {
            if !enabled {
                windows::Win32::UI::Shell::THBF_HIDDEN
            } else if active {
                THBF_ENABLED
            } else {
                THBF_DISABLED
            }
        };

        // Button 0: Previous
        buttons[0].dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
        buttons[0].iId = THUMBBAR_BTN_PREVIOUS;
        buttons[0].hIcon = prev_icon;
        buttons[0].dwFlags = hidden_or_disabled(has_track);
        fill_tooltip(&mut buttons[0].szTip, "上一首");

        // Button 1: Play / Pause
        buttons[1].dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
        buttons[1].iId = THUMBBAR_BTN_PLAY_PAUSE;
        buttons[1].hIcon = play_icon;
        buttons[1].dwFlags = hidden_or_disabled(has_track);
        fill_tooltip(
            &mut buttons[1].szTip,
            if state.is_playing { "暂停" } else { "播放" },
        );

        // Button 2: Next
        buttons[2].dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
        buttons[2].iId = THUMBBAR_BTN_NEXT;
        buttons[2].hIcon = next_icon;
        buttons[2].dwFlags = hidden_or_disabled(has_track);
        fill_tooltip(&mut buttons[2].szTip, "下一首");

        // Button 3: Favorite
        buttons[3].dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
        buttons[3].iId = THUMBBAR_BTN_FAVORITE;
        buttons[3].hIcon = fav_icon;
        buttons[3].dwFlags =
            hidden_or_disabled(has_track && state.favorite_available && !state.favorite_loading);
        let fav_tip = if state.favorite_loading {
            "正在更新喜欢状态"
        } else if state.favorite_liked {
            "取消喜欢"
        } else {
            "喜欢"
        };
        fill_tooltip(&mut buttons[3].szTip, fav_tip);

        unsafe {
            if needs_add {
                self.list.ThumbBarAddButtons(hwnd, &buttons)?;
                self.added_for_hwnd = Some(hwnd_raw);
            } else {
                self.list.ThumbBarUpdateButtons(hwnd, &buttons)?;
            }
        }
        self.last_signature = sig;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_12_embedded_ico_variants_decode_into_valid_hicons() {
        let variants = [
            "previous",
            "previous-dark",
            "play",
            "play-dark",
            "pause",
            "pause-dark",
            "next",
            "next-dark",
            "heart",
            "heart-dark",
            "heart-filled",
            "heart-filled-dark",
        ];
        for v in variants {
            let bytes = embedded_icon_bytes(v).expect("embedded variant must exist");
            let icon = create_hicon_from_ico_bytes(bytes).expect("HICON must decode cleanly");
            assert!(!icon.handle().is_invalid(), "HICON invalid for {v}");
        }
    }

    #[test]
    fn parses_wm_command_thumbbar_clicks_and_deduplicates_state() {
        let mk = |id: u32| ((THBN_CLICKED as usize) << 16) | (id as usize);
        assert_eq!(
            parse_thumbbar_command(mk(0)),
            Some(ThumbbarCommand::Previous)
        );
        assert_eq!(
            parse_thumbbar_command(mk(1)),
            Some(ThumbbarCommand::TogglePlay)
        );
        assert_eq!(parse_thumbbar_command(mk(2)), Some(ThumbbarCommand::Next));
        assert_eq!(
            parse_thumbbar_command(mk(3)),
            Some(ThumbbarCommand::ToggleFavorite)
        );
        assert_eq!(parse_thumbbar_command(0x0001_0001), None);

        let mut bar = TaskbarThumbbar::new(None).expect("ITaskbarList3 CoCreateInstance");
        assert_eq!(bar.added_for_hwnd, None);
        if !bar.is_shell_ready() {
            assert_eq!(
                bar.refresh(HWND(1 as _), &ThumbbarState::default(), false)
                    .expect("graceful noop without explorer shell"),
                false
            );
        }
        bar.on_taskbar_button_created();
        assert!(!bar.is_shell_ready());
        assert_ne!(taskbar_button_created_message(), 0);
    }
}
