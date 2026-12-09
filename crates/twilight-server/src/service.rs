//! Embedded Windows SCM Service Host (`TwilightEchoServer`, `SERVICE_WIN32_OWN_PROCESS`),
//! `--console` service runner, Win32 SCM query/reconfigure helpers, and `service-plan` /
//! `service-manage` (`NT AUTHORITY\LocalService` ACL isolation plan) inside `twilight-server.exe`.
//!
//! Direct Rust parity with `native/server-service/service_host.cpp`,
//! `scripts/manage-server-service.ps1`, and `scripts/server-service-upgrade.ps1`.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::admin::ServerAdminHandle;
use crate::error::{ServerError, ServerResult};
use crate::profile::{
    SERVER_SERVICE_LOG_FILE, read_server_profile, require_absolute_path,
};
use crate::runtime::{ServerRuntime, ServerRuntimeOptions};

/// Default Windows SCM service name (`service_host.cpp:25`).
pub const DEFAULT_SERVICE_NAME: &str = "TwilightEchoServer";
/// Default service startup deadline (`180_000 ms`, matching `service_host.cpp:26`).
pub const DEFAULT_START_TIMEOUT_MS: u64 = 180_000;
/// Default service graceful stop deadline (`45_000 ms`, matching `service_host.cpp:26`).
pub const DEFAULT_STOP_TIMEOUT_MS: u64 = 45_000;

/// Startup & shutdown timeout budget for `service` (`--start-timeout-ms` / `--stop-timeout-ms`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceTimeouts {
    pub start_timeout_ms: u64,
    pub stop_timeout_ms: u64,
}

impl Default for ServiceTimeouts {
    fn default() -> Self {
        Self {
            start_timeout_ms: DEFAULT_START_TIMEOUT_MS,
            stop_timeout_ms: DEFAULT_STOP_TIMEOUT_MS,
        }
    }
}

/// Read-only snapshot of an installed Windows SCM service queried via Win32 `OpenSCManagerW`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsServiceInfo {
    pub name: String,
    pub binary_path: String,
    pub state: String,
    pub account: String,
    pub start_type: String,
    pub pid: u32,
}

/// Service management action (`manage-server-service.ps1:3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceManageAction {
    Plan,
    Status,
    Install,
    Start,
    Stop,
    Remove,
}

impl ServiceManageAction {
    pub fn parse(raw: &str) -> ServerResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "plan" | "" => Ok(Self::Plan),
            "status" => Ok(Self::Status),
            "install" => Ok(Self::Install),
            "start" => Ok(Self::Start),
            "stop" => Ok(Self::Stop),
            "remove" | "uninstall" => Ok(Self::Remove),
            other => Err(ServerError::InvalidArgument(format!(
                "invalid service action `{other}` (expected plan|status|install|start|stop|remove)"
            ))),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Plan => "Plan",
            Self::Status => "Status",
            Self::Install => "Install",
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Remove => "Remove",
        }
    }
}

/// Validates a Windows service name (`^[A-Za-z0-9_-]{1,128}$`).
pub fn validate_service_name(name: &str) -> ServerResult<()> {
    if name.is_empty()
        || name.len() > 128
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(ServerError::InvalidArgument(format!(
            "invalid Windows service name `{name}` (must match ^[A-Za-z0-9_-]{{1,128}}$)"
        )));
    }
    Ok(())
}

