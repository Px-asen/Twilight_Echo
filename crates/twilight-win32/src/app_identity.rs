//! Windows Shell AppUserModelID (`com.TwilightEcho.gpui`) & Start Menu `.lnk` registration.

use std::fs;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellLinkW, SetCurrentProcessExplicitAppUserModelID, ShellLink};
use windows_core::{Interface, PCWSTR};

use crate::error::{
    ComApartmentGuard, OwnedPropVariant, Win32Error, Win32Result, to_wide_null, wide_buf_to_string,
};

pub const WINDOWS_APP_USER_MODEL_ID: &str = "com.TwilightEcho.gpui";
pub const WINDOWS_APP_DISPLAY_NAME: &str = "Twilight Echo GPUI";
pub const WINDOWS_APP_DESCRIPTION: &str = "Twilight Echo GPUI music player";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsIdentityShortcutPaths {
    pub preferred: PathBuf,
    pub development_fallback: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutLinkDetails {
    pub target: PathBuf,
    pub cwd: PathBuf,
    pub args: String,
    pub description: String,
    pub icon: PathBuf,
    pub icon_index: i32,
    pub app_user_model_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsShellIdentityResult {
    pub ok: bool,
    pub shortcut_path: Option<PathBuf>,
    pub created_or_updated: bool,
    pub error: Option<String>,
}

/// Sets the explicit AppUserModelID for the current process so taskbar grouping, Jump Lists,
/// notifications, and SMTC resolve to `Twilight Echo GPUI` (`com.TwilightEcho.gpui`).
pub fn set_current_process_aumid(aumid: &str) -> Win32Result<()> {
    let wide = to_wide_null(aumid);
    unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(wide.as_ptr())) }?;
    Ok(())
}

/// Attaches `PKEY_AppUserModel_ID` directly onto a specific Win32 `HWND` via `SHGetPropertyStoreForWindow`.
pub fn set_window_aumid(hwnd: HWND, aumid: &str) -> Win32Result<()> {
    if hwnd.is_invalid() {
        return Err(Win32Error::InvalidArgument("invalid HWND".into()));
    }
    if aumid.is_empty() {
        return Ok(());
    }
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }?;
    let prop = OwnedPropVariant::from_str(aumid)?;
    unsafe {
        store.SetValue(&PKEY_AppUserModel_ID, prop.as_raw())?;
        store.Commit()?;
    }
    Ok(())
}

/// Computes the canonical Start Menu shortcut paths under `app_data_dir` (`%APPDATA%`).
pub fn get_windows_identity_shortcut_paths(app_data_dir: &Path) -> WindowsIdentityShortcutPaths {
    let programs = app_data_dir
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs");
    WindowsIdentityShortcutPaths {
        preferred: programs.join(format!("{WINDOWS_APP_DISPLAY_NAME}.lnk")),
        development_fallback: programs
            .join(format!("{WINDOWS_APP_DISPLAY_NAME} Development"))
            .join(format!("{WINDOWS_APP_DISPLAY_NAME}.lnk")),
    }
}

fn quote_shortcut_argument(value: &Path) -> String {
    let s = value.to_string_lossy();
    format!("\"{}\"", s.replace('"', "\\\""))
}

pub fn build_windows_identity_shortcut_details(
    app_path: &Path,
    exec_path: &Path,
    packaged: bool,
    icon_path: Option<&Path>,
) -> ShortcutLinkDetails {
    let cwd = if packaged {
        exec_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| app_path.to_path_buf())
    } else {
        app_path.to_path_buf()
    };
    let args = if packaged {
        String::new()
    } else {
        quote_shortcut_argument(app_path)
    };
    let icon = icon_path.unwrap_or(exec_path).to_path_buf();
    ShortcutLinkDetails {
        target: exec_path.to_path_buf(),
        cwd,
        args,
        description: WINDOWS_APP_DESCRIPTION.to_string(),
        icon,
        icon_index: 0,
        app_user_model_id: WINDOWS_APP_USER_MODEL_ID.to_string(),
    }
}

fn normalize_windows_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn same_path(left: &Path, right: &Path) -> bool {
    !left.as_os_str().is_empty() && normalize_windows_path(left) == normalize_windows_path(right)
}

