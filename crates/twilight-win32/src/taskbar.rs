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
    ITaskbarList3, TBPFLAG, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL,
    TBPF_PAUSED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_ENABLED, THBN_CLICKED,
    THUMBBUTTON, TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, LR_DEFAULTCOLOR, RegisterWindowMessageW,
};
use windows_core::PCWSTR;

use crate::error::{ComApartmentGuard, OwnedIcon, Win32Error, Win32Result, to_wide_null};
use crate::locale::Win32Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarEvent {
    Created,
    Command(ThumbbarCommand),
    BrowserHistory { forward: bool, at: std::time::Instant },
}

/// Main HWND subclass for taskbar notifications and Windows browser back/forward keys.
pub struct TaskbarWindowHook {
    hwnd: HWND,
    sender: Box<crossbeam_channel::Sender<TaskbarEvent>>,
    receiver: crossbeam_channel::Receiver<TaskbarEvent>,
}

unsafe extern "system" fn taskbar_subclass(
    hwnd: HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _: usize,
    data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{WM_COMMAND, WM_NCDESTROY};
    let sender = unsafe { &*(data as *const crossbeam_channel::Sender<TaskbarEvent>) };
    if message == windows::Win32::UI::WindowsAndMessaging::WM_APPCOMMAND {
        // GET_APPCOMMAND_LPARAM excludes the high four device-type bits.
        match ((lparam.0 as usize >> 16) & 0x0fff) as u16 {
            command @ (1 | 2) => {
                let _ = sender.send(TaskbarEvent::BrowserHistory { forward: command == 2, at: std::time::Instant::now() });
                return windows::Win32::Foundation::LRESULT(1);
            }
            _ => {}
        }
    }
    // A scroll view or floating panel may own GPUI's hitbox; side buttons are window
    // shortcuts. Leave the ordinary mouse release to GPUI to balance its mouse-down.
    if message == windows::Win32::UI::WindowsAndMessaging::WM_XBUTTONUP {
        let button = (wparam.0 >> 16) & 0xffff;
        if matches!(button, 1 | 2) {
            let _ = sender.send(TaskbarEvent::BrowserHistory { forward: button == 2, at: std::time::Instant::now() });
        }
    }
    if message == taskbar_button_created_message() {
        let _ = sender.send(TaskbarEvent::Created);
    }
    if message == WM_COMMAND
        && let Some(command) = parse_thumbbar_command(wparam.0)
    {
        let _ = sender.send(TaskbarEvent::Command(command));
    }
    if message == WM_NCDESTROY {
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(taskbar_subclass), 0x5445);
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

impl TaskbarWindowHook {
    pub fn install(hwnd: HWND) -> Win32Result<Self> {
        let (sender, receiver) = crossbeam_channel::unbounded();
        let sender = Box::new(sender);
        unsafe {
            windows::Win32::UI::Shell::SetWindowSubclass(
                hwnd,
                Some(taskbar_subclass),
                0x5445,
                &*sender as *const _ as usize,
            )
            .ok()?;
        }
        Ok(Self {
            hwnd,
            sender,
            receiver,
        })
    }
    pub fn events(&self) -> &crossbeam_channel::Receiver<TaskbarEvent> {
        &self.receiver
    }
}
impl Drop for TaskbarWindowHook {
    fn drop(&mut self) {
        // Keep the callback data allocated until Windows has stopped referencing it.
        unsafe {
            let _ = windows::Win32::UI::Shell::RemoveWindowSubclass(
                self.hwnd,
                Some(taskbar_subclass),
                0x5445,
            );
        }
        let _ = &self.sender;
    }
}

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
    pub locale: Win32Locale,
}

impl ThumbbarState {
    pub fn has_track(&self) -> bool {
        self.track_id.is_some()
    }

