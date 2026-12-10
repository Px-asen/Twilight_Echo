//! Windows global hotkeys (`RegisterHotKey` / `UnregisterHotKey`) and HKCU `Run` auto-launch.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VIRTUAL_KEY, VK_ADD, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1,
    VK_HOME, VK_INSERT, VK_LEFT, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
    VK_MEDIA_STOP, VK_NEXT, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
    VK_VOLUME_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, UnregisterClassW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WNDCLASSW,
};
use windows_core::PCWSTR;
use windows_registry::CURRENT_USER;

use crate::error::{Win32Error, Win32Result, to_wide_null};
use crate::locale::{Win32Locale, active_locale};

const HOTKEY_WINDOW_CLASS: &str = "TwilightEchoRustHotkeyWindow";
const WM_HOTKEY_APPLY: u32 = WM_APP + 20;
const WM_HOTKEY_SHUTDOWN: u32 = WM_APP + 21;

pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const AUTO_LAUNCH_VALUE_NAME: &str = crate::app_identity::WINDOWS_APP_USER_MODEL_ID;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayerShortcutAction {
    VolumeUp,
    VolumeDown,
    Previous,
    Next,
    PlayPause,
    ToggleDesktopLyrics,
    ToggleDesktopLyricsLock,
    Pause,
    RestoreAfterglow,
    Custom(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutDefinition {
    pub id: String,
    pub accelerator: String,
    pub action: PlayerShortcutAction,
    pub label: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutRegistrationStatus {
    pub id: String,
    pub accelerator: String,
    pub action: PlayerShortcutAction,
    pub label: String,
    pub enabled: bool,
    pub registered: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalShortcutBindings {
    pub volume_up: String,
    pub volume_down: String,
    pub previous: String,
    pub next: String,
    pub play_pause: String,
    pub toggle_desktop_lyrics: String,
    pub toggle_desktop_lyrics_lock: String,
}

impl Default for GlobalShortcutBindings {
    fn default() -> Self {
        Self {
            volume_up: "CommandOrControl+Alt+Up".into(),
            volume_down: "CommandOrControl+Alt+Down".into(),
            previous: "CommandOrControl+Alt+Left".into(),
            next: "CommandOrControl+Alt+Right".into(),
            play_pause: "CommandOrControl+Alt+Space".into(),
            toggle_desktop_lyrics: "CommandOrControl+Alt+D".into(),
            toggle_desktop_lyrics_lock: "CommandOrControl+Alt+L".into(),
        }
    }
}

pub fn build_player_shortcut_definitions(
    bindings: &GlobalShortcutBindings,
    disabled_ids: &[&str],
) -> Vec<ShortcutDefinition> {
    build_player_shortcut_definitions_with_locale(bindings, disabled_ids, active_locale())
}

pub fn build_player_shortcut_definitions_with_locale(
    bindings: &GlobalShortcutBindings,
    disabled_ids: &[&str],
    locale: Win32Locale,
) -> Vec<ShortcutDefinition> {
    let is_enabled = |id: &str| !disabled_ids.contains(&id);
    vec![
        ShortcutDefinition {
            id: "volumeUp".into(),
            accelerator: bindings.volume_up.clone(),
            action: PlayerShortcutAction::VolumeUp,
            label: locale.l("增加音量", "Volume Up").into(),
            enabled: is_enabled("volumeUp"),
        },
        ShortcutDefinition {
            id: "volumeDown".into(),
            accelerator: bindings.volume_down.clone(),
            action: PlayerShortcutAction::VolumeDown,
            label: locale.l("降低音量", "Volume Down").into(),
            enabled: is_enabled("volumeDown"),
        },
        ShortcutDefinition {
            id: "previous".into(),
            accelerator: bindings.previous.clone(),
            action: PlayerShortcutAction::Previous,
            label: locale.l("上一首", "Previous Track").into(),
            enabled: is_enabled("previous"),
        },
        ShortcutDefinition {
            id: "next".into(),
            accelerator: bindings.next.clone(),
            action: PlayerShortcutAction::Next,
            label: locale.l("下一首", "Next Track").into(),
            enabled: is_enabled("next"),
        },
        ShortcutDefinition {
            id: "playPause".into(),
            accelerator: bindings.play_pause.clone(),
            action: PlayerShortcutAction::PlayPause,
            label: locale.l("播放 / 暂停", "Play / Pause").into(),
            enabled: is_enabled("playPause"),
        },
        ShortcutDefinition {
            id: "toggleDesktopLyrics".into(),
            accelerator: bindings.toggle_desktop_lyrics.clone(),
            action: PlayerShortcutAction::ToggleDesktopLyrics,
            label: locale.l("桌面歌词", "Desktop Lyrics").into(),
            enabled: is_enabled("toggleDesktopLyrics"),
        },
        ShortcutDefinition {
            id: "toggleDesktopLyricsLock".into(),
            accelerator: bindings.toggle_desktop_lyrics_lock.clone(),
            action: PlayerShortcutAction::ToggleDesktopLyricsLock,
            label: locale
                .l("锁定 / 解锁桌面歌词", "Lock / Unlock Desktop Lyrics")
                .into(),
            enabled: is_enabled("toggleDesktopLyricsLock"),
        },
        ShortcutDefinition {
            id: "MediaPreviousTrack".into(),
            accelerator: "MediaPreviousTrack".into(),
            action: PlayerShortcutAction::Previous,
            label: locale
                .l("上一首（媒体键）", "Previous Track (Media Key)")
                .into(),
            enabled: is_enabled("MediaPreviousTrack"),
        },
        ShortcutDefinition {
            id: "MediaNextTrack".into(),
            accelerator: "MediaNextTrack".into(),
            action: PlayerShortcutAction::Next,
            label: locale
                .l("下一首（媒体键）", "Next Track (Media Key)")
                .into(),
            enabled: is_enabled("MediaNextTrack"),
        },
        ShortcutDefinition {
            id: "MediaPlayPause".into(),
            accelerator: "MediaPlayPause".into(),
            action: PlayerShortcutAction::PlayPause,
            label: locale
                .l("播放 / 暂停（媒体键）", "Play / Pause (Media Key)")
                .into(),
            enabled: is_enabled("MediaPlayPause"),
        },
        ShortcutDefinition {
            id: "MediaStop".into(),
            accelerator: "MediaStop".into(),
            action: PlayerShortcutAction::Pause,
            label: locale.l("停止（媒体键）", "Stop (Media Key)").into(),
            enabled: is_enabled("MediaStop"),
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedAccelerator {
    pub modifiers: HOT_KEY_MODIFIERS,
    pub vk: VIRTUAL_KEY,
}

/// Checks if an accelerator conflicts with the in-app Command Palette (`Ctrl+K`).
pub fn is_command_palette_accelerator(accelerator: &str) -> bool {
    let Ok(parsed) = parse_accelerator(accelerator) else {
        return false;
    };
    parsed.modifiers == (MOD_CONTROL | MOD_NOREPEAT) && parsed.vk == VIRTUAL_KEY(b'K' as u16)
}

/// Checks if an accelerator conflicts with the in-app Close Window (`Ctrl+W`).
pub fn is_close_window_accelerator(accelerator: &str) -> bool {
    let Ok(parsed) = parse_accelerator(accelerator) else {
        return false;
    };
    parsed.modifiers == (MOD_CONTROL | MOD_NOREPEAT) && parsed.vk == VIRTUAL_KEY(b'W' as u16)
}

/// Parses an Electron-style accelerator string (e.g. `CommandOrControl+Alt+Up`, `MediaPlayPause`)
/// into Win32 `RegisterHotKey` modifiers and virtual-key code.
pub fn parse_accelerator(accelerator: &str) -> Win32Result<ParsedAccelerator> {
    let trimmed = accelerator.trim();
    if trimmed.is_empty() {
        return Err(Win32Error::InvalidArgument("empty accelerator".into()));
    }
    let mut modifiers = MOD_NOREPEAT;
    let mut key_token: Option<&str> = None;

    for raw_part in trimmed.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err(Win32Error::InvalidArgument(format!(
                "invalid accelerator syntax: {accelerator}"
            )));
        }
        match part.to_ascii_lowercase().as_str() {
            "commandorcontrol" | "cmdorctrl" | "ctrl" | "control" => {
                modifiers |= MOD_CONTROL;
            }
            "alt" | "option" | "altgr" => {
                modifiers |= MOD_ALT;
            }
            "shift" => {
                modifiers |= MOD_SHIFT;
            }
            "super" | "win" | "meta" | "command" | "cmd" => {
                modifiers |= MOD_WIN;
            }
            _ => {
                if key_token.is_some() {
                    return Err(Win32Error::InvalidArgument(format!(
                        "multiple primary keys in accelerator: {accelerator}"
                    )));
                }
                key_token = Some(part);
            }
        }
    }

    let key = key_token.ok_or_else(|| {
        Win32Error::InvalidArgument(format!("missing primary key in accelerator: {accelerator}"))
    })?;
    let vk = parse_virtual_key(key)?;
    Ok(ParsedAccelerator { modifiers, vk })
}

fn parse_virtual_key(key: &str) -> Win32Result<VIRTUAL_KEY> {
    if key.len() == 1 {
        let ch = key.as_bytes()[0].to_ascii_uppercase();
        if ch.is_ascii_alphanumeric() {
            return Ok(VIRTUAL_KEY(u16::from(ch)));
        }
    }
    let lower = key.to_ascii_lowercase();
    if let Some(num) = lower.strip_prefix('f')
        && let Ok(idx) = num.parse::<u16>()
        && (1..=24).contains(&idx)
    {
        return Ok(VIRTUAL_KEY(VK_F1.0 + (idx - 1)));
    }
    match lower.as_str() {
        "up" | "arrowup" => Ok(VK_UP),
        "down" | "arrowdown" => Ok(VK_DOWN),
        "left" | "arrowleft" => Ok(VK_LEFT),
        "right" | "arrowright" => Ok(VK_RIGHT),
        "space" => Ok(VK_SPACE),
        "backspace" => Ok(VK_BACK),
        "enter" | "return" => Ok(VK_RETURN),
        "escape" | "esc" => Ok(VK_ESCAPE),
        "tab" => Ok(VK_TAB),
        "delete" | "del" => Ok(VK_DELETE),
        "insert" | "ins" => Ok(VK_INSERT),
        "home" => Ok(VK_HOME),
        "end" => Ok(VK_END),
        "pageup" => Ok(VK_PRIOR),
        "pagedown" => Ok(VK_NEXT),
        "plus" | "=" => Ok(VK_OEM_PLUS),
        "minus" | "-" => Ok(VK_OEM_MINUS),
        "numadd" => Ok(VK_ADD),
        "numsub" => Ok(VK_SUBTRACT),
        "comma" | "," => Ok(VK_OEM_COMMA),
        "period" | "." => Ok(VK_OEM_PERIOD),
        "mediaplaypause" => Ok(VK_MEDIA_PLAY_PAUSE),
        "medianexttrack" => Ok(VK_MEDIA_NEXT_TRACK),
        "mediaprevioustrack" => Ok(VK_MEDIA_PREV_TRACK),
        "mediastop" => Ok(VK_MEDIA_STOP),
        "volumeup" => Ok(VK_VOLUME_UP),
        "volumedown" => Ok(VK_VOLUME_DOWN),
        "volumemute" => Ok(VK_VOLUME_MUTE),
        _ => Err(Win32Error::InvalidArgument(format!(
            "unsupported accelerator key: {key}"
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyTriggerEvent {
    pub id: String,
    pub accelerator: String,
    pub action: PlayerShortcutAction,
}

struct ApplyBatchRequest {
    definitions: Vec<ShortcutDefinition>,
    global_enabled: bool,
    reply: Sender<Vec<ShortcutRegistrationStatus>>,
}

struct HotkeyWorkerState {
    hwnd: HWND,
    registered_ids: Vec<i32>,
    id_to_meta: HashMap<i32, HotkeyTriggerEvent>,
    tx: Sender<HotkeyTriggerEvent>,
}

impl HotkeyWorkerState {
    fn unregister_all(&mut self) {
        for id in self.registered_ids.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
            }
        }
        self.id_to_meta.clear();
    }

    fn apply(
        &mut self,
        definitions: &[ShortcutDefinition],
        global_enabled: bool,
    ) -> Vec<ShortcutRegistrationStatus> {
        self.unregister_all();
        let mut statuses = Vec::with_capacity(definitions.len());
        let mut next_id = 1i32;

        for def in definitions {
            if !global_enabled || !def.enabled {
                statuses.push(ShortcutRegistrationStatus {
                    id: def.id.clone(),
                    accelerator: def.accelerator.clone(),
                    action: def.action,
                    label: def.label.clone(),
                    enabled: def.enabled,
                    registered: false,
                    error: None,
                });
                continue;
            }
            let locale = active_locale();
            if is_command_palette_accelerator(&def.accelerator) {
                statuses.push(ShortcutRegistrationStatus {
                    id: def.id.clone(),
                    accelerator: def.accelerator.clone(),
                    action: def.action,
                    label: def.label.clone(),
                    enabled: def.enabled,
                    registered: false,
                    error: Some(
                        locale
                            .l(
                                "Ctrl+K / ⌘K 已保留给应用内命令面板，请选择其他全局组合键",
                                "Ctrl+K / ⌘K is reserved for the in-app Command Palette; choose another global shortcut.",
                            )
                            .into(),
                    ),
                });
                continue;
            }
            if is_close_window_accelerator(&def.accelerator) {
                statuses.push(ShortcutRegistrationStatus {
                    id: def.id.clone(),
                    accelerator: def.accelerator.clone(),
                    action: def.action,
                    label: def.label.clone(),
                    enabled: def.enabled,
                    registered: false,
                    error: Some(
                        locale
                            .l(
                                "Ctrl+W / ⌘W 已保留给应用内关闭窗口，请选择其他全局组合键",
                                "Ctrl+W / ⌘W is reserved for closing the window in-app; choose another global shortcut.",
                            )
                            .into(),
                    ),
                });
                continue;
            }

            let parsed = match parse_accelerator(&def.accelerator) {
                Ok(p) => p,
                Err(e) => {
                    statuses.push(ShortcutRegistrationStatus {
                        id: def.id.clone(),
                        accelerator: def.accelerator.clone(),
                        action: def.action,
                        label: def.label.clone(),
                        enabled: def.enabled,
                        registered: false,
                        error: Some(e.to_string()),
                    });
                    continue;
                }
            };

            let hotkey_id = next_id;
            next_id += 1;
            let res = unsafe {
                RegisterHotKey(
                    Some(self.hwnd),
                    hotkey_id,
                    parsed.modifiers,
                    u32::from(parsed.vk.0),
                )
            };
            if res.is_ok() {
                self.registered_ids.push(hotkey_id);
                self.id_to_meta.insert(
                    hotkey_id,
                    HotkeyTriggerEvent {
                        id: def.id.clone(),
                        accelerator: def.accelerator.clone(),
                        action: def.action,
                    },
                );
                statuses.push(ShortcutRegistrationStatus {
                    id: def.id.clone(),
                    accelerator: def.accelerator.clone(),
                    action: def.action,
                    label: def.label.clone(),
                    enabled: def.enabled,
                    registered: true,
                    error: None,
                });
            } else {
                statuses.push(ShortcutRegistrationStatus {
                    id: def.id.clone(),
                    accelerator: def.accelerator.clone(),
                    action: def.action,
                    label: def.label.clone(),
                    enabled: def.enabled,
                    registered: false,
                    error: Some(if locale.is_en() {
                        format!(
                            "Failed to register shortcut; it may be in use by the system or another app: {}",
                            def.accelerator
                        )
                    } else {
                        format!(
                            "快捷键注册失败，可能已被系统或其他应用占用：{}",
                            def.accelerator
                        )
                    }),
                });
            }
        }
        statuses
    }
}

unsafe extern "system" fn hotkey_wnd_proc(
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
    } as *mut HotkeyWorkerState;

    match msg {
        WM_HOTKEY => {
            if !ptr.is_null() {
                let state = unsafe { &*ptr };
                if let Some(ev) = state.id_to_meta.get(&(wparam.0 as i32)) {
                    let _ = state.tx.send(ev.clone());
                } else if wparam.0 == 0 {
                    let mods = (lparam.0 & 0xFFFF) as u32;
                    let vk = ((lparam.0 >> 16) & 0xFFFF) as u16;
                    for ev in state.id_to_meta.values() {
                        if let Ok(parsed) = parse_accelerator(&ev.accelerator)
                            && (parsed.modifiers.0 & !MOD_NOREPEAT.0) == mods
                            && parsed.vk.0 == vk
                        {
                            let _ = state.tx.send(ev.clone());
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY_APPLY => {
            if lparam.0 != 0 {
                let req = unsafe { Box::from_raw(lparam.0 as *mut ApplyBatchRequest) };
                if !ptr.is_null() {
                    let state = unsafe { &mut *ptr };
                    let statuses = state.apply(&req.definitions, req.global_enabled);
                    let _ = req.reply.send(statuses);
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY_SHUTDOWN | WM_CLOSE => {
            if !ptr.is_null() {
                let state = unsafe { &mut *ptr };
                state.unregister_all();
            }
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

struct ActiveHotkeyWorker {
    hwnd_raw: isize,
    alive: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl ActiveHotkeyWorker {
    fn shutdown(&mut self) {
        self.alive.store(false, Ordering::Release);
        let hwnd = HWND(self.hwnd_raw as *mut c_void);
        if !hwnd.is_invalid() {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_HOTKEY_SHUTDOWN, WPARAM(0), LPARAM(0)) };
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for ActiveHotkeyWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Thread-safe Win32 `RegisterHotKey` manager running a hidden message window on a background thread.
pub struct GlobalHotkeyManager {
    tx: Sender<HotkeyTriggerEvent>,
    rx: Receiver<HotkeyTriggerEvent>,
    worker: Mutex<Option<ActiveHotkeyWorker>>,
}

impl GlobalHotkeyManager {
    pub fn new() -> Self {
        let (tx, rx) = unbounded();
        Self {
            tx,
            rx,
            worker: Mutex::new(None),
        }
    }

    pub fn ensure_started(&self) -> Win32Result<()> {
        let mut guard = self.worker.lock();
        if let Some(w) = guard.as_ref()
            && w.alive.load(Ordering::Acquire)
        {
            return Ok(());
        }
        *guard = None;

        let tx = self.tx.clone();
        let alive = Arc::new(AtomicBool::new(true));
        let alive_worker = alive.clone();
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Win32Result<isize>>(1);

        let join = thread::Builder::new()
            .name("twilight-hotkey-win32".into())
            .spawn(move || run_hotkey_thread(tx, alive_worker, ready_tx))
            .map_err(Win32Error::Io)?;

        match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(hwnd_raw)) => {
                *guard = Some(ActiveHotkeyWorker {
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
                Err(Win32Error::Timeout(
                    "hotkey worker startup timed out".into(),
                ))
            }
        }
    }

    /// Registers `definitions` atomically on the hotkey worker thread and returns per-shortcut
    /// registration statuses.
    pub fn register_shortcuts(
        &self,
        definitions: Vec<ShortcutDefinition>,
        global_enabled: bool,
    ) -> Win32Result<Vec<ShortcutRegistrationStatus>> {
        self.ensure_started()?;
        let hwnd_raw = {
            let guard = self.worker.lock();
            guard
                .as_ref()
                .map(|w| w.hwnd_raw)
                .ok_or_else(|| Win32Error::InvalidState("hotkey worker missing".into()))?
        };
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        let raw = Box::into_raw(Box::new(ApplyBatchRequest {
            definitions,
            global_enabled,
            reply: reply_tx,
        }));
        if unsafe { PostMessageW(Some(hwnd), WM_HOTKEY_APPLY, WPARAM(0), LPARAM(raw as isize)) }
            .is_err()
        {
            unsafe {
                drop(Box::from_raw(raw));
            }
            return Err(Win32Error::Message("failed to post WM_HOTKEY_APPLY".into()));
        }
        reply_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| Win32Error::Timeout("hotkey registration timed out".into()))
    }

    pub fn unregister_all(&self) -> Win32Result<()> {
        let is_running = self
            .worker
            .lock()
            .as_ref()
            .is_some_and(|w| w.alive.load(Ordering::Acquire));
        if !is_running {
            return Ok(());
        }
        let _ = self.register_shortcuts(Vec::new(), false)?;
        Ok(())
    }

    pub fn events(&self) -> &Receiver<HotkeyTriggerEvent> {
        &self.rx
    }

    pub fn stop(&self) {
        let mut w = self.worker.lock().take();
        if let Some(ref mut active) = w {
            active.shutdown();
        }
    }
}

impl Default for GlobalHotkeyManager {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GlobalHotkeyManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_hotkey_thread(
    tx: Sender<HotkeyTriggerEvent>,
    alive: Arc<AtomicBool>,
    ready_tx: Sender<Win32Result<isize>>,
) {
    let class_w = to_wide_null(HOTKEY_WINDOW_CLASS);
    let title_w = to_wide_null("Twilight Echo Hotkeys");
    let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let hinstance: HINSTANCE = hmod.into();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(hotkey_wnd_proc),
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

    let state_ptr = Box::into_raw(Box::new(HotkeyWorkerState {
        hwnd,
        registered_ids: Vec::new(),
        id_to_meta: HashMap::new(),
        tx,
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
        let mut state = Box::from_raw(state_ptr);
        state.unregister_all();
        let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance));
    }
}

/// Configures Windows HKCU Run auto-launch under a specific registry subkey and value name.
pub fn apply_auto_launch_at(
    subkey: &str,
    value_name: &str,
    enabled: bool,
    exec_path: &Path,
) -> Win32Result<()> {
    if enabled {
        let key = CURRENT_USER.create(subkey)?;
        let cmd = format!("\"{}\"", exec_path.to_string_lossy());
        key.set_string(value_name, &cmd)?;
    } else {
        let key = CURRENT_USER.create(subkey)?;
        if let Err(error) = key.remove_value(value_name)
            && error.code() != windows::core::HRESULT::from_win32(windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.0)
        {
            return Err(error.into());
        }
    }
    Ok(())
}

/// Queries whether an HKCU Run auto-launch value exists under `subkey`/`value_name`.
pub fn query_auto_launch_at(subkey: &str, value_name: &str) -> Option<String> {
    let key = CURRENT_USER.open(subkey).ok()?;
    key.get_string(value_name).ok()
}

/// Applies launch-at-login for Twilight Echo under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn apply_auto_launch(enabled: bool, exec_path: Option<&Path>) -> Win32Result<()> {
    let exe_buf;
    let target = match exec_path {
        Some(p) => p,
        None => {
            exe_buf = std::env::current_exe()?;
            exe_buf.as_path()
        }
    };
    let preview = target
        .parent()
        .is_some_and(|p| p.join("gpui-preview.txt").is_file());
    apply_auto_launch_at(RUN_SUBKEY, auto_launch_value_name(preview), enabled, target)
}

fn auto_launch_value_name(preview: bool) -> &'static str {
    if preview {
        "com.TwilightEcho.gpui.preview"
    } else {
        AUTO_LAUNCH_VALUE_NAME
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpui_launch_names_are_separate_from_electron_and_each_other() {
        assert_eq!(auto_launch_value_name(false), "com.TwilightEcho.gpui");
        assert_eq!(auto_launch_value_name(true), "com.TwilightEcho.gpui.preview");
        assert_ne!(auto_launch_value_name(false), "TwilightEcho");
    }

    #[test]
    fn parses_accelerators_and_rejects_reserved_shortcuts() {
        let up = parse_accelerator("CommandOrControl+Alt+Up").expect("parse Ctrl+Alt+Up");
        assert_eq!(up.modifiers, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT);
        assert_eq!(up.vk, VK_UP);

        let media = parse_accelerator("MediaPlayPause").expect("parse MediaPlayPause");
        assert_eq!(media.modifiers, MOD_NOREPEAT);
        assert_eq!(media.vk, VK_MEDIA_PLAY_PAUSE);

        let restore = parse_accelerator("CommandOrControl+Alt+Shift+Backspace")
            .expect("parse restore accelerator");
        assert_eq!(
            restore.modifiers,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT
        );
        assert_eq!(restore.vk, VK_BACK);

        assert!(is_command_palette_accelerator("CommandOrControl+K"));
        assert!(is_close_window_accelerator("Ctrl+W"));
        assert!(!is_close_window_accelerator("CommandOrControl+Alt+W"));
    }

    #[test]
    fn registers_real_win32_hotkey_and_enforces_reserved_conflicts() {
        let mgr = GlobalHotkeyManager::new();
        let defs = vec![
            ShortcutDefinition {
                id: "paletteConflict".into(),
                accelerator: "CommandOrControl+K".into(),
                action: PlayerShortcutAction::PlayPause,
                label: "冲突测试".into(),
                enabled: true,
            },
            ShortcutDefinition {
                id: "closeConflict".into(),
                accelerator: "CommandOrControl+W".into(),
                action: PlayerShortcutAction::Pause,
                label: "关闭冲突".into(),
                enabled: true,
            },
            ShortcutDefinition {
                id: "testHotkey".into(),
                accelerator: "CommandOrControl+Alt+Shift+F23".into(),
                action: PlayerShortcutAction::RestoreAfterglow,
                label: "测试热键".into(),
                enabled: true,
            },
        ];

        let statuses = mgr
            .register_shortcuts(defs, true)
            .expect("hotkey worker should process batch");
        assert!(!statuses[0].registered);
        assert!(
            statuses[0]
                .error
                .as_deref()
                .unwrap_or("")
                .contains("Ctrl+K")
        );
        assert!(!statuses[1].registered);
        assert!(
            statuses[1]
                .error
                .as_deref()
                .unwrap_or("")
                .contains("Ctrl+W")
        );
        assert!(
            statuses[2].registered,
            "F23 combo should register: {:?}",
            statuses[2]
        );

        mgr.unregister_all().expect("unregister_all");
        mgr.stop();
    }

    #[test]
    fn auto_launch_round_trip_on_isolated_hkcu_test_key() {
        let test_subkey = format!(r"Software\TwilightEchoTest\Run_{}", std::process::id());
        let exe = Path::new(r"D:\Twilight_Echo_GPUI\target\debug\twilight-echo-gpui.exe");

        apply_auto_launch_at(&test_subkey, AUTO_LAUNCH_VALUE_NAME, true, exe)
            .expect("set test Run key");
        let val =
            query_auto_launch_at(&test_subkey, AUTO_LAUNCH_VALUE_NAME).expect("read back Run key");
        assert_eq!(
            val,
            r#""D:\Twilight_Echo_GPUI\target\debug\twilight-echo-gpui.exe""#
        );

        apply_auto_launch_at(&test_subkey, AUTO_LAUNCH_VALUE_NAME, false, exe)
            .expect("remove test Run value");
        assert!(query_auto_launch_at(&test_subkey, AUTO_LAUNCH_VALUE_NAME).is_none());

        let _ = CURRENT_USER.remove_tree(r"Software\TwilightEchoTest");
    }
}
