//! Renderer-free Afterglow anchor window and lifecycle helpers.
//!
//! Mirrors `afterglowAnchorWindow.ts`, `AfterglowModeService.ts`, and `src/shared/afterglowMode.ts`:
//! - Lightweight native Win32 HWND placed off-screen at `(-32000, -32000)` (`320x180`) with
//!   `WS_EX_LAYERED` alpha `0` and zero DirectX/GPU/WebView resources
//! - Supports `show_in_taskbar = true` (`minimize` mode: starts minimized with taskbar entry to
//!   catch taskbar restore clicks via `WM_SYSCOMMAND(SC_RESTORE)` / `WM_SIZE(SIZE_RESTORED)`) or
//!   `false` (`hide`/`manual` mode: `WS_EX_TOOLWINDOW`, zero taskbar footprint)
//! - Exposes its `HWND` so `WindowsSmtcService::rebind_hwnd(Some(anchor.hwnd()))` keeps system
//!   media transport controls alive while all GPUI windows are dropped
//! - Fallback restore hotkey chain: `CommandOrControl+Shift+E` -> `CommandOrControl+Shift+Alt+E` ->
//!   `CommandOrControl+Alt+Shift+Backspace`
//! - 6,000 ms auto-restore timer helper when windowed playback stops

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, LWA_ALPHA, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, SC_RESTORE, SIZE_RESTORED, SW_MINIMIZE,
    SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, ShowWindow, TranslateMessage, UnregisterClassW,
    WM_APP, WM_CLOSE, WM_DESTROY, WM_SIZE, WM_SYSCOMMAND, WNDCLASSW, WS_CAPTION, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MINIMIZEBOX, WS_POPUP,
};
use windows_core::PCWSTR;

use crate::error::{Win32Error, Win32Result, to_wide_null};
use crate::locale::{Win32Locale, active_locale};
use crate::hotkeys::{GlobalHotkeyManager, PlayerShortcutAction, ShortcutDefinition};

const ANCHOR_WINDOW_CLASS: &str = "TwilightEchoRustAfterglowAnchor";
const WM_ANCHOR_SHUTDOWN: u32 = WM_APP + 30;
const WM_ANCHOR_MINIMIZE: u32 = WM_APP + 31;

pub const AFTERGLOW_ANCHOR_X: i32 = -32_000;
pub const AFTERGLOW_ANCHOR_Y: i32 = -32_000;
pub const AFTERGLOW_ANCHOR_WIDTH: i32 = 320;
pub const AFTERGLOW_ANCHOR_HEIGHT: i32 = 180;
pub const AFTERGLOW_WINDOWED_AUTO_RESTORE_DELAY_MS: u64 = 6_000;
pub const AFTERGLOW_RESTORE_READY_TIMEOUT_MS: u64 = 15_000;