    pub fn signature(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}:{}:{}:{}",
            self.enabled,
            self.track_id.as_deref().unwrap_or(""),
            self.is_playing,
            self.favorite_available,
            self.favorite_liked,
            self.favorite_loading,
            self.dark_system_ui,
            self.locale.code()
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskbarProgressState {
    #[default]
    NoProgress,
    Indeterminate,
    Normal,
    Error,
    Paused,
}

impl TaskbarProgressState {
    pub fn to_tbpflag(self) -> TBPFLAG {
        match self {
            Self::NoProgress => TBPF_NOPROGRESS,
            Self::Indeterminate => TBPF_INDETERMINATE,
            Self::Normal => TBPF_NORMAL,
            Self::Error => TBPF_ERROR,
            Self::Paused => TBPF_PAUSED,
        }
    }
}

/// Manages `ITaskbarList3` thumbbar buttons and taskbar progress for a single main window `HWND`.
pub struct TaskbarThumbbar {
    list: ITaskbarList3,
    hr_initialized: bool,
    icons: HashMap<String, OwnedIcon>,
    asset_dir: Option<std::path::PathBuf>,
    added_for_hwnd: Option<isize>,
    last_signature: String,
    last_progress_sig: Option<(isize, TaskbarProgressState, u64, u64)>,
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
            last_progress_sig: None,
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
    /// calls `ThumbBarAddButtons` instead of `ThumbBarUpdateButtons`, and clears cached progress.
    pub fn on_taskbar_button_created(&mut self) {
        self.hr_initialized = false;
        self.added_for_hwnd = None;
        self.last_signature.clear();
        self.last_progress_sig = None;
    }

    fn normalize_progress_args(
        state: TaskbarProgressState,
        completed: u64,
        total: u64,
    ) -> (u64, u64) {
        match state {
            TaskbarProgressState::NoProgress | TaskbarProgressState::Indeterminate => (0, 0),
            TaskbarProgressState::Normal
            | TaskbarProgressState::Error
            | TaskbarProgressState::Paused => {
                if total > 0 {
                    (completed.min(total), total)
                } else {
                    (0, 0)
                }
            }
        }
    }

    /// Updates the Windows taskbar progress indicator (`ITaskbarList3::SetProgressState` and
    /// `SetProgressValue`) on the UI STA thread, deduplicating identical updates.
    pub fn set_progress(
        &mut self,
        hwnd: HWND,
        state: TaskbarProgressState,
        completed: u64,
        total: u64,
    ) -> Win32Result<bool> {
        if hwnd.is_invalid() {
            return Err(Win32Error::InvalidArgument("invalid HWND".into()));
        }
        if !self.hr_initialized {
            if unsafe { self.list.HrInit() }.is_err() {
                return Ok(false);
            }
            self.hr_initialized = true;
        }
        let (norm_completed, norm_total) = Self::normalize_progress_args(state, completed, total);
        let sig = (hwnd.0 as isize, state, norm_completed, norm_total);
        if self.last_progress_sig == Some(sig) {
            return Ok(false);
        }
        unsafe {
            self.list.SetProgressState(hwnd, state.to_tbpflag())?;
            if matches!(
                state,
                TaskbarProgressState::Normal
                    | TaskbarProgressState::Error
                    | TaskbarProgressState::Paused
            ) && norm_total > 0
            {
                self.list
                    .SetProgressValue(hwnd, norm_completed, norm_total)?;
            }
        }
        self.last_progress_sig = Some(sig);
        Ok(true)
    }

    /// Clears the taskbar progress indicator for `hwnd` (`TBPF_NOPROGRESS`).
    pub fn clear_progress(&mut self, hwnd: HWND) -> Win32Result<bool> {
        self.set_progress(hwnd, TaskbarProgressState::NoProgress, 0, 0)
    }

    /// Applies or updates the 4 thumbbar buttons for `hwnd`. Returns `Ok(true)` if the taskbar was
    /// updated, `Ok(false)` if skipped due to identical signature or if Explorer shell is not ready.
    pub fn refresh(&mut self, hwnd: HWND, state: &ThumbbarState, force: bool) -> Win32Result<bool> {
        self.refresh_with_locale(hwnd, state, state.locale, force)
    }

