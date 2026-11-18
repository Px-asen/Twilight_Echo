//! Embedded Windows SCM Service Host (`TwilightEchoServer`, `SERVICE_WIN32_OWN_PROCESS`)
//! and `--console` service runner inside the single `twilight-server.exe` binary.
//!
//! Replaces `native/server-service/service_host.cpp` without requiring a separate child wrapper.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::SystemTime;

use parking_lot::Mutex;
use tokio::sync::Notify;

use crate::admin::ServerAdminHandle;
use crate::error::{ServerError, ServerResult};
use crate::profile::{SERVER_SERVICE_LOG_FILE, require_absolute_path};
use crate::runtime::{ServerRuntime, ServerRuntimeOptions};

/// Default Windows SCM service name (`service_host.cpp:25`).
pub const DEFAULT_SERVICE_NAME: &str = "TwilightEchoServer";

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

/// Runs headless daemon + admin pipe in foreground console mode (`--console` / `start`).
pub async fn run_console_host(opts: ServerRuntimeOptions, service_log: bool) -> ServerResult<()> {
    require_absolute_path(&opts.root, "--data")?;
    if service_log {
        append_service_log(&opts.root, "starting console service host");
    }

    let stop_signal = Arc::new(Notify::new());
    let runtime = ServerRuntime::start(opts.clone()).await?;
    let mut admin =
        ServerAdminHandle::start(Arc::clone(&runtime), &opts.root, Arc::clone(&stop_signal))
            .await?;

    if service_log {
        append_service_log(&opts.root, "STATE RUNNING");
    }
    println!("{}", serde_json::to_string(&runtime.health())?);

    let ctrl_c_notify = Arc::clone(&stop_signal);
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        ctrl_c_notify.notify_waiters();
    });

    stop_signal.notified().await;
    if service_log {
        append_service_log(&opts.root, "STATE STOP_PENDING");
    }
    admin.close().await;
    runtime.stop(false).await?;
    if service_log {
        append_service_log(&opts.root, "STATE STOPPED");
    }
    Ok(())
}

#[cfg(windows)]
mod win_scm {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::NO_ERROR;
    use windows::Win32::System::Services::{
        RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_PRESHUTDOWN, SERVICE_ACCEPT_SHUTDOWN,
        SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_PRESHUTDOWN,
        SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING,
        SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE, SERVICE_STOP_PENDING,
        SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
        StartServiceCtrlDispatcherW,
    };
    use windows::core::PCWSTR;

    struct ScmContext {
        service_name: String,
        opts: ServerRuntimeOptions,
        stop_notify: Arc<Notify>,
        shutdown_requested: AtomicBool,
        handle_raw: AtomicU32,
        // Store handle pointer as usize since SERVICE_STATUS_HANDLE is `isize`/`*mut c_void`.
        status_handle_ptr: Mutex<usize>,
        checkpoint: AtomicU32,
        current_state: Mutex<SERVICE_STATUS>,
    }

    static ACTIVE_SCM: Mutex<Option<Arc<ScmContext>>> = Mutex::new(None);

    fn encode_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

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
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: accepted,
            dwWin32ExitCode: win32_exit_code,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: cp,
            dwWaitHint: if pending { 10_000 } else { 0 },
        };
        *ctx.current_state.lock() = status;
        let ptr_val = *ctx.status_handle_ptr.lock();
        if ptr_val != 0 {
            let handle = SERVICE_STATUS_HANDLE(ptr_val as *mut c_void);
            // SAFETY: Valid `SERVICE_STATUS_HANDLE` registered for current process SCM thread.
            let _ = unsafe { SetServiceStatus(handle, &status) };
        }
        let _ = &ctx.handle_raw;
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
            let server_rt = match ServerRuntime::start(ctx.opts.clone()).await {
                Ok(s) => s,
                Err(e) => {
                    append_service_log(&ctx.opts.root, &format!("startup error: {e}"));
                    return 1u32;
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
            let stop_res = server_rt.stop(false).await;
            if let Err(e) = stop_res {
                append_service_log(&ctx.opts.root, &format!("stop error: {e}"));
                return 1u32;
            }
            0u32
        });

        append_service_log(&ctx.opts.root, "SERVICE_STOPPED");
        update_status(&ctx, SERVICE_STOPPED, exit_code);
    }

    pub fn dispatch_windows_service(
        service_name: &str,
        opts: ServerRuntimeOptions,
    ) -> ServerResult<()> {
        if service_name.is_empty() || service_name.contains(['\\', '/', '\r', '\n']) {
            return Err(ServerError::InvalidArgument(
                "invalid Windows service name".into(),
            ));
        }
        fs::create_dir_all(&opts.root)?;

        let ctx = Arc::new(ScmContext {
            service_name: service_name.to_string(),
            opts,
            stop_notify: Arc::new(Notify::new()),
            shutdown_requested: AtomicBool::new(false),
            handle_raw: AtomicU32::new(0),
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

/// Connects to the Windows Service Control Manager (`SERVICE_WIN32_OWN_PROCESS`) or falls back
/// cleanly with explicit diagnostic error if launched outside SCM without `--console`.
pub fn run_windows_scm_service(service_name: &str, opts: ServerRuntimeOptions) -> ServerResult<()> {
    require_absolute_path(&opts.root, "--data")?;
    #[cfg(windows)]
    {
        win_scm::dispatch_windows_service(service_name, opts)
    }
    #[cfg(not(windows))]
    {
        let _ = (service_name, opts);
        Err(ServerError::Runtime(
            "Windows SCM hosting is only supported on Windows".into(),
        ))
    }
}
