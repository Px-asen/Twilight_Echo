pub use crate::shortcuts::*;
use crate::{Win32Error, Win32Result};
use crossbeam_channel::{Receiver, Sender};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use parking_lot::Mutex;
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Once},
};

#[cfg(target_os = "linux")]
#[path = "wayland_shortcuts.rs"]
mod wayland;

#[cfg(target_os = "linux")]
pub fn uses_shortcut_portal() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty())
        || std::env::var_os("WAYLAND_SOCKET").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
}

pub fn parse_accelerator(value: &str) -> Win32Result<HotKey> {
    let value = match value.trim() {
        "MediaNextTrack" => "MediaTrackNext",
        "MediaPreviousTrack" => "MediaTrackPrevious",
        value => value,
    };
    value
        .parse::<HotKey>()
        .map_err(|e| Win32Error::InvalidArgument(e.to_string()))
}
fn matches_binding(value: &str, expected: &str) -> bool {
    parse_accelerator(value).is_ok_and(|k| Some(k) == parse_accelerator(expected).ok())
}
pub fn is_close_window_accelerator(value: &str) -> bool {
    matches_binding(value, "CommandOrControl+W")
}
pub fn is_command_palette_accelerator(value: &str) -> bool {
    matches_binding(value, "CommandOrControl+K")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyTriggerEvent {
    pub id: String,
    pub accelerator: String,
    pub action: PlayerShortcutAction,
}
type Binding = (Sender<HotkeyTriggerEvent>, HotkeyTriggerEvent);
// The library has one process-wide callback. Each registration belongs to exactly one session queue.
static ROUTES: LazyLock<Mutex<HashMap<u32, Binding>>> = LazyLock::new(Default::default);
static INSTALL: Once = Once::new();
#[derive(Default)]
struct Registration {
    native: Option<GlobalHotKeyManager>,
    keys: Vec<HotKey>,
    #[cfg(target_os = "linux")]
    portal: Option<wayland::Registration>,
    #[cfg(target_os = "linux")]
    runtime: Option<tokio::runtime::Handle>,
}
pub struct GlobalHotkeyManager {
    registration: RefCell<Registration>,
    tx: Sender<HotkeyTriggerEvent>,
    rx: Receiver<HotkeyTriggerEvent>,
}
impl GlobalHotkeyManager {
    pub fn new() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        Self {
            registration: Default::default(),
            tx,
            rx,
        }
    }
    pub fn events(&self) -> &Receiver<HotkeyTriggerEvent> {
        &self.rx
    }
    #[cfg(target_os = "linux")]
    pub fn set_portal_runtime(&self, handle: tokio::runtime::Handle) {
        self.registration.borrow_mut().runtime = Some(handle);
    }
    #[cfg(target_os = "linux")]
    pub fn poll_portal(&self) -> Option<Vec<ShortcutRegistrationStatus>> {
        self.registration.borrow().portal.as_ref()?.poll(&self.tx)
    }
    pub fn ensure_started(&self) -> Win32Result<()> {
        let mut reg = self.registration.borrow_mut();
        if reg.native.is_some() {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if uses_shortcut_portal() {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if std::env::var_os("DISPLAY").is_none() {
            return Err(Win32Error::InvalidState(
                "X11 global shortcuts require an X11 session".into(),
            ));
        }
        INSTALL.call_once(|| {
            GlobalHotKeyEvent::set_event_handler(Some(|e: GlobalHotKeyEvent| {
                if e.state() == HotKeyState::Pressed
                    && let Some((tx, event)) = ROUTES.lock().get(&e.id())
                {
                    let _ = tx.send(event.clone());
                }
            }))
        });
        reg.native =
            Some(GlobalHotKeyManager::new().map_err(|e| Win32Error::Message(e.to_string()))?);
        Ok(())
    }
    fn register(&self, def: &ShortcutDefinition) -> Win32Result<()> {
        let key = parse_accelerator(&def.accelerator)?;
        self.ensure_started()?;
        let mut reg = self.registration.borrow_mut();
        let event = HotkeyTriggerEvent {
            id: def.id.clone(),
            accelerator: def.accelerator.clone(),
            action: def.action,
        };
        // Never hold the routing lock across a native call: X11 dispatches on the registration thread.
        if ROUTES.lock().contains_key(&key.id()) {
            return Err(Win32Error::InvalidState("shortcut in use".into()));
        }
        reg.native
            .as_ref()
            .unwrap()
            .register(key)
            .map_err(|e| Win32Error::Message(e.to_string()))?;
        ROUTES.lock().insert(key.id(), (self.tx.clone(), event));
        reg.keys.push(key);
        Ok(())
    }
    pub fn register_shortcuts(
        &self,
        defs: Vec<ShortcutDefinition>,
        enabled: bool,
    ) -> Win32Result<Vec<ShortcutRegistrationStatus>> {
        self.unregister_all()?;
        #[cfg(target_os = "linux")]
        if enabled && uses_shortcut_portal() && defs.iter().any(|d| d.enabled) {
            let mut reg = self.registration.borrow_mut();
            let handle = reg
                .runtime
                .clone()
                .or_else(|| tokio::runtime::Handle::try_current().ok())
                .ok_or_else(|| {
                    Win32Error::InvalidState("Wayland shortcut runtime is not running".into())
                })?;
            reg.portal = Some(wayland::Registration::start(&handle, defs));
            // The settings view renders an empty list as pending while the user grants access.
            return Ok(Vec::new());
        }
        Ok(defs
            .into_iter()
            .map(|d| {
                let requested = enabled && d.enabled;
                let error = if requested {
                    self.register(&d).err().map(|e| e.to_string())
                } else {
                    None
                };
                ShortcutRegistrationStatus {
                    id: d.id,
                    label: d.label,
                    action: d.action,
                    accelerator: d.accelerator,
                    enabled: d.enabled,
                    registered: requested && error.is_none(),
                    error,
                }
            })
            .collect())
    }
    pub fn unregister_all(&self) -> Win32Result<()> {
        let mut reg = self.registration.borrow_mut();
        #[cfg(target_os = "linux")]
        if reg.portal.take().is_some() {
            self.rx.try_iter().for_each(drop);
        }
        let keys = std::mem::take(&mut reg.keys);
        {
            let mut routes = ROUTES.lock();
            for key in &keys {
                routes.remove(&key.id());
            }
        }
        if !keys.is_empty()
            && let Some(native) = &reg.native
        {
            native
                .unregister_all(&keys)
                .map_err(|e| Win32Error::Message(e.to_string()))?;
        }
        Ok(())
    }
    pub fn stop(&self) {
        let _ = self.unregister_all();
        self.registration.borrow_mut().native.take();
    }
}
impl Drop for GlobalHotkeyManager {
    fn drop(&mut self) {
        self.stop()
    }
}

pub fn apply_auto_launch(enabled: bool, exec_path: Option<&Path>) -> Win32Result<()> {
    let home = PathBuf::from(
        std::env::var_os("HOME").ok_or_else(|| Win32Error::InvalidState("HOME not set".into()))?,
    );
    #[cfg(target_os = "linux")]
    let path = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("autostart/twilight-echo.desktop");
    #[cfg(target_os = "macos")]
    let path = home.join("Library/LaunchAgents/com.twilightecho.nova.plist");
    if !enabled {
        return match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        };
    }
    let exe = match exec_path {
        Some(p) => p.canonicalize()?,
        None => std::env::current_exe()?,
    };
    let exe = exe
        .to_str()
        .filter(|s| !s.contains(['\r', '\n']))
        .ok_or_else(|| Win32Error::InvalidArgument("invalid executable path".into()))?;
    #[cfg(target_os = "linux")]
    let content = {
        let quoted = exe
            .replace('\\', r"\\\\")
            .replace('"', r#"\\""#)
            .replace('$', r"\\$")
            .replace('`', r"\\`")
            .replace('%', "%%");
        format!(
            "[Desktop Entry]\nType=Application\nName=Twilight Echo\nExec=\"{quoted}\"\nTerminal=false\n"
        )
    };
    #[cfg(target_os = "macos")]
    let content = {
        let quoted = exe
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Label</key><string>com.twilightecho.nova</string><key>ProgramArguments</key><array><string>{quoted}</string></array><key>RunAtLoad</key><true/></dict></plist>"#
        )
    };
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut file, content.as_bytes())?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}