pub const AFTERGLOW_RESTORE_ACCELERATORS: [&str; 3] = [
    "CommandOrControl+Shift+E",
    "CommandOrControl+Shift+Alt+E",
    "CommandOrControl+Alt+Shift+Backspace",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AfterglowEntryMode {
    Manual,
    Minimize,
    Hide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AfterglowModePhase {
    #[default]
    Inactive,
    Entering,
    Active,
    Restoring,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum AfterglowTransportCommand {
    Play,
    Pause,
    TogglePlay,
    Stop,
    Next,
    Previous,
    Seek {
        #[serde(rename = "positionSeconds")]
        position_seconds: f64,
    },
    SeekBy {
        #[serde(rename = "deltaSeconds")]
        delta_seconds: f64,
    },
    SetVolume {
        volume: f64,
    },
    VolumeStep {
        delta: f64,
    },
    ToggleMute,
    SetPlaybackRate {
        #[serde(rename = "playbackRate")]
        playback_rate: f64,
    },
    RateStep {
        delta: f64,
    },
    CyclePlayMode,
    SetPlayMode {
        mode: String,
    },
}

/// Maps a global shortcut action string onto a renderer-free Afterglow transport command.
/// `None` means the action needs the GPUI shell and must trigger UI restore first.
pub fn afterglow_transport_command_for_action(action: &str) -> Option<AfterglowTransportCommand> {
    match action {
        "playPause" => Some(AfterglowTransportCommand::TogglePlay),
        "play" => Some(AfterglowTransportCommand::Play),
        "pause" => Some(AfterglowTransportCommand::Pause),
        "previous" => Some(AfterglowTransportCommand::Previous),
        "next" => Some(AfterglowTransportCommand::Next),
        "stop" => Some(AfterglowTransportCommand::Stop),
        "volumeUp" => Some(AfterglowTransportCommand::VolumeStep { delta: 0.05 }),
        "volumeDown" => Some(AfterglowTransportCommand::VolumeStep { delta: -0.05 }),
        "toggleMute" | "bossKey" => Some(AfterglowTransportCommand::ToggleMute),
        "seekBackward" => Some(AfterglowTransportCommand::SeekBy {
            delta_seconds: -10.0,
        }),
        "seekForward" => Some(AfterglowTransportCommand::SeekBy {
            delta_seconds: 10.0,
        }),
        "speedUp" => Some(AfterglowTransportCommand::RateStep { delta: 0.1 }),
        "speedDown" => Some(AfterglowTransportCommand::RateStep { delta: -0.1 }),
        "cycleRepeatMode" => Some(AfterglowTransportCommand::CyclePlayMode),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorWindowEvent {
    RestoreRequested,
    Taskbar(crate::taskbar::TaskbarEvent),
}

struct AnchorWndState {
    show_in_taskbar: bool,
    tx: Sender<AnchorWindowEvent>,
}

unsafe extern "system" fn anchor_wnd_proc(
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
    } as *mut AnchorWndState;

    if !ptr.is_null() {
        let state = unsafe { &*ptr };
        if msg == crate::taskbar::taskbar_button_created_message() {
            let _ = state.tx.send(AnchorWindowEvent::Taskbar(
                crate::taskbar::TaskbarEvent::Created,
            ));
        }
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_COMMAND
            && let Some(command) = crate::taskbar::parse_thumbbar_command(wparam.0)
        {
            let _ = state.tx.send(AnchorWindowEvent::Taskbar(
                crate::taskbar::TaskbarEvent::Command(command),
            ));
        }
    }

    match msg {
        WM_SYSCOMMAND => {
            if !ptr.is_null() && (wparam.0 & 0xFFF0) == (SC_RESTORE as usize) {
                let state = unsafe { &*ptr };
                if state.show_in_taskbar {
                    let _ = state.tx.send(AnchorWindowEvent::RestoreRequested);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SIZE => {
            if !ptr.is_null() && wparam.0 == (SIZE_RESTORED as usize) {
                let state = unsafe { &*ptr };
                if state.show_in_taskbar {
                    let _ = state.tx.send(AnchorWindowEvent::RestoreRequested);
                }
            }
            LRESULT(0)
        }
        WM_ANCHOR_MINIMIZE => {
            unsafe {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            LRESULT(0)
        }
        WM_ANCHOR_SHUTDOWN | WM_CLOSE => {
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

/// Lightweight off-screen Win32 anchor window that keeps an active `HWND` for SMTC and an optional
/// minimized taskbar restore button while GPUI windows are unloaded in Afterglow mode.
pub struct AfterglowAnchorWindow {
    hwnd_raw: Mutex<isize>,
    alive: Arc<AtomicBool>,
    join: Mutex<Option<JoinHandle<()>>>,
    events_rx: Receiver<AnchorWindowEvent>,
}

impl AfterglowAnchorWindow {
    pub fn spawn(show_in_taskbar: bool) -> Win32Result<Self> {
        let (tx, rx) = unbounded();
        let alive = Arc::new(AtomicBool::new(true));
        let alive_worker = alive.clone();
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Win32Result<isize>>(1);

        let join = thread::Builder::new()
            .name("twilight-afterglow-anchor".into())
            .spawn(move || {
                run_anchor_thread(show_in_taskbar, tx, alive_worker, ready_tx);
            })
            .map_err(Win32Error::Io)?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(hwnd_raw)) => Ok(Self {
                hwnd_raw: Mutex::new(hwnd_raw),
                alive,
                join: Mutex::new(Some(join)),
                events_rx: rx,
            }),
            Ok(Err(err)) => {
                alive.store(false, Ordering::Release);
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                alive.store(false, Ordering::Release);
                let _ = join.join();
                Err(Win32Error::Timeout(
                    "afterglow anchor window startup timed out".into(),
                ))
            }
        }
    }

    pub fn hwnd(&self) -> Option<HWND> {
        if !self.alive.load(Ordering::Acquire) {
            return None;
        }
        let raw = *self.hwnd_raw.lock();
        if raw == 0 {
            None
        } else {
            Some(HWND(raw as *mut c_void))
        }
    }

    pub fn minimize(&self) {
        if let Some(hwnd) = self.hwnd() {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_ANCHOR_MINIMIZE, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn events(&self) -> &Receiver<AnchorWindowEvent> {
        &self.events_rx
    }

    pub fn destroy(&self) {
        self.alive.store(false, Ordering::Release);
        let raw = {
            let mut g = self.hwnd_raw.lock();
            let v = *g;
            *g = 0;
            v
        };
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), WM_ANCHOR_SHUTDOWN, WPARAM(0), LPARAM(0)) };
        }
        if let Some(handle) = self.join.lock().take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AfterglowAnchorWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn run_anchor_thread(
    show_in_taskbar: bool,
    tx: Sender<AnchorWindowEvent>,
    alive: Arc<AtomicBool>,
    ready_tx: Sender<Win32Result<isize>>,
) {
    let class_w = to_wide_null(ANCHOR_WINDOW_CLASS);
    let title_w = to_wide_null("Twilight Echo");
    let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let hinst: HINSTANCE = hmod.into();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(anchor_wnd_proc),
        hInstance: hinst,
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

    let mut ex_style = WS_EX_LAYERED | WS_EX_NOACTIVATE;
    if !show_in_taskbar {
        ex_style |= WS_EX_TOOLWINDOW;
    }
    let style = if show_in_taskbar {
        WS_POPUP | WS_CAPTION | WS_MINIMIZEBOX
    } else {
        WS_POPUP
    };

    let hwnd = match unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            style,
            AFTERGLOW_ANCHOR_X,
            AFTERGLOW_ANCHOR_Y,
            AFTERGLOW_ANCHOR_WIDTH,
            AFTERGLOW_ANCHOR_HEIGHT,
            None,
            None,
            Some(hinst),
            None,
        )
    } {
        Ok(h) => h,
        Err(err) => {
            let _ = ready_tx.send(Err(Win32Error::Windows(err)));
            return;
        }
    };

    // Keep the anchor window fully transparent (opacity 0).
    let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA) };

    if show_in_taskbar {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        }
    }

    let state_ptr = Box::into_raw(Box::new(AnchorWndState {
        show_in_taskbar,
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
        drop(Box::from_raw(state_ptr));
        let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinst));
    }
}

/// Registers the first available fallback restore shortcut from [`AFTERGLOW_RESTORE_ACCELERATORS`].
pub fn register_afterglow_restore_fallback_hotkey(
    hotkey_mgr: &GlobalHotkeyManager,
    candidates: &[&str],
) -> Win32Result<String> {
    register_afterglow_restore_fallback_hotkey_with_locale(hotkey_mgr, candidates, active_locale())
}

/// Registers the first available fallback restore shortcut using an explicit `locale` label.
pub fn register_afterglow_restore_fallback_hotkey_with_locale(
    hotkey_mgr: &GlobalHotkeyManager,
    candidates: &[&str],
    locale: Win32Locale,
) -> Win32Result<String> {
    for &accel in candidates {
        let statuses = hotkey_mgr.register_shortcuts(
            vec![ShortcutDefinition {
                id: "afterglowRestore".into(),
                accelerator: accel.to_string(),
                action: PlayerShortcutAction::RestoreAfterglow,
                label: locale.l("恢复界面", "Restore Window").into(),
                enabled: true,
            }],
            true,
        )?;
        if statuses.first().is_some_and(|s| s.registered) {
            return Ok(accel.to_string());
        }
    }
    Err(Win32Error::Message(
        "afterglow_restore_shortcut_unavailable".into(),
    ))
}

/// Tracks the `6,000 ms` windowed-playback auto-restore deadline after playback stops in Afterglow.
#[derive(Debug, Default)]
pub struct AfterglowAutoRestoreGuard {
    pending_deadline: Option<Instant>,
}

impl AfterglowAutoRestoreGuard {
    pub fn on_playback_stopped(&mut self, delay: Duration) {
        if self.pending_deadline.is_none() {
            self.pending_deadline = Some(Instant::now() + delay);
        }
    }

    pub fn on_playback_active(&mut self) {
        self.pending_deadline = None;
    }

    pub fn poll_should_restore(&mut self) -> bool {
        if let Some(deadline) = self.pending_deadline
            && Instant::now() >= deadline
        {
            self.pending_deadline = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smtc::{SmtcUpdate, WindowsSmtcService};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindow};

    #[test]
    fn anchor_window_creates_offscreen_hwnd_and_binds_smtc() {
        let anchor = AfterglowAnchorWindow::spawn(false).expect("spawn hidden anchor");
        let hwnd = anchor.hwnd().expect("valid anchor hwnd");
        assert!(unsafe { IsWindow(Some(hwnd)) }.as_bool());

        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.expect("GetWindowRect");
        assert_eq!(rect.left, AFTERGLOW_ANCHOR_X);
        assert_eq!(rect.top, AFTERGLOW_ANCHOR_Y);

        // Bind live WindowsSmtcService against the anchor HWND (Afterglow transition check!)
        let smtc = WindowsSmtcService::with_default_identity();
        smtc.start(Some(hwnd))
            .expect("SMTC binds cleanly to AfterglowAnchorWindow HWND");
        assert!(smtc.status().active);
        assert!(smtc.update(SmtcUpdate {
            enabled: true,
            has_track: true,
            is_playing: true,
            title: "Afterglow Session".into(),
            artist: "Twilight Echo".into(),
            duration_seconds: 120.0,
            ..Default::default()
        }));

        smtc.stop();
        anchor.destroy();
        assert!(anchor.hwnd().is_none());
    }

    #[test]
    fn registers_afterglow_fallback_hotkey_and_auto_restore_timer() {
        let mgr = GlobalHotkeyManager::new();
        let chosen = register_afterglow_restore_fallback_hotkey(
            &mgr,
            &[
                "CommandOrControl+Shift+F22",
                "CommandOrControl+Shift+Alt+F23",
            ],
        )
        .expect("fallback restore hotkey should register");
        assert!(!chosen.is_empty());
        mgr.stop();

        assert_eq!(
            afterglow_transport_command_for_action("playPause"),
            Some(AfterglowTransportCommand::TogglePlay)
        );
        assert!(afterglow_transport_command_for_action("togglePlayingPage").is_none());

        let mut guard = AfterglowAutoRestoreGuard::default();
        guard.on_playback_stopped(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(30));
        assert!(guard.poll_should_restore());
        guard.on_playback_stopped(Duration::from_millis(500));
        guard.on_playback_active();
        assert!(!guard.poll_should_restore());
    }
}