    /// Applies or updates the 4 thumbbar buttons for `hwnd` using an explicit `locale` for tooltips.
    pub fn refresh_with_locale(
        &mut self,
        hwnd: HWND,
        state: &ThumbbarState,
        locale: Win32Locale,
        force: bool,
    ) -> Win32Result<bool> {
        if hwnd.is_invalid() {
            return Err(Win32Error::InvalidArgument("invalid HWND".into()));
        }
        if !self.hr_initialized {
            if unsafe { self.list.HrInit() }.is_err() {
                return Ok(false);
            }
            self.hr_initialized = true;
        }
        let sig = format!("{}:{}", state.signature(), locale.code());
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
        fill_tooltip(&mut buttons[0].szTip, locale.l("上一首", "Previous"));

        // Button 1: Play / Pause
        buttons[1].dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
        buttons[1].iId = THUMBBAR_BTN_PLAY_PAUSE;
        buttons[1].hIcon = play_icon;
        buttons[1].dwFlags = hidden_or_disabled(has_track);
        fill_tooltip(
            &mut buttons[1].szTip,
            if state.is_playing {
                locale.l("暂停", "Pause")
            } else {
                locale.l("播放", "Play")
            },
        );

        // Button 2: Next
        buttons[2].dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
        buttons[2].iId = THUMBBAR_BTN_NEXT;
        buttons[2].hIcon = next_icon;
        buttons[2].dwFlags = hidden_or_disabled(has_track);
        fill_tooltip(&mut buttons[2].szTip, locale.l("下一首", "Next"));

        // Button 3: Favorite
        buttons[3].dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
        buttons[3].iId = THUMBBAR_BTN_FAVORITE;
        buttons[3].hIcon = fav_icon;
        buttons[3].dwFlags =
            hidden_or_disabled(has_track && state.favorite_available && !state.favorite_loading);
        let fav_tip = if state.favorite_loading {
            locale.l("正在更新喜欢状态", "Updating favorite…")
        } else if state.favorite_liked {
            locale.l("取消喜欢", "Remove favorite")
        } else {
            locale.l("喜欢", "Favorite")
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

    #[test]
    fn maps_progress_states_and_deduplicates_taskbar_progress() {
        assert_eq!(TaskbarProgressState::NoProgress.to_tbpflag(), TBPF_NOPROGRESS);
        assert_eq!(
            TaskbarProgressState::Indeterminate.to_tbpflag(),
            TBPF_INDETERMINATE
        );
        assert_eq!(TaskbarProgressState::Normal.to_tbpflag(), TBPF_NORMAL);
        assert_eq!(TaskbarProgressState::Error.to_tbpflag(), TBPF_ERROR);
        assert_eq!(TaskbarProgressState::Paused.to_tbpflag(), TBPF_PAUSED);

        assert_eq!(
            TaskbarThumbbar::normalize_progress_args(TaskbarProgressState::Normal, 150, 100),
            (100, 100)
        );
        assert_eq!(
            TaskbarThumbbar::normalize_progress_args(TaskbarProgressState::Indeterminate, 50, 100),
            (0, 0)
        );

        let mut bar = TaskbarThumbbar::new(None).expect("ITaskbarList3 CoCreateInstance");
        assert!(
            bar.set_progress(HWND::default(), TaskbarProgressState::Normal, 1, 10)
                .is_err()
        );
        if !bar.is_shell_ready() {
            assert_eq!(
                bar.set_progress(HWND(1 as _), TaskbarProgressState::Normal, 10, 100)
                    .expect("graceful noop when shell not ready"),
                false
            );
            assert_eq!(
                bar.clear_progress(HWND(1 as _))
                    .expect("graceful clear noop"),
                false
            );
        } else {
            // Even with shell ready, a hidden dummy HWND or valid HWND exercises COM deduplication.
            bar.last_progress_sig = Some((1, TaskbarProgressState::Normal, 42, 100));
            assert_eq!(
                bar.set_progress(HWND(1 as _), TaskbarProgressState::Normal, 42, 100)
                    .expect("identical signature skipped"),
                false
            );
            bar.on_taskbar_button_created();
            assert!(bar.last_progress_sig.is_none());
        }
    }
}