/// Writes or replaces a `.lnk` file with `IShellLinkW` + `IPropertyStore` (`PKEY_AppUserModel_ID`).
pub fn write_shortcut_link(shortcut_path: &Path, details: &ShortcutLinkDetails) -> Win32Result<()> {
    if let Some(parent) = shortcut_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let _com = ComApartmentGuard::init_sta()?;

    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;

    let target_w = to_wide_null(&details.target.to_string_lossy());
    let cwd_w = to_wide_null(&details.cwd.to_string_lossy());
    let args_w = to_wide_null(&details.args);
    let desc_w = to_wide_null(&details.description);
    let icon_w = to_wide_null(&details.icon.to_string_lossy());
    let shortcut_w = to_wide_null(&shortcut_path.to_string_lossy());

    unsafe {
        link.SetPath(PCWSTR(target_w.as_ptr()))?;
        link.SetWorkingDirectory(PCWSTR(cwd_w.as_ptr()))?;
        link.SetArguments(PCWSTR(args_w.as_ptr()))?;
        link.SetDescription(PCWSTR(desc_w.as_ptr()))?;
        link.SetIconLocation(PCWSTR(icon_w.as_ptr()), details.icon_index)?;

        let store: IPropertyStore = link.cast()?;
        let prop = OwnedPropVariant::from_str(&details.app_user_model_id)?;
        store.SetValue(&PKEY_AppUserModel_ID, prop.as_raw())?;
        store.Commit()?;

        let persist: IPersistFile = link.cast()?;
        persist.Save(PCWSTR(shortcut_w.as_ptr()), true)?;
    }
    Ok(())
}

/// Reads back a Windows `.lnk` file including `PKEY_AppUserModel_ID`.
pub fn read_shortcut_link(shortcut_path: &Path) -> Win32Result<ShortcutLinkDetails> {
    let _com = ComApartmentGuard::init_sta()?;

    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    let persist: IPersistFile = link.cast()?;
    let shortcut_w = to_wide_null(&shortcut_path.to_string_lossy());
    unsafe {
        persist.Load(PCWSTR(shortcut_w.as_ptr()), STGM_READ)?;
    }

    let mut path_buf = vec![0u16; 1024];
    let mut cwd_buf = vec![0u16; 1024];
    let mut args_buf = vec![0u16; 2048];
    let mut desc_buf = vec![0u16; 1024];
    let mut icon_buf = vec![0u16; 1024];
    let mut icon_index: i32 = 0;

    let aumid = unsafe {
        link.GetPath(&mut path_buf, std::ptr::null_mut(), 0)?;
        link.GetWorkingDirectory(&mut cwd_buf)?;
        link.GetArguments(&mut args_buf)?;
        link.GetDescription(&mut desc_buf)?;
        link.GetIconLocation(&mut icon_buf, &mut icon_index)?;

        let store: IPropertyStore = link.cast()?;
        let raw = store.GetValue(&PKEY_AppUserModel_ID)?;
        let owned = OwnedPropVariant(raw);
        owned.as_string().unwrap_or_default()
    };

    Ok(ShortcutLinkDetails {
        target: PathBuf::from(wide_buf_to_string(&path_buf)),
        cwd: PathBuf::from(wide_buf_to_string(&cwd_buf)),
        args: wide_buf_to_string(&args_buf),
        description: wide_buf_to_string(&desc_buf),
        icon: PathBuf::from(wide_buf_to_string(&icon_buf)),
        icon_index,
        app_user_model_id: aumid,
    })
}

/// Idempotently registers a Shell-visible identity shortcut under `app_data_dir` (`%APPDATA%`)
/// without overwriting an unrelated/installed production shortcut when running unpackaged.
pub fn ensure_windows_shell_identity_in(
    app_data_dir: &Path,
    exec_path: &Path,
    app_path: &Path,
    packaged: bool,
) -> WindowsShellIdentityResult {
    let paths = get_windows_identity_shortcut_paths(app_data_dir);
    let mut shortcut_path = paths.preferred.clone();

    if paths.preferred.exists() {
        match read_shortcut_link(&paths.preferred) {
            Ok(current) => {
                if current.app_user_model_id == WINDOWS_APP_USER_MODEL_ID
                    && same_path(&current.target, exec_path)
                {
                    return WindowsShellIdentityResult {
                        ok: true,
                        shortcut_path: Some(paths.preferred),
                        created_or_updated: false,
                        error: None,
                    };
                }
                if !same_path(&current.target, exec_path) && !packaged {
                    shortcut_path = paths.development_fallback.clone();
                }
            }
            Err(_) => {
                shortcut_path = paths.development_fallback.clone();
            }
        }
    }

    if shortcut_path.exists()
        && let Ok(current) = read_shortcut_link(&shortcut_path)
        && current.app_user_model_id == WINDOWS_APP_USER_MODEL_ID
        && same_path(&current.target, exec_path)
    {
        return WindowsShellIdentityResult {
            ok: true,
            shortcut_path: Some(shortcut_path),
            created_or_updated: false,
            error: None,
        };
    }

    let dev_icon = app_path.join("build").join("icon.ico");
    let icon_override = dev_icon.exists().then_some(dev_icon.as_path());
    let details =
        build_windows_identity_shortcut_details(app_path, exec_path, packaged, icon_override);

    match write_shortcut_link(&shortcut_path, &details) {
        Ok(()) => WindowsShellIdentityResult {
            ok: true,
            shortcut_path: Some(shortcut_path),
            created_or_updated: true,
            error: None,
        },
        Err(err) => WindowsShellIdentityResult {
            ok: false,
            shortcut_path: Some(shortcut_path),
            created_or_updated: false,
            error: Some(err.to_string()),
        },
    }
}