/// Windows CRT / `CommandLineToArgvW` quoting (`service_host.cpp:69-81`, `manage-server-service.ps1:32-34`).
#[must_use]
pub fn quote_windows_arg(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    let mut slashes = 0usize;
    for ch in text.chars() {
        if ch == '\\' {
            slashes += 1;
            continue;
        }
        if ch == '"' {
            for _ in 0..(slashes * 2) {
                out.push('\\');
            }
            slashes = 0;
            out.push('\\');
            out.push('"');
        } else {
            for _ in 0..slashes {
                out.push('\\');
            }
            slashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(slashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Builds the canonical SCM `binPath` command line for `twilight-server.exe`.
#[must_use]
pub fn build_service_binary_path(exe_path: &Path, data_dir: &Path, service_name: &str) -> String {
    [
        exe_path.to_string_lossy().into_owned(),
        "service".to_string(),
        "--bridge-only".to_string(),
        "--data".to_string(),
        data_dir.to_string_lossy().into_owned(),
        "--service".to_string(),
        service_name.to_string(),
    ]
    .iter()
    .map(|arg| quote_windows_arg(arg))
    .collect::<Vec<_>>()
    .join(" ")
}

/// Builds a read-only Windows SCM + `NT AUTHORITY\LocalService` ACL isolation plan
/// matching `scripts/manage-server-service.ps1:37-45`.
pub fn build_service_plan(
    action: ServiceManageAction,
    data_dir: &Path,
    service_name: &str,
    exe_override: Option<&Path>,
    grant_profile_access: bool,
) -> ServerResult<Value> {
    validate_service_name(service_name)?;
    require_absolute_path(data_dir, "--data")?;
    if data_dir.parent().is_none() {
        return Err(ServerError::InvalidArgument(
            "service --data directory cannot be a filesystem root".into(),
        ));
    }
    if data_dir.join("server.json").exists() {
        let _ = read_server_profile(data_dir)?;
    }

    let exe_path = match exe_override {
        Some(p) => p.to_path_buf(),
        None => std::env::current_exe()?,
    };
    let bin_path = build_service_binary_path(&exe_path, data_dir, service_name);

    Ok(json!({
        "action": action.as_str(),
        "serviceName": service_name,
        "displayName": "Twilight Echo Server",
        "account": r"NT AUTHORITY\LocalService",
        "start": "demand",
        "serviceType": "SERVICE_WIN32_OWN_PROCESS",
        "binaryPath": bin_path,
        "executable": exe_path,
        "data": data_dir,
        "log": data_dir.join(SERVER_SERVICE_LOG_FILE),
        "bridgeOnly": true,
        "grantProfileAccess": grant_profile_access,
        "changesApplied": false,
        "aclIsolation": {
            "protectedDacl": true,
            "preserveInherited": false,
            "aclBackupFile": data_dir.join("server-service-acl.sddl"),
            "principals": [
                { "sid": "S-1-5-18", "account": "NT AUTHORITY\\SYSTEM", "rights": "FullControl" },
                { "sid": "S-1-5-32-544", "account": "BUILTIN\\Administrators", "rights": "FullControl" },
                { "sid": "S-1-5-19", "account": "NT AUTHORITY\\LocalService", "rights": "Modify" },
            ],
        },
        "prerequisites": [
            "服务账号必须能读取应用可执行文件、依赖及授权曲库目录；不自动修改这些目录权限。",
            "数据目录保存 TLS 私钥与管理令牌；安装前须限制为管理员、管理用户及 LocalService 可访问。",
            "使用管理员终端明确指定 --action install --apply 才会注册 Windows 服务；注册后默认不自动启动。",
        ],
    }))
}

/// Executes `service-plan` / `service-manage` (`plan` | `status` | `install` | `start` | `stop` | `remove`).
/// Defaults to strictly read-only `plan` unless `--action` & `--apply` are explicitly supplied.
pub fn run_service_manage(
    action: ServiceManageAction,
    data_dir: &Path,
    service_name: &str,
    apply: bool,
    grant_profile_access: bool,
) -> ServerResult<Value> {
    let plan = build_service_plan(action, data_dir, service_name, None, grant_profile_access)?;
    match action {
        ServiceManageAction::Plan => Ok(plan),
        ServiceManageAction::Status => {
            let scm = match query_windows_service_scm(service_name) {
                Ok(info) => json!({ "installed": true, "service": info }),
                Err(ServerError::NotFound(msg)) => json!({ "installed": false, "message": msg }),
                Err(err) => return Err(err),
            };
            let run_file = data_dir.join(crate::profile::SERVER_RUN_FILE);
            let admin_running = run_file.is_file();
            Ok(json!({
                "action": "Status",
                "serviceName": service_name,
                "data": data_dir,
                "scm": scm,
                "adminPipePresent": admin_running,
                "changesApplied": false,
            }))
        }
        ServiceManageAction::Install
        | ServiceManageAction::Start
        | ServiceManageAction::Stop
        | ServiceManageAction::Remove => {
            if !apply {
                return Ok(plan);
            }
            let _ = read_server_profile(data_dir)?;
            let exe = std::env::current_exe()?;
            let bin_path = build_service_binary_path(&exe, data_dir, service_name);
            let execute = || execute_windows_service_action(action, service_name, &bin_path);
            #[cfg(windows)]
            if action == ServiceManageAction::Install && grant_profile_access {
                let application = exe.parent().ok_or_else(||
                    ServerError::Runtime("service executable has no application directory".into())
                )?;
                with_profile_access(data_dir, application, execute)?;
            } else {
                execute()?;
            }
            #[cfg(not(windows))]
            execute()?;
            Ok(json!({
                "action": action.as_str(),
                "serviceName": service_name,
                "binaryPath": bin_path,
                "data": data_dir,
                "changesApplied": true,
            }))
        }
    }
}

#[cfg(windows)]
fn with_profile_access(
    data: &Path,
    application: &Path,
    register: impl FnOnce() -> ServerResult<()>,
) -> ServerResult<()> {
    // Keep the original descriptor in memory as well as on disk. The native executable
    // carries the same ACL implementation as the PowerShell package.
    let run_acl = |saved: Option<&str>| -> ServerResult<String> {
        use std::os::windows::process::CommandExt;
        let system = std::env::var_os("SystemRoot")
            .ok_or_else(|| ServerError::Runtime("SystemRoot is unavailable".into()))?;
        let powershell = Path::new(&system).join(r"System32\WindowsPowerShell\v1.0");
        let mut cmd = std::process::Command::new(powershell.join("powershell.exe"));
        let action = if let Some(sddl) = saved {
            cmd.env("TWILIGHT_ACL_ORIGINAL", sddl);
            "Restore-ServerProfileAccess $env:TWILIGHT_ACL_DATA $env:TWILIGHT_ACL_ORIGINAL"
        } else {
            "Grant-ServerProfileAccess $env:TWILIGHT_ACL_DATA $env:TWILIGHT_ACL_APP"
        };
        let script = include_str!("../../../scripts/server-profile-acl.ps1");
        let output = cmd.creation_flags(0x0800_0000)
            .env("PSModulePath", powershell.join("Modules"))
            .env("TWILIGHT_ACL_DATA", data)
            .env("TWILIGHT_ACL_APP", application)
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!("$ErrorActionPreference = 'Stop'\n[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n{script}\n{action}"))
            .output()?;
        if !output.status.success() {
            return Err(ServerError::Runtime(format!(
                "could not {} profile access: {}", if saved.is_some() { "restore" } else { "grant" },
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };

    let saved = run_acl(None)?;
    if let Err(error) = register() {
        run_acl(Some(&saved)).map_err(|restore| ServerError::Runtime(format!(
            "{error}; {restore}; original ACL saved at {}",
            data.join("server-service-acl.sddl").display()
        )))?;
        return Err(error);
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod profile_access_tests {
    use super::*;

    #[test]
    fn failed_registration_restores_the_new_profile_for_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("service profile '测试");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("server.json"), "{}").unwrap();
        let backup = data.join("server-service-acl.sddl");
        let mut original = String::new();
        let error = with_profile_access(&data, tmp.path(), || {
            original = fs::read_to_string(&backup)?;
            Err(ServerError::Conflict("registration failed".into()))
        }).unwrap_err();
        assert!(error.to_string().contains("registration failed"), "{error}");
        assert!(!original.trim().is_empty());
        assert!(!backup.exists());
        with_profile_access(&data, tmp.path(), || {
            // Windows can mark the restored inherited DACL as auto-inherited (AI).
            // Protection, owner, group and every ACE must still match the original.
            let restored = fs::read_to_string(&backup)?;
            assert_eq!(restored.replace("D:AI(", "D:("), original.replace("D:AI(", "D:("));
            Ok(())
        }).unwrap();
        fs::write(data.join("server.lock"), "{}").unwrap();
        assert!(with_profile_access(&data, tmp.path(), || panic!("must reject used profile")).is_err());
    }
}

/// Lifecycle log helper appending timestamped diagnostics to `<data>\server-service.log`.
pub fn append_service_log(data_dir: &Path, message: &str) {
    let path = data_dir.join(SERVER_SERVICE_LOG_FILE);
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let line = format!("{secs} [service] {message}\r\n");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Runs headless daemon + admin pipe in foreground console mode (`--console` / `start`),
/// honoring `--start-timeout-ms` and `--stop-timeout-ms` and emitting `STATE RUNNING` lines.
pub async fn run_console_host(
    opts: ServerRuntimeOptions,
    service_log: bool,
    timeouts: ServiceTimeouts,
) -> ServerResult<()> {
    require_absolute_path(&opts.root, "--data")?;
    if timeouts.start_timeout_ms == 0 || timeouts.stop_timeout_ms == 0 {
        return Err(ServerError::InvalidArgument(
            "--start-timeout-ms and --stop-timeout-ms must be positive".into(),
        ));
    }

    let pid = std::process::id();
    if service_log {
        append_service_log(&opts.root, "starting console service host");
        println!("STATE START_PENDING error=0 pid={pid}");
        let _ = std::io::stdout().flush();
    }

    let stop_signal = Arc::new(Notify::new());
    let start_budget = Duration::from_millis(timeouts.start_timeout_ms);
    let runtime = tokio::time::timeout(start_budget, ServerRuntime::start(opts.clone()))
        .await
        .map_err(|_| {
            ServerError::Runtime(format!(
                "server startup exceeded --start-timeout-ms ({} ms)",
                timeouts.start_timeout_ms
            ))
        })??;

    let mut admin = match tokio::time::timeout(
        start_budget,
        ServerAdminHandle::start(Arc::clone(&runtime), &opts.root, Arc::clone(&stop_signal)),
    )
    .await
    {
        Ok(Ok(handle)) => handle,
        Ok(Err(err)) => {
            let _ = runtime.stop(true).await;
            return Err(err);
        }
        Err(_) => {
            let _ = runtime.stop(true).await;
            return Err(ServerError::Runtime(
                "admin pipe startup exceeded --start-timeout-ms".into(),
            ));
        }
    };

    if service_log {
        append_service_log(&opts.root, "STATE RUNNING");
        println!("STATE RUNNING error=0 pid={pid}");
        let _ = std::io::stdout().flush();
    } else {
        println!("{}", serde_json::to_string(&runtime.health())?);
        let _ = std::io::stdout().flush();
    }

    let ctrl_c_notify = Arc::clone(&stop_signal);
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        ctrl_c_notify.notify_waiters();
    });

    // In `service --console` mode, also accept `stop` / `shutdown` commands on stdin
    // (matching `service_host.cpp:212-218` & `upgrade.ts:321`), ignoring immediate EOF cleanly.
    if service_log {
        let stdin_notify = Arc::clone(&stop_signal);
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            let mut lock = stdin.lock();
            let mut line = String::new();
            loop {
                line.clear();
                match lock.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let cmd = line.trim();
                        if cmd == "stop" || cmd == "shutdown" {
                            stdin_notify.notify_waiters();
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
    }

    stop_signal.notified().await;
    if service_log {
        append_service_log(&opts.root, "STATE STOP_PENDING");
        println!("STATE STOP_PENDING error=0 pid={pid}");
        let _ = std::io::stdout().flush();
    }

    let stop_budget = Duration::from_millis(timeouts.stop_timeout_ms);
    admin.close().await;
    let stop_res = tokio::time::timeout(stop_budget, runtime.stop(false)).await;
    match stop_res {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return Err(err),
        Err(_) => {
            append_service_log(&opts.root, "stop timeout exceeded; forcing shutdown");
            let _ = runtime.stop(true).await;
            return Err(ServerError::Runtime(format!(
                "graceful stop exceeded --stop-timeout-ms ({} ms)",
                timeouts.stop_timeout_ms
            )));
        }
    }

    if service_log {
        append_service_log(&opts.root, "STATE STOPPED");
        println!("STATE STOPPED error=0 pid={pid}");
        let _ = std::io::stdout().flush();
    }
    Ok(())
}

/// Queries an existing Windows SCM service using real Win32 `OpenSCManagerW` / `OpenServiceW` /
/// `QueryServiceConfigW` / `QueryServiceStatusEx`. Never panics or fakes success.
pub fn query_windows_service_scm(service_name: &str) -> ServerResult<WindowsServiceInfo> {
    validate_service_name(service_name)?;
    #[cfg(windows)]
    {
        win_scm::query_service_config(service_name)
    }
    #[cfg(not(windows))]
    {
        let _ = service_name;
        Err(ServerError::Runtime(
            "Windows SCM queries are only supported on Windows".into(),
        ))
    }
}

/// Updates an existing stopped Windows SCM service's `lpBinaryPathName` atomically via
/// Win32 `ChangeServiceConfigW` after verifying its current state & `expected_binary_path`.
pub fn reconfigure_windows_service_scm(
    service_name: &str,
    expected_binary_path: &str,
    new_binary_path: &str,
) -> ServerResult<()> {
    validate_service_name(service_name)?;
    #[cfg(windows)]
    {
        win_scm::reconfigure_service_binary(service_name, expected_binary_path, new_binary_path)
    }
    #[cfg(not(windows))]
    {
        let _ = (service_name, expected_binary_path, new_binary_path);
        Err(ServerError::Runtime(
            "Windows SCM configuration is only supported on Windows".into(),
        ))
    }
}

fn execute_windows_service_action(
    action: ServiceManageAction,
    service_name: &str,
    bin_path: &str,
) -> ServerResult<()> {
    #[cfg(windows)]
    {
        win_scm::execute_service_action(action, service_name, bin_path)
    }
    #[cfg(not(windows))]
    {
        let _ = (action, service_name, bin_path);
        Err(ServerError::Runtime(
            "Windows SCM management is only supported on Windows".into(),
        ))
    }
}

#[cfg(windows)]
mod win_scm {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_SERVICE_DOES_NOT_EXIST, NO_ERROR,
    };
    use windows::Win32::System::Services::{
        ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
        ENUM_SERVICE_TYPE, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW,
        QueryServiceConfigW, QueryServiceStatusEx, RegisterServiceCtrlHandlerExW,
        SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE, SC_STATUS_PROCESS_INFO,
        SERVICE_ACCEPT_PRESHUTDOWN, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
        SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONTROL_INTERROGATE,
        SERVICE_CONTROL_PRESHUTDOWN, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
        SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_ERROR_NORMAL, SERVICE_NO_CHANGE,
        SERVICE_PAUSED, SERVICE_PAUSE_PENDING, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS,
        SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING, SERVICE_STATUS,
        SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE, SERVICE_STATUS_PROCESS, SERVICE_STOP,
        SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
        SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW,
    };
    use windows::core::PCWSTR;

    struct ScHandleGuard(SC_HANDLE);
    impl Drop for ScHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Valid `SC_HANDLE` returned by `OpenSCManagerW` / `OpenServiceW` / `CreateServiceW`.
                let _ = unsafe { CloseServiceHandle(self.0) };
            }
        }
    }

    fn encode_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn decode_pwstr(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while unsafe { *ptr.add(len) } != 0 {
            len += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
    }

    fn map_win32_scm_err(op: &str, name: &str, err: windows::core::Error) -> ServerError {
        let code = (err.code().0 as u32) & 0xFFFF;
        if code == ERROR_ACCESS_DENIED.0 {
            ServerError::Forbidden(format!(
                "{op} denied for Windows service `{name}` (run from an elevated Administrator terminal): {err}"
            ))
        } else if code == ERROR_SERVICE_DOES_NOT_EXIST.0 {
            ServerError::NotFound(format!(
                "Windows service `{name}` does not exist in SCM: {err}"
            ))
        } else {
            ServerError::Runtime(format!("{op} failed for `{name}`: {err}"))
        }
    }

    fn service_state_str(state: SERVICE_STATUS_CURRENT_STATE) -> &'static str {
        match state {
            SERVICE_STOPPED => "Stopped",
            SERVICE_START_PENDING => "StartPending",
            SERVICE_STOP_PENDING => "StopPending",
            SERVICE_RUNNING => "Running",
            SERVICE_PAUSE_PENDING => "PausePending",
            SERVICE_PAUSED => "Paused",
            _ => "Unknown",
        }
    }

    pub fn query_service_config(service_name: &str) -> ServerResult<WindowsServiceInfo> {
        // SAFETY: Read-only SCM query with valid handles closed via `ScHandleGuard`.
        unsafe {
            let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)
                .map_err(|e| map_win32_scm_err("OpenSCManagerW", service_name, e))?;
            let _scm_guard = ScHandleGuard(scm);

            let wide_name = encode_wide(service_name);
            let svc = OpenServiceW(
                scm,
                PCWSTR(wide_name.as_ptr()),
                SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS,
            )
            .map_err(|e| map_win32_scm_err("OpenServiceW", service_name, e))?;
            let _svc_guard = ScHandleGuard(svc);

            let mut ssp = SERVICE_STATUS_PROCESS::default();
            let mut needed = 0u32;
            let ssp_bytes = std::slice::from_raw_parts_mut(
                (&mut ssp as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
                std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
            );
            QueryServiceStatusEx(svc, SC_STATUS_PROCESS_INFO, Some(ssp_bytes), &mut needed)
                .map_err(|e| map_win32_scm_err("QueryServiceStatusEx", service_name, e))?;

            let mut cfg_needed = 0u32;
            if let Err(err) = QueryServiceConfigW(svc, None, 0, &mut cfg_needed) {
                let code = (err.code().0 as u32) & 0xFFFF;
                if code != ERROR_INSUFFICIENT_BUFFER.0 {
                    return Err(map_win32_scm_err("QueryServiceConfigW", service_name, err));
                }
            }
            let buf_len = (cfg_needed as usize).max(std::mem::size_of::<QUERY_SERVICE_CONFIGW>());
            let mut buf = vec![0u8; buf_len];
            QueryServiceConfigW(
                svc,
                Some(buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>()),
                buf.len() as u32,
                &mut cfg_needed,
            )
            .map_err(|e| map_win32_scm_err("QueryServiceConfigW", service_name, e))?;

            let cfg = &*(buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>());
            let binary_path = decode_pwstr(cfg.lpBinaryPathName.0);
            let account = decode_pwstr(cfg.lpServiceStartName.0);
            let start_type = match cfg.dwStartType {
                SERVICE_AUTO_START => "auto",
                SERVICE_DEMAND_START => "demand",
                SERVICE_DISABLED => "disabled",
                _ => "other",
            }
            .to_string();

            Ok(WindowsServiceInfo {
                name: service_name.to_string(),
                binary_path,
                state: service_state_str(ssp.dwCurrentState).to_string(),
                account,
                start_type,
                pid: ssp.dwProcessId,
            })
        }
    }

    pub fn reconfigure_service_binary(
        service_name: &str,
        expected_binary_path: &str,
        new_binary_path: &str,
    ) -> ServerResult<()> {
        let current = query_service_config(service_name)?;
        if current.state != "Stopped" {
            return Err(ServerError::Conflict(format!(
                "Windows service `{service_name}` is currently `{}` — stop it before upgrading or rolling back",
                current.state
            )));
        }
        if !expected_binary_path.is_empty()
            && !current
                .binary_path
                .eq_ignore_ascii_case(expected_binary_path)
        {
            return Err(ServerError::Conflict(format!(
                "Windows service `{service_name}` binary path changed unexpectedly (expected `{expected_binary_path}`, got `{}`)",
                current.binary_path
            )));
        }

        // SAFETY: Valid handles closed via `ScHandleGuard`, nul-terminated UTF-16 binary path.
        unsafe {
            let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)
                .map_err(|e| map_win32_scm_err("OpenSCManagerW", service_name, e))?;
            let _scm_guard = ScHandleGuard(scm);

            let wide_name = encode_wide(service_name);
            let svc = OpenServiceW(
                scm,
                PCWSTR(wide_name.as_ptr()),
                SERVICE_CHANGE_CONFIG | SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS,
            )
            .map_err(|e| map_win32_scm_err("OpenServiceW(SERVICE_CHANGE_CONFIG)", service_name, e))?;
            let _svc_guard = ScHandleGuard(svc);

            let wide_bin = encode_wide(new_binary_path);
            ChangeServiceConfigW(
                svc,
                ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                windows::Win32::System::Services::SERVICE_START_TYPE(SERVICE_NO_CHANGE),
                windows::Win32::System::Services::SERVICE_ERROR(SERVICE_NO_CHANGE),
                PCWSTR(wide_bin.as_ptr()),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
            )
            .map_err(|e| map_win32_scm_err("ChangeServiceConfigW", service_name, e))?;
        }
        Ok(())
    }

    pub fn execute_service_action(
        action: ServiceManageAction,
        service_name: &str,
        bin_path: &str,
    ) -> ServerResult<()> {
        // SAFETY: Win32 SCM calls with RAII `ScHandleGuard` handle cleanup and wide nul-terminated strings.
        unsafe {
            match action {
                ServiceManageAction::Install => {
                    if query_service_config(service_name).is_ok() {
                        return Err(ServerError::Conflict(format!(
                            "Windows service `{service_name}` already exists; refusing to overwrite"
                        )));
                    }
                    let scm = OpenSCManagerW(
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SC_MANAGER_CREATE_SERVICE,
                    )
                    .map_err(|e| map_win32_scm_err("OpenSCManagerW(CREATE_SERVICE)", service_name, e))?;
                    let _scm_guard = ScHandleGuard(scm);

                    let w_name = encode_wide(service_name);
                    let w_disp = encode_wide("Twilight Echo Server");
                    let w_bin = encode_wide(bin_path);
                    let w_acct = encode_wide(r"NT AUTHORITY\LocalService");
                    let svc = CreateServiceW(
                        scm,
                        PCWSTR(w_name.as_ptr()),
                        PCWSTR(w_disp.as_ptr()),
                        SERVICE_ALL_ACCESS,
                        SERVICE_WIN32_OWN_PROCESS,
                        SERVICE_DEMAND_START,
                        SERVICE_ERROR_NORMAL,
                        PCWSTR(w_bin.as_ptr()),
                        PCWSTR::null(),
                        None,
                        PCWSTR::null(),
                        PCWSTR(w_acct.as_ptr()),
                        PCWSTR::null(),
                    )
                    .map_err(|e| map_win32_scm_err("CreateServiceW", service_name, e))?;
                    let _svc_guard = ScHandleGuard(svc);
                    Ok(())
                }
                ServiceManageAction::Start => {
                    let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)
                        .map_err(|e| map_win32_scm_err("OpenSCManagerW", service_name, e))?;
                    let _scm_guard = ScHandleGuard(scm);
                    let w_name = encode_wide(service_name);
                    let svc = OpenServiceW(scm, PCWSTR(w_name.as_ptr()), SERVICE_START)
                        .map_err(|e| map_win32_scm_err("OpenServiceW(START)", service_name, e))?;
                    let _svc_guard = ScHandleGuard(svc);
                    StartServiceW(svc, None)
                        .map_err(|e| map_win32_scm_err("StartServiceW", service_name, e))
                }
                ServiceManageAction::Stop => {
                    let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)
                        .map_err(|e| map_win32_scm_err("OpenSCManagerW", service_name, e))?;
                    let _scm_guard = ScHandleGuard(scm);
                    let w_name = encode_wide(service_name);
                    let svc = OpenServiceW(scm, PCWSTR(w_name.as_ptr()), SERVICE_STOP)
                        .map_err(|e| map_win32_scm_err("OpenServiceW(STOP)", service_name, e))?;
                    let _svc_guard = ScHandleGuard(svc);
                    let mut st = SERVICE_STATUS::default();
                    ControlService(svc, SERVICE_CONTROL_STOP, &mut st)
                        .map_err(|e| map_win32_scm_err("ControlService(STOP)", service_name, e))
                }
                ServiceManageAction::Remove => {
                    let current = query_service_config(service_name)?;
                    if current.state != "Stopped" {
                        return Err(ServerError::Conflict(format!(
                            "Windows service `{service_name}` is not stopped (state={})",
                            current.state
                        )));
                    }
                    let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)
                        .map_err(|e| map_win32_scm_err("OpenSCManagerW", service_name, e))?;
                    let _scm_guard = ScHandleGuard(scm);
                    let w_name = encode_wide(service_name);
                    let svc = OpenServiceW(scm, PCWSTR(w_name.as_ptr()), SERVICE_ALL_ACCESS)
                        .map_err(|e| map_win32_scm_err("OpenServiceW(DELETE)", service_name, e))?;
                    let _svc_guard = ScHandleGuard(svc);
                    DeleteService(svc)
                        .map_err(|e| map_win32_scm_err("DeleteService", service_name, e))
                }
                ServiceManageAction::Plan | ServiceManageAction::Status => Ok(()),
            }
        }
    }

    struct ScmContext {
        service_name: String,
        opts: ServerRuntimeOptions,
        timeouts: ServiceTimeouts,
        stop_notify: Arc<Notify>,
        shutdown_requested: AtomicBool,
        status_handle_ptr: Mutex<usize>,
        checkpoint: AtomicU32,
        current_state: Mutex<SERVICE_STATUS>,
    }

    static ACTIVE_SCM: Mutex<Option<Arc<ScmContext>>> = Mutex::new(None);

    fn update_status(ctx: &ScmContext, state: SERVICE_STATUS_CURRENT_STATE, win32_exit_code: u32) {
        let accepted = if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_PRESHUTDOWN
        } else {
            0
        };
        let pending = state == SERVICE_START_PENDING || state == SERVICE_STOP_PENDING;
        let cp = if pending {
            ctx.checkpoint.fetch_add(1, Ordering::Relaxed) + 1
        } else {
            ctx.checkpoint.store(0, Ordering::Relaxed);
            0
        };
        let wait_hint = match state {
            SERVICE_START_PENDING => ctx.timeouts.start_timeout_ms.min(30_000) as u32,
            SERVICE_STOP_PENDING => ctx.timeouts.stop_timeout_ms.min(30_000) as u32,
            _ => 0,
        };
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: accepted,
            dwWin32ExitCode: win32_exit_code,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: cp,
            dwWaitHint: wait_hint,
        };
        *ctx.current_state.lock() = status;
        let ptr_val = *ctx.status_handle_ptr.lock();
        if ptr_val != 0 {
            let handle = SERVICE_STATUS_HANDLE(ptr_val as *mut c_void);
            // SAFETY: Valid `SERVICE_STATUS_HANDLE` registered for current process SCM thread.
            let _ = unsafe { SetServiceStatus(handle, &status) };
        }
    }

    unsafe extern "system" fn service_ctrl_handler(
        control: u32,
        _event_type: u32,
        _event_data: *mut c_void,
        _context: *mut c_void,
    ) -> u32 {
        let guard = ACTIVE_SCM.lock();
        let Some(ctx) = guard.as_ref() else {
            return NO_ERROR.0;
        };
        match control {
            SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN | SERVICE_CONTROL_PRESHUTDOWN => {
                if control != SERVICE_CONTROL_STOP {
                    ctx.shutdown_requested.store(true, Ordering::Release);
                }
                update_status(ctx, SERVICE_STOP_PENDING, NO_ERROR.0);
                ctx.stop_notify.notify_waiters();
                NO_ERROR.0
            }
            SERVICE_CONTROL_INTERROGATE => {
                let ptr_val = *ctx.status_handle_ptr.lock();
                if ptr_val != 0 {
                    let handle = SERVICE_STATUS_HANDLE(ptr_val as *mut c_void);
                    let status = *ctx.current_state.lock();
                    // SAFETY: `handle` is registered for this process.
                    let _ = unsafe { SetServiceStatus(handle, &status) };
                }
                NO_ERROR.0
            }
            _ => NO_ERROR.0,
        }
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut windows::core::PWSTR) {
        let Some(ctx) = ACTIVE_SCM.lock().clone() else {
            return;
        };
        let name_wide = encode_wide(&ctx.service_name);
        // SAFETY: Registers control handler on SCM dispatcher thread.
        let Ok(handle) = (unsafe {
            RegisterServiceCtrlHandlerExW(
                PCWSTR(name_wide.as_ptr()),
                Some(service_ctrl_handler),
                None,
            )
        }) else {
            append_service_log(&ctx.opts.root, "RegisterServiceCtrlHandlerExW failed");
            return;
        };
        *ctx.status_handle_ptr.lock() = handle.0 as usize;
        update_status(&ctx, SERVICE_START_PENDING, NO_ERROR.0);

        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                append_service_log(&ctx.opts.root, &format!("tokio runtime error: {e}"));
                update_status(&ctx, SERVICE_STOPPED, 1);
                return;
            }
        };

        let exit_code = rt.block_on(async {
            append_service_log(&ctx.opts.root, "starting SCM hosted server");
            let start_budget = Duration::from_millis(ctx.timeouts.start_timeout_ms);
            let server_rt =
                match tokio::time::timeout(start_budget, ServerRuntime::start(ctx.opts.clone()))
                    .await
                {
                    Ok(Ok(s)) => s,
                    Ok(Err(e)) => {
                        append_service_log(&ctx.opts.root, &format!("startup error: {e}"));
                        return 1u32;
                    }
                    Err(_) => {
                        append_service_log(&ctx.opts.root, "startup timeout exceeded");
                        return 1460u32; // ERROR_TIMEOUT
                    }
                };
            let mut admin = match ServerAdminHandle::start(
                Arc::clone(&server_rt),
                &ctx.opts.root,
                Arc::clone(&ctx.stop_notify),
            )
            .await
            {
                Ok(a) => a,
                Err(e) => {
                    append_service_log(&ctx.opts.root, &format!("admin pipe error: {e}"));
                    let _ = server_rt.stop(true).await;
                    return 1u32;
                }
            };

            update_status(&ctx, SERVICE_RUNNING, NO_ERROR.0);
            append_service_log(&ctx.opts.root, "SERVICE_RUNNING");

            ctx.stop_notify.notified().await;
            update_status(&ctx, SERVICE_STOP_PENDING, NO_ERROR.0);
            admin.close().await;

            let stop_budget = Duration::from_millis(ctx.timeouts.stop_timeout_ms);
            let forced = ctx.shutdown_requested.load(Ordering::Acquire);
            match tokio::time::timeout(stop_budget, server_rt.stop(forced)).await {
                Ok(Ok(())) => 0u32,
                Ok(Err(e)) => {
                    append_service_log(&ctx.opts.root, &format!("stop error: {e}"));
                    1u32
                }
                Err(_) => {
                    append_service_log(&ctx.opts.root, "stop timeout exceeded; forcing stop");
                    let _ = server_rt.stop(true).await;
                    1460u32
                }
            }
        });

        append_service_log(&ctx.opts.root, "SERVICE_STOPPED");
        update_status(&ctx, SERVICE_STOPPED, exit_code);
    }

    pub fn dispatch_windows_service(
        service_name: &str,
        opts: ServerRuntimeOptions,
        timeouts: ServiceTimeouts,
    ) -> ServerResult<()> {
        validate_service_name(service_name)?;
        if timeouts.start_timeout_ms == 0 || timeouts.stop_timeout_ms == 0 {
            return Err(ServerError::InvalidArgument(
                "--start-timeout-ms and --stop-timeout-ms must be positive".into(),
            ));
        }
        fs::create_dir_all(&opts.root)?;

        let ctx = Arc::new(ScmContext {
            service_name: service_name.to_string(),
            opts,
            timeouts,
            stop_notify: Arc::new(Notify::new()),
            shutdown_requested: AtomicBool::new(false),
            status_handle_ptr: Mutex::new(0),
            checkpoint: AtomicU32::new(0),
            current_state: Mutex::new(SERVICE_STATUS::default()),
        });
        *ACTIVE_SCM.lock() = Some(ctx);

        let mut wide = encode_wide(service_name);
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: windows::core::PWSTR(wide.as_mut_ptr()),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW::default(),
        ];
        // SAFETY: Null-terminated service table entry points to live `wide` buffer until SCM returns.
        unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.map_err(|e| {
            ServerError::Runtime(format!(
                "StartServiceCtrlDispatcherW failed (pass --console outside Windows SCM): {e}"
            ))
        })?;
        *ACTIVE_SCM.lock() = None;
        Ok(())
    }
}

/// Connects to the Windows Service Control Manager (`SERVICE_WIN32_OWN_PROCESS`) honoring
/// `timeouts`, or returns a diagnostic error if launched outside SCM without `--console`.
pub fn run_windows_scm_service(
    service_name: &str,
    opts: ServerRuntimeOptions,
    timeouts: ServiceTimeouts,
) -> ServerResult<()> {
    require_absolute_path(&opts.root, "--data")?;
    #[cfg(windows)]
    {
        win_scm::dispatch_windows_service(service_name, opts, timeouts)
    }
    #[cfg(not(windows))]
    {
        let _ = (service_name, opts, timeouts);
        Err(ServerError::Runtime(
            "Windows SCM hosting is only supported on Windows".into(),
        ))
    }
}
