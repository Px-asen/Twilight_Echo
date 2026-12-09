//! Reviewed PowerPulse compatibility package. The only native operation is a
//! no-argument read of Windows battery telemetry. No command, device path,
//! feature-report payload, arbitrary property key or serial number crosses it.
use crate::package::PluginSettingsRepository;
use crate::{PluginError, Result, TwilightPluginManifest, TwilightPluginPermission as P};
use rquickjs::{Ctx, Function, promise::Promised};
use serde_json::{Value, json};
use std::path::Path;
pub const ID: &str = "com.twilightecho.compat.powerpulse";
pub const VERSION: &str = "0.2.0-gpui.1";
pub const PANEL: &str = "powerpulse-panel";
macro_rules! file {
    ($p:literal) => {
        (
            $p,
            include_str!(concat!("../../../plugins/compat/powerpulse/", $p)),
        )
    };
}
/// Distinguish custom packages (including copies with the same manifest ID)
/// from the native renderer and the confined device reader.
pub fn reviewed(root: &Path, m: &TwilightPluginManifest) -> bool {
    if m.id != ID
        || m.version != VERSION
        || m.main.as_deref() != Some("index.mjs")
        || m.permissions.len() != 3
        || [P::Settings, P::UiInject, P::BatteryRead]
            .iter()
            .any(|p| !m.permissions.contains(p))
    {
        return false;
    }
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    [
        file!("index.mjs"),
        file!("lib/format.mjs"),
        file!("lib/config.mjs"),
        file!("ui/panel.js"),
        file!("ui/panel.css"),
        file!("ui/panel.html"),
    ]
    .iter()
    .all(|(p, content)| {
        let Ok(path) = root.join(p).canonicalize() else {
            return false;
        };
        path.starts_with(&root)
            && path
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= content.len() as u64 * 2)
            && std::fs::read_to_string(path)
                .is_ok_and(|s| s.replace("\r\n", "\n") == content.replace("\r\n", "\n"))
    })
}
fn sample_if_allowed(
    settings: &PluginSettingsRepository,
    read: impl FnOnce() -> std::result::Result<Vec<Value>, String>,
) -> std::result::Result<Value, String> {
    if !settings
        .get(ID, "config")
        .map_err(|e| e.to_string())?
        .as_ref()
        .is_some_and(|c| c["readBattery"] == true)
    {
        return Err("尚未允许读取设备电量。请在 PowerPulse 设置中开启只读访问。".to_owned());
    }
    let rows = read()?;
    Ok(json!({"updatedAt":chrono::Utc::now().to_rfc3339(),"devices":rows}))
}
pub(crate) fn install(
    cx: &Ctx<'_>,
    root: &Path,
    m: &TwilightPluginManifest,
    settings: PluginSettingsRepository,
) -> Result<()> {
    if !reviewed(root, m) {
        return Ok(());
    }
    let f = Function::new(cx.clone(), move || {
        let settings = settings.clone();
        Promised::from(async move {
            let result = tokio::task::spawn_blocking(move || sample_if_allowed(&settings, read))
                .await
                .map_err(|_| "设备电量读取任务未完成".to_owned())
                .and_then(|v| v);
            result.unwrap_or_else(|e| json!({"error":e})).to_string()
        })
    })
    .map_err(|e| PluginError::Runtime(e.to_string()))?;
    cx.globals()
        .set("__twilight_read_powerpulse", f)
        .map_err(|e| PluginError::Runtime(e.to_string()))
}
#[cfg(not(windows))]
fn read() -> std::result::Result<Vec<Value>, String> {
    Err("当前系统不支持设备电量读取".into())
}
#[cfg(windows)]
fn read() -> std::result::Result<Vec<Value>, String> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) } == 0 {
        return Err(format!(
            "Windows 电源状态读取失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    let mut rows = Vec::new();
    if s.BatteryFlag != 128 && s.BatteryLifePercent <= 100 {
        rows.push(json!({"id":"system","kind":"system","name":"本机电池","level":s.BatteryLifePercent,
            "charging":s.BatteryFlag!=255 && s.BatteryFlag&8!=0,"plugged":s.ACLineStatus==1,
            "minutesLeft":(s.BatteryLifeTime!=u32::MAX).then_some(s.BatteryLifeTime/60),"source":"Windows 电源状态"}));
    }
    read_bluetooth(&mut rows)?;
    Ok(rows)
}
#[cfg(windows)]
fn read_bluetooth(rows: &mut Vec<Value>) -> std::result::Result<(), String> {
    use windows_sys::{
        Win32::{
            Devices::{DeviceAndDriverInstallation::*, Properties::*},
            Foundation::{
                DEVPROPKEY, ERROR_ACCESS_DENIED, ERROR_INVALID_DATA, ERROR_NO_MORE_ITEMS,
                ERROR_NOT_FOUND, GetLastError,
            },
        },
        core::GUID,
    };
    const BT: GUID = GUID::from_u128(0xe0cbf06c_cd8b_4647_bb8a_263b43f0f974);
    const BATTERY: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
        pid: 2,
    };
    struct List(HDEVINFO);
    impl Drop for List {
        fn drop(&mut self) {
            let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }
    let raw =
        unsafe { SetupDiGetClassDevsW(&BT, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT) };
    if raw == -1 {
        return Err(format!(
            "无法读取 Windows 蓝牙电池列表：{}",
            std::io::Error::last_os_error()
        ));
    }
    let list = List(raw);
    for n in 0.. {
        let mut d = SP_DEVINFO_DATA {
            cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInfo(list.0, n, &mut d) } == 0 {
            let e = unsafe { GetLastError() };
            if e == ERROR_NO_MORE_ITEMS {
                break;
            }
            return Err(format!("无法读取 Windows 蓝牙电池列表：{e}"));
        }
        let mut id = [0u16; 512];
        if unsafe {
            SetupDiGetDeviceInstanceIdW(
                list.0,
                &d,
                id.as_mut_ptr(),
                id.len() as u32,
                std::ptr::null_mut(),
            )
        } == 0
        {
            continue;
        }
        let instance =
            String::from_utf16_lossy(&id[..id.iter().position(|c| *c == 0).unwrap_or(id.len())])
                .to_ascii_uppercase();
        if !(instance.starts_with("BTHLE\\DEV_") || instance.starts_with("BTHENUM\\DEV_")) {
            continue;
        }
        let mut level = [0u8; 8];
        let mut ty = DEVPROPTYPE::default();
        let mut used = 0;
        if unsafe {
            SetupDiGetDevicePropertyW(
                list.0,
                &d,
                &BATTERY,
                &mut ty,
                level.as_mut_ptr(),
                level.len() as u32,
                &mut used,
                0,
            )
        } == 0
        {
            let err = unsafe { GetLastError() };
            if err == ERROR_ACCESS_DENIED {
                return Err("Windows 拒绝读取蓝牙电量".into());
            }
            if err == ERROR_NOT_FOUND || err == ERROR_INVALID_DATA {
                continue;
            }
            return Err(format!("Windows 蓝牙电量读取失败：{err}"));
        }
        let percent = if ty == DEVPROP_TYPE_BYTE && used == 1 {
            u32::from(level[0])
        } else if ty == DEVPROP_TYPE_UINT32 && used == 4 {
            u32::from_le_bytes(level[..4].try_into().unwrap())
        } else {
            continue;
        };
        if percent > 100 {
            continue;
        }
        let mut name = [0u8; 1024];
        used = 0;
        let text = if unsafe {
            SetupDiGetDevicePropertyW(
                list.0,
                &d,
                &DEVPKEY_Device_FriendlyName,
                &mut ty,
                name.as_mut_ptr(),
                name.len() as u32,
                &mut used,
                0,
            )
        } != 0
            && ty == DEVPROP_TYPE_STRING
            && used as usize <= name.len()
        {
            let wide = name[..used as usize]
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .take_while(|c| *c != 0)
                .collect::<Vec<_>>();
            String::from_utf16_lossy(&wide)
        } else {
            String::new()
        };
        rows.push(json!({"id":format!("bluetooth-{n}"),"kind":"bluetooth","name":if text.is_empty(){"蓝牙设备"}else{&text},"level":percent,
            "source":"Windows 蓝牙电池属性"}));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_permission_is_checked_before_each_read() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = PluginSettingsRepository::new(tmp.path());
        let denied = || sample_if_allowed(&repo, || panic!("unauthorized device access"));
        assert!(denied().unwrap_err().contains("尚未允许"));
        repo.set(ID, "config", json!({"readBattery":true}), false)
            .unwrap();
        let snapshot =
            sample_if_allowed(&repo, || Ok(vec![json!({"kind":"system","level":82})])).unwrap();
        assert_eq!(snapshot["devices"][0]["level"], 82);
        repo.set(ID, "config", json!({"readBattery":false}), false)
            .unwrap();
        assert!(denied().is_err());
    }
    #[test]
    fn only_reviewed_sandbox_module_and_permissions_receive_reader() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/compat/powerpulse");
        let raw = serde_json::from_str(&std::fs::read_to_string(root.join("plugin.json")).unwrap())
            .unwrap();
        let m = crate::manifest::validate_plugin_manifest(&raw).unwrap();
        assert!(reviewed(&root, &m));
        let mut changed = m.clone();
        changed.permissions.push(P::Network);
        assert!(!reviewed(&root, &changed));
        changed = m.clone();
        changed.permissions.retain(|p| *p != P::BatteryRead);
        assert!(!reviewed(&root, &changed));
        let tmp = tempfile::tempdir().unwrap();
        for (name, src) in [
            file!("index.mjs"),
            file!("lib/config.mjs"),
            file!("lib/format.mjs"),
            file!("ui/panel.css"),
            file!("ui/panel.js"),
            file!("ui/panel.html"),
        ] {
            let to = tmp.path().join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, src).unwrap();
        }
        assert!(reviewed(tmp.path(), &m));
        std::fs::write(tmp.path().join("lib/config.mjs"), "export default 1").unwrap();
        assert!(!reviewed(tmp.path(), &m));
    }
}