/// Convenience wrapper reading `%APPDATA%` and `std::env::current_exe()`.
pub fn ensure_windows_shell_identity(
    app_path: &Path,
    packaged: bool,
) -> WindowsShellIdentityResult {
    let Some(app_data) = std::env::var_os("APPDATA").map(PathBuf::from) else {
        return WindowsShellIdentityResult {
            ok: false,
            shortcut_path: None,
            created_or_updated: false,
            error: Some("APPDATA environment variable not set".into()),
        };
    };
    let exec_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            return WindowsShellIdentityResult {
                ok: false,
                shortcut_path: None,
                created_or_updated: false,
                error: Some(e.to_string()),
            };
        }
    };
    ensure_windows_shell_identity_in(&app_data, &exec_path, app_path, packaged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard(PathBuf);
    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "twilight-win32-{label}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }
    }
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn writes_reads_and_preserves_aumid_shortcut_idempotently() {
        let temp = TempDirGuard::new("aumid-lnk");
        let app_data = temp.0.join("AppData");
        let app_dir = PathBuf::from(r"D:\Twilight_Echo_GPUI");
        let dev_exe = std::env::current_exe().expect("current_exe");

        // An Electron installation may already own both of its Start Menu locations.
        let programs = get_windows_identity_shortcut_paths(&app_data)
            .preferred
            .parent()
            .unwrap()
            .to_owned();
        let legacy_links = [
            programs.join("TwilightEcho.lnk"),
            programs.join("TwilightEcho Development/TwilightEcho.lnk"),
        ];
        for link in &legacy_links {
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            fs::write(link, b"Electron shortcut sentinel").unwrap();
        }
        let first = ensure_windows_shell_identity_in(&app_data, &dev_exe, &app_dir, true);
        assert!(first.ok, "unexpected error: {:?}", first.error);
        assert!(first.created_or_updated);
        let preferred_path = first.shortcut_path.expect("preferred shortcut path");
        assert!(preferred_path.exists());

        let read_back = read_shortcut_link(&preferred_path).expect("read .lnk");
        assert_eq!(read_back.app_user_model_id, WINDOWS_APP_USER_MODEL_ID);
        assert_eq!(read_back.description, WINDOWS_APP_DESCRIPTION);
        assert!(same_path(&read_back.target, &dev_exe));

        // Second call is idempotent without rewriting.
        let second = ensure_windows_shell_identity_in(&app_data, &dev_exe, &app_dir, true);
        assert!(second.ok);
        assert!(!second.created_or_updated);
        assert_eq!(second.shortcut_path, Some(preferred_path.clone()));

        // An unpackaged dev binary with a different exec path must NOT overwrite the preferred link.
        let other_exe = PathBuf::from(r"C:\Windows\System32\cmd.exe");
        let dev_res = ensure_windows_shell_identity_in(&app_data, &other_exe, &app_dir, false);
        assert!(dev_res.ok, "dev fallback failed: {:?}", dev_res.error);
        assert!(dev_res.created_or_updated);
        let fallback_path = dev_res.shortcut_path.expect("fallback shortcut");
        assert_ne!(fallback_path, preferred_path);
        assert!(fallback_path.exists());

        let fallback_link = read_shortcut_link(&fallback_path).expect("read fallback .lnk");
        assert_eq!(fallback_link.app_user_model_id, WINDOWS_APP_USER_MODEL_ID);
        assert!(same_path(&fallback_link.target, &other_exe));
        assert!(fallback_link.args.contains("Twilight_Echo_GPUI"));
        assert_eq!(preferred_path, programs.join("Twilight Echo GPUI.lnk"));
        assert_eq!(read_back.app_user_model_id, "com.TwilightEcho.gpui");
        for link in &legacy_links {
            assert_eq!(fs::read(link).unwrap(), b"Electron shortcut sentinel");
        }
    }
}
