//! Windows crash & minidump capture parity (`windowsCrashCapture.ts` & `windowsEvidence.ts`).
//!
//! - Resolves `twilight-crash-helper.exe` and exports `TWILIGHT_DEBUG_*` env vars for
//!   native child processes (`twilight-vst3-host.exe`, `twilight-vst3-scanner.exe`).
//! - Installs an in-process panic hook (`crashes/panic-<pid>-<ts>.json`) and dynamically
//!   resolved `SetUnhandledExceptionFilter` + `MiniDumpWriteDump` handler
//!   (`crashes/crash-<pid>-<ts>.dmp` + `.json` + `crashes/attach-<pid>.json`), honoring
//!   the 3-dump per-session limit and `capacity-reached` sentinel.
//! - Collects Windows module inventories and Application Error (Event ID 1000) + OS build
//!   evidence for timed debug sessions.

use std::ffi::c_void;
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId};
use windows_core::{BOOL, PCSTR, PCWSTR};

pub const MAX_SESSION_DUMPS: usize = 3;
const MAX_CRASH_METADATA_BYTES: u64 = 16 * 1024 * 1024;
const MINIDUMP_NORMAL: u32 = 0x0000_0000;
const MINIDUMP_WITH_UNLOADED_MODULES: u32 = 0x0000_0020;
const MINIDUMP_WITH_THREAD_INFO: u32 = 0x0000_1000;
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static ENV_MUTEX: Mutex<()> = Mutex::new(());
static CAPTURE_CONFIG: Mutex<Option<ActiveCaptureConfig>> = Mutex::new(None);
static PANIC_HOOK_ONCE: Once = Once::new();
static EXCEPTION_FILTER_ONCE: Once = Once::new();
static EXCEPTION_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static PREV_EXCEPTION_FILTER: Mutex<Option<UnhandledExceptionFilterFn>> = Mutex::new(None);

#[derive(Clone, Debug)]
struct ActiveCaptureConfig {
    session_id: String,
    session_dir: PathBuf,
    crashes_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashCollectorReceipt {
    pub process_id: u32,
    pub status: String,
    #[serde(default)]
    pub architecture: Option<String>,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub error_code: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashCaptureInstallStatus {
    pub main_state: String,
    pub helper_available: bool,
    pub helper_path: Option<PathBuf>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashSessionSummary {
    pub dumps: usize,
    pub dump_bytes: u64,
    pub collectors: Vec<CrashCollectorReceipt>,
    pub warnings: Vec<String>,
}

#[repr(C)]
struct ExceptionRecord {
    exception_code: u32,
    exception_flags: u32,
    exception_record: *mut ExceptionRecord,
    exception_address: *mut c_void,
    number_parameters: u32,
    exception_information: [usize; 15],
}

#[repr(C)]
struct ExceptionPointers {
    exception_record: *mut ExceptionRecord,
    context_record: *mut c_void,
}

#[repr(C)]
struct MiniDumpExceptionInformation {
    thread_id: u32,
    exception_pointers: *const ExceptionPointers,
    client_pointers: BOOL,
}

#[repr(C)]
#[allow(non_snake_case)]
struct ModuleEntry32W {
    dwSize: u32,
    th32ModuleID: u32,
    th32ProcessID: u32,
    GlblcntUsage: u32,
    ProccntUsage: u32,
    modBaseAddr: *mut u8,
    modBaseSize: u32,
    hModule: HMODULE,
    szModule: [u16; 256],
    szExePath: [u16; 260],
}

type UnhandledExceptionFilterFn = unsafe extern "system" fn(*const ExceptionPointers) -> i32;
type SetUnhandledExceptionFilterFn =
    unsafe extern "system" fn(Option<UnhandledExceptionFilterFn>) -> Option<UnhandledExceptionFilterFn>;
type MiniDumpWriteDumpFn = unsafe extern "system" fn(
    HANDLE,
    u32,
    HANDLE,
    u32,
    *const MiniDumpExceptionInformation,
    *const c_void,
    *const c_void,
) -> BOOL;
type CreateToolhelp32SnapshotFn = unsafe extern "system" fn(u32, u32) -> HANDLE;
type Module32Fn = unsafe extern "system" fn(HANDLE, *mut ModuleEntry32W) -> BOOL;

fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn wide_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn now_epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

fn current_arch_label() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "ia32",
        "aarch64" => "arm64",
        other => other,
    }
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_data()?;
    }
    fs::rename(&tmp, path)
}

/// Locates `twilight-crash-helper.exe` adjacent to the executable or under `resources/audio-engine`.
pub fn resolve_crash_helper_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("twilight-crash-helper.exe"));
        candidates.push(dir.join("resources").join("audio-engine").join("twilight-crash-helper.exe"));
        if let Some(parent) = dir.parent() {
            candidates.push(
                parent
                    .join("resources")
                    .join("audio-engine")
                    .join("twilight-crash-helper.exe"),
            );
            if let Some(grand) = parent.parent() {
                candidates.push(
                    grand
                        .join("resources")
                        .join("audio-engine")
                        .join("twilight-crash-helper.exe"),
                );
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(
            cwd.join("resources")
                .join("audio-engine")
                .join("twilight-crash-helper.exe"),
        );
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Configures or clears `TWILIGHT_DEBUG_*` environment variables for native child processes
/// (`twilight-vst3-host.exe`, `twilight-vst3-scanner.exe`, `twilight-audio-host.exe`).
pub fn configure_debug_env(
    session_id: Option<&str>,
    directory: Option<&Path>,
    capture_crashes: bool,
) -> Option<PathBuf> {
    let helper = resolve_crash_helper_path();
    let _guard = ENV_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        match (session_id, directory) {
            (Some(id), Some(dir)) => {
                std::env::set_var("TWILIGHT_DEBUG_SESSION_ID", id);
                std::env::set_var("TWILIGHT_DEBUG_DIRECTORY", dir);
                if capture_crashes {
                    std::env::set_var("TWILIGHT_DEBUG_CRASHES", "1");
                } else {
                    std::env::remove_var("TWILIGHT_DEBUG_CRASHES");
                }
                if let Some(ref h) = helper {
                    std::env::set_var("TWILIGHT_DEBUG_CRASH_HELPER", h);
                } else {
                    std::env::remove_var("TWILIGHT_DEBUG_CRASH_HELPER");
                }
            }
            _ => {
                std::env::remove_var("TWILIGHT_DEBUG_SESSION_ID");
                std::env::remove_var("TWILIGHT_DEBUG_DIRECTORY");
                std::env::remove_var("TWILIGHT_DEBUG_CRASHES");
                std::env::remove_var("TWILIGHT_DEBUG_CRASH_HELPER");
            }
        }
    }
    helper
}

fn count_existing_dumps(crashes_dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(crashes_dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dmp"))
        })
        .count()
}

fn write_panic_receipt(cfg: &ActiveCaptureConfig, info: &std::panic::PanicHookInfo<'_>) {
    if cfg.session_dir.join("capacity-reached").exists() {
        return;
    }
    let pid = std::process::id();
    let tid = unsafe { GetCurrentThreadId() };
    let ts = now_epoch_ms();
    let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_string()
    };
    let location = info
        .location()
        .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()));
    let bt = std::backtrace::Backtrace::force_capture().to_string();
    let bt_trimmed: String = bt.chars().take(16 * 1024).collect();
    let payload = json!({
        "status": "panic",
        "sessionId": cfg.session_id,
        "processId": pid,
        "threadId": tid,
        "timestamp": ts.to_string(),
        "architecture": current_arch_label(),
        "message": message,
        "location": location,
        "backtrace": bt_trimmed,
    });
    let file_path = cfg.crashes_dir.join(format!("panic-{pid}-{ts}.json"));
    if let Ok(bytes) = serde_json::to_vec_pretty(&payload) {
        let _ = write_atomic_bytes(&file_path, &bytes);
    }
}

unsafe extern "system" fn unhandled_exception_handler(
    exception_info: *const ExceptionPointers,
) -> i32 {
    if !EXCEPTION_IN_FLIGHT.swap(true, Ordering::AcqRel) {
        let cfg_opt = CAPTURE_CONFIG.lock().ok().and_then(|g| g.clone());
        if let Some(cfg) = cfg_opt {
            let pid = std::process::id();
            let tid = unsafe { GetCurrentThreadId() };
            let ts = now_epoch_ms();
            let (exc_code, exc_addr) = if !exception_info.is_null() {
                let rec = unsafe { (*exception_info).exception_record };
                if !rec.is_null() {
                    let code = unsafe { (*rec).exception_code };
                    let addr = unsafe { (*rec).exception_address as usize };
                    (Some(format!("0x{code:08x}")), Some(format!("0x{addr:x}")))
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

            let mut dump_status = "skipped-capacity";
            let mut dump_file: Option<String> = None;
            let mut dump_error: Option<u32> = None;

            if !cfg.session_dir.join("capacity-reached").exists() {
                if count_existing_dumps(&cfg.crashes_dir) >= MAX_SESSION_DUMPS {
                    dump_status = "skipped-limit";
                } else {
                    let _ = fs::create_dir_all(&cfg.crashes_dir);
                    let dmp_name = format!("crash-{pid}-{ts}.dmp");
                    let dmp_path = cfg.crashes_dir.join(&dmp_name);
                    let dbghelp_name = to_wide_null("dbghelp.dll");
                    let dbghelp = unsafe { LoadLibraryW(PCWSTR(dbghelp_name.as_ptr())) };
                    match dbghelp {
                        Ok(module) => {
                            let proc = unsafe {
                                GetProcAddress(module, PCSTR(c"MiniDumpWriteDump".as_ptr() as _))
                            };
                            if let Some(raw_fn) = proc {
                                let write_dump: MiniDumpWriteDumpFn =
                                    unsafe { std::mem::transmute(raw_fn) };
                                if let Ok(file) = File::create(&dmp_path) {
                                    let h_file = HANDLE(file.as_raw_handle());
                                    let dump_type = MINIDUMP_NORMAL
                                        | MINIDUMP_WITH_UNLOADED_MODULES
                                        | MINIDUMP_WITH_THREAD_INFO;
                                    let ex_param = MiniDumpExceptionInformation {
                                        thread_id: tid,
                                        exception_pointers: exception_info,
                                        client_pointers: BOOL(0),
                                    };
                                    let ex_ptr = if exception_info.is_null() {
                                        std::ptr::null()
                                    } else {
                                        &ex_param as *const MiniDumpExceptionInformation
                                    };
                                    let ok = unsafe {
                                        write_dump(
                                            GetCurrentProcess(),
                                            pid,
                                            h_file,
                                            dump_type,
                                            ex_ptr,
                                            std::ptr::null(),
                                            std::ptr::null(),
                                        )
                                    };
                                    if ok.as_bool() {
                                        dump_status = "written";
                                        dump_file = Some(format!("crashes/{dmp_name}"));
                                    } else {
                                        dump_status = "failed";
                                        dump_error = Some(unsafe { GetLastError().0 });
                                        drop(file);
                                        let _ = fs::remove_file(&dmp_path);
                                    }
                                } else {
                                    dump_status = "failed";
                                    dump_error = Some(unsafe { GetLastError().0 });
                                }
                            } else {
                                dump_status = "failed";
                                dump_error = Some(unsafe { GetLastError().0 });
                            }
                        }
                        Err(_) => {
                            dump_status = "failed";
                            dump_error = Some(unsafe { GetLastError().0 });
                        }
                    }
                }
            }

            let receipt = json!({
                "processId": pid,
                "threadId": tid,
                "sessionId": cfg.session_id,
                "timestamp": ts.to_string(),
                "exceptionCode": exc_code,
                "exceptionAddress": exc_addr,
                "dumpStatus": dump_status,
                "dumpFile": dump_file,
                "errorCode": dump_error,
            });
            let receipt_path = cfg.crashes_dir.join(format!("crash-{pid}-{ts}.json"));
            if let Ok(bytes) = serde_json::to_vec_pretty(&receipt) {
                let _ = write_atomic_bytes(&receipt_path, &bytes);
            }
        }
        EXCEPTION_IN_FLIGHT.store(false, Ordering::Release);
    }

    if let Ok(guard) = PREV_EXCEPTION_FILTER.lock()
        && let Some(prev) = *guard
    {
        return unsafe { prev(exception_info) };
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// Installs the in-process Windows crash & panic capture hooks for the active debug session,
/// writes `crashes/attach-<pid>.json`, and checks whether `twilight-crash-helper.exe` exists.
pub fn install_in_process_capture(
    session_id: &str,
    session_dir: &Path,
) -> CrashCaptureInstallStatus {
    let crashes_dir = session_dir.join("crashes");
    let helper_path = resolve_crash_helper_path();
    let helper_available = helper_path.is_some();
    let pid = std::process::id();
    let attach_path = crashes_dir.join(format!("attach-{pid}.json"));

    if let Err(err) = fs::create_dir_all(&crashes_dir) {
        let msg = format!("create crashes dir: {err}");
        return CrashCaptureInstallStatus {
            main_state: "failed".into(),
            helper_available,
            helper_path,
            error: Some(msg),
        };
    }

    if let Ok(mut guard) = CAPTURE_CONFIG.lock() {
        *guard = Some(ActiveCaptureConfig {
            session_id: session_id.to_string(),
            session_dir: session_dir.to_path_buf(),
            crashes_dir: crashes_dir.clone(),
        });
    }

    PANIC_HOOK_ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let cfg_opt = CAPTURE_CONFIG.lock().ok().and_then(|g| g.clone());
            if let Some(cfg) = cfg_opt {
                write_panic_receipt(&cfg, info);
            }
            prev(info);
        }));
    });

    let mut filter_error: Option<(String, Option<u32>)> = None;
    EXCEPTION_FILTER_ONCE.call_once(|| {
        let k32 = to_wide_null("kernel32.dll");
        match unsafe { LoadLibraryW(PCWSTR(k32.as_ptr())) } {
            Ok(module) => {
                let proc = unsafe {
                    GetProcAddress(module, PCSTR(c"SetUnhandledExceptionFilter".as_ptr() as _))
                };
                if let Some(raw_fn) = proc {
                    let set_filter: SetUnhandledExceptionFilterFn =
                        unsafe { std::mem::transmute(raw_fn) };
                    let prev = unsafe { set_filter(Some(unhandled_exception_handler)) };
                    if let Ok(mut guard) = PREV_EXCEPTION_FILTER.lock() {
                        *guard = prev;
                    }
                } else {
                    filter_error = Some((
                        "SetUnhandledExceptionFilter unavailable".into(),
                        Some(unsafe { GetLastError().0 }),
                    ));
                }
            }
            Err(e) => {
                filter_error = Some((e.to_string(), Some(unsafe { GetLastError().0 })));
            }
        }
    });

    let (main_state, receipt_json, error_out) = if let Some((err, code)) = filter_error {
        (
            "failed".to_string(),
            json!({
                "status": "failed",
                "processId": pid,
                "architecture": current_arch_label(),
                "stage": "in-process-filter",
                "errorCode": code,
                "error": err,
            }),
            Some(err),
        )
    } else {
        (
            "active".to_string(),
            json!({
                "status": "attached",
                "processId": pid,
                "architecture": current_arch_label(),
                "stage": "in-process",
                "sessionId": session_id,
            }),
            None,
        )
    };

    if let Ok(bytes) = serde_json::to_vec_pretty(&receipt_json) {
        let _ = write_atomic_bytes(&attach_path, &bytes);
    }

    CrashCaptureInstallStatus {
        main_state,
        helper_available,
        helper_path,
        error: error_out,
    }
}

/// Clears active in-process capture configuration (e.g., when a debug session ends or in tests).
pub fn clear_in_process_capture() {
    if let Ok(mut guard) = CAPTURE_CONFIG.lock() {
        *guard = None;
    }
}

/// Triggers the panic receipt writer directly for verification without terminating the process.
#[doc(hidden)]
pub fn record_panic_message_for_test(message: &str) {
    let cfg_opt = CAPTURE_CONFIG.lock().ok().and_then(|g| g.clone());
    let Some(cfg) = cfg_opt else {
        return;
    };
    if cfg.session_dir.join("capacity-reached").exists() {
        return;
    }
    let pid = std::process::id();
    let tid = unsafe { GetCurrentThreadId() };
    let ts = now_epoch_ms();
    let payload = json!({
        "status": "panic",
        "sessionId": cfg.session_id,
        "processId": pid,
        "threadId": tid,
        "timestamp": ts.to_string(),
        "architecture": current_arch_label(),
        "message": message,
        "location": Value::Null,
        "backtrace": "",
    });
    let file_path = cfg.crashes_dir.join(format!("panic-{pid}-{ts}.json"));
    if let Ok(bytes) = serde_json::to_vec_pretty(&payload) {
        let _ = write_atomic_bytes(&file_path, &bytes);
    }
}

/// Reads `crashes/` inside a debug session directory and summarizes `.dmp` files & collector receipts.
pub fn collect_crash_status(session_dir: &Path) -> CrashSessionSummary {
    collect_crash_status_with_locale(session_dir, crate::locale::active_locale())
}

/// Same as [`collect_crash_status`] using an explicit `locale` for warning strings.
pub fn collect_crash_status_with_locale(
    session_dir: &Path,
    locale: crate::locale::Win32Locale,
) -> CrashSessionSummary {
    let mut summary = CrashSessionSummary::default();
    let crashes_dir = session_dir.join("crashes");
    let Ok(entries) = fs::read_dir(&crashes_dir) else {
        return summary;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with(".tmp") {
            continue;
        }
        if name.ends_with(".dmp") {
            summary.dumps += 1;
            summary.dump_bytes = summary.dump_bytes.saturating_add(meta.len());
            continue;
        }
        let is_attach = name.starts_with("attach-") && name.ends_with(".json");
        let is_crash = (name.starts_with("crash-") || name.starts_with("panic-"))
            && name.ends_with(".json");
        if !is_attach && !is_crash {
            continue;
        }
        if meta.len() > MAX_CRASH_METADATA_BYTES {
            summary
                .warnings
                .push(format!("crashes/{name}: Crash metadata exceeds 16 MiB"));
            continue;
        }
        match fs::read_to_string(&path)
            .ok()
            .and_then(|txt| serde_json::from_str::<Value>(&txt).ok())
        {
            Some(record) => {
                let parsed_pid = record["processId"].as_u64().map(|v| v as u32).or_else(|| {
                    name.strip_prefix("attach-")
                        .and_then(|s| s.strip_suffix(".json"))
                        .and_then(|s| s.parse::<u32>().ok())
                });
                let pid = parsed_pid.unwrap_or(0);
                let status_str = record["status"].as_str().unwrap_or("unknown");
                if is_attach {
                    summary.collectors.push(CrashCollectorReceipt {
                        process_id: pid,
                        status: if status_str == "attached" {
                            "attached".into()
                        } else {
                            "failed".into()
                        },
                        architecture: record["architecture"].as_str().map(str::to_owned),
                        stage: record["stage"].as_str().map(str::to_owned),
                        error_code: record["errorCode"].as_i64(),
                        error: record["error"].as_str().map(str::to_owned),
                    });
                }
                if status_str == "failed" || record["dumpStatus"].as_str() == Some("failed") {
                    let stage = record["stage"].as_str().unwrap_or("dump");
                    let err_code = record["errorCode"]
                        .as_i64()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "unknown".into());
                    summary.warnings.push(if locale.is_en() {
                        format!("Crash capture failed: PID {pid} · {stage} · system error {err_code}")
                    } else {
                        format!("崩溃采集失败：PID {pid} · {stage} · 系统错误 {err_code}")
                    });
                }
            }
            None => {
                summary
                    .warnings
                    .push(format!("crashes/{name}: invalid crash receipt JSON"));
            }
        }
    }
    summary.collectors.sort_by_key(|c| c.process_id);
    summary
}

/// Enumerates loaded DLLs/modules for the given Windows process IDs using Toolhelp32 APIs.
pub fn collect_windows_modules(pids: &[u32]) -> Vec<Value> {
    let mut unique_pids: Vec<u32> = pids.iter().copied().filter(|&p| p > 0).collect();
    unique_pids.sort_unstable();
    unique_pids.dedup();
    unique_pids.truncate(64);

    let k32_name = to_wide_null("kernel32.dll");
    let Ok(k32) = (unsafe { LoadLibraryW(PCWSTR(k32_name.as_ptr())) }) else {
        return unique_pids
            .into_iter()
            .map(|pid| json!({"processId": pid, "status": "failed", "error": "kernel32 unavailable"}))
            .collect();
    };
    let snap_fn: Option<CreateToolhelp32SnapshotFn> = unsafe {
        GetProcAddress(k32, PCSTR(c"CreateToolhelp32Snapshot".as_ptr() as _))
            .map(|f| std::mem::transmute(f))
    };
    let first_fn: Option<Module32Fn> = unsafe {
        GetProcAddress(k32, PCSTR(c"Module32FirstW".as_ptr() as _))
            .map(|f| std::mem::transmute(f))
    };
    let next_fn: Option<Module32Fn> = unsafe {
        GetProcAddress(k32, PCSTR(c"Module32NextW".as_ptr() as _))
            .map(|f| std::mem::transmute(f))
    };
    let (Some(create_snap), Some(mod_first), Some(mod_next)) = (snap_fn, first_fn, next_fn) else {
        return unique_pids
            .into_iter()
            .map(|pid| json!({"processId": pid, "status": "failed", "error": "Toolhelp32 API unavailable"}))
            .collect();
    };

    unique_pids
        .into_iter()
        .map(|pid| {
            let snap = unsafe { create_snap(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
            if snap.is_invalid() {
                let code = unsafe { GetLastError().0 };
                return json!({
                    "processId": pid,
                    "status": "failed",
                    "error": format!("CreateToolhelp32Snapshot error {code}")
                });
            }
            let mut modules = Vec::new();
            let mut entry: ModuleEntry32W = unsafe { std::mem::zeroed() };
            entry.dwSize = std::mem::size_of::<ModuleEntry32W>() as u32;
            let mut ok = unsafe { mod_first(snap, &mut entry).as_bool() };
            while ok {
                let name = wide_to_string(&entry.szModule);
                let path = wide_to_string(&entry.szExePath);
                modules.push(json!({
                    "name": name,
                    "path": path,
                    "baseAddress": format!("0x{:x}", entry.modBaseAddr as usize),
                    "size": entry.modBaseSize,
                }));
                if modules.len() >= 2048 {
                    break;
                }
                ok = unsafe { mod_next(snap, &mut entry).as_bool() };
            }
            unsafe {
                let _ = CloseHandle(snap);
            }
            json!({
                "processId": pid,
                "status": "ok",
                "modules": modules,
            })
        })
        .collect()
}

fn read_windows_build_info() -> Result<Value, String> {
    let key = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .map_err(|e| e.to_string())?;
    let build = key.get_string("CurrentBuildNumber").ok();
    let revision = key.get_u32("UBR").ok();
    let display_version = key.get_string("DisplayVersion").ok();
    Ok(json!({
        "build": build,
        "revision": revision,
        "displayVersion": display_version,
    }))
}

fn extract_xml_attr<'a>(xml: &'a str, tag: &str, attr: &str) -> Option<&'a str> {
    let tag_pos = xml.find(tag)?;
    let rest = &xml[tag_pos..];
    let tag_end = rest.find('>')?;
    let header = &rest[..tag_end];
    let needle = format!("{attr}='");
    if let Some(start) = header.find(&needle) {
        let after = &header[start + needle.len()..];
        return after.split('\'').next();
    }
    let needle_dq = format!("{attr}=\"");
    let start = header.find(&needle_dq)?;
    let after = &header[start + needle_dq.len()..];
    after.split('"').next()
}

fn parse_event_data_fields(xml: &str) -> Vec<(String, String)> {
    let mut fields = Vec::new();
    let mut rest = xml;
    while let Some(idx) = rest.find("<Data") {
        let after_tag = &rest[idx..];
        let Some(gt) = after_tag.find('>') else {
            break;
        };
        let header = &after_tag[..gt];
        let name = extract_xml_attr(header, "<Data", "Name")
            .unwrap_or("")
            .to_string();
        let body_start = &after_tag[gt + 1..];
        if let Some(end_tag) = body_start.find("</Data>") {
            let val = body_start[..end_tag].trim().to_string();
            if !name.is_empty() {
                fields.push((name, val));
            }
            rest = &body_start[end_tag + 7..];
        } else {
            rest = body_start;
        }
    }
    fields
}

/// Collects Windows Application Error (Event ID 1000) records and OS build info
/// matching Electron's `windows/application-errors.json` evidence contract.
pub fn collect_windows_crash_evidence(since_rfc3339: &str, pids: &[u32]) -> Value {
    let query = format!(
        "*[System[Provider[@Name='Application Error'] and (EventID=1000) and TimeCreated[@SystemTime>='{since_rfc3339}']]]"
    );
    let mut status = "ok".to_string();
    let mut error_msg: Option<String> = None;
    let mut events = Vec::new();

    match Command::new("wevtutil.exe")
        .args(["qe", "Application", &format!("/q:{query}"), "/f:xml", "/c:20", "/rd:true"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(out) => {
            if out.status.success() {
                let xml = String::from_utf8_lossy(&out.stdout);
                if xml.trim().is_empty() {
                    status = "no-events".into();
                } else {
                    for chunk in xml.split("<Event ").skip(1) {
                        let full = format!("<Event {chunk}");
                        let ts = extract_xml_attr(&full, "<TimeCreated", "SystemTime")
                            .unwrap_or("")
                            .to_string();
                        let fields = parse_event_data_fields(&full);
                        let field = |k: &str| {
                            fields
                                .iter()
                                .find(|(name, _)| name == k)
                                .map(|(_, v)| v.clone())
                                .unwrap_or_default()
                        };
                        let app_name = field("AppName");
                        let pid_hex = field("ProcessId");
                        let target_pid = u32::from_str_radix(
                            pid_hex.trim_start_matches("0x").trim_start_matches("0X"),
                            16,
                        )
                        .unwrap_or(0);
                        let app_lower = app_name.to_ascii_lowercase();
                        if app_lower.contains("twilight")
                            || (target_pid > 0 && pids.contains(&target_pid))
                        {
                            events.push(json!({
                                "timestamp": ts,
                                "processId": target_pid,
                                "application": app_name,
                                "applicationVersion": field("AppVersion"),
                                "applicationPath": field("AppPath"),
                                "module": field("ModuleName"),
                                "modulePath": field("ModulePath"),
                                "moduleVersion": field("ModuleVersion"),
                                "exceptionCode": field("ExceptionCode"),
                                "faultingOffset": field("FaultingOffset"),
                            }));
                        }
                    }
                    if events.is_empty() {
                        status = "no-events".into();
                    }
                }
            } else {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                status = "failed".into();
                error_msg = Some(if stderr.is_empty() {
                    format!("wevtutil exited with {}", out.status)
                } else {
                    stderr
                });
            }
        }
        Err(e) => {
            status = "failed".into();
            error_msg = Some(e.to_string());
        }
    }

    let mut out = json!({
        "status": status,
        "events": events,
    });
    if let Some(err) = error_msg {
        out["error"] = json!(err);
    }
    match read_windows_build_info() {
        Ok(win) => out["windows"] = win,
        Err(err) => out["windowsError"] = json!(err),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configure_debug_env_sets_and_clears_variables() {
        let temp = tempfile::tempdir().expect("tempdir");
        let _ = configure_debug_env(Some("sess-123"), Some(temp.path()), true);
        assert_eq!(
            std::env::var("TWILIGHT_DEBUG_SESSION_ID").ok().as_deref(),
            Some("sess-123")
        );
        assert_eq!(
            std::env::var("TWILIGHT_DEBUG_CRASHES").ok().as_deref(),
            Some("1")
        );
        assert_eq!(
            std::env::var("TWILIGHT_DEBUG_DIRECTORY").ok().as_deref(),
            Some(temp.path().to_string_lossy().as_ref())
        );

        let _ = configure_debug_env(None, None, false);
        assert!(std::env::var_os("TWILIGHT_DEBUG_SESSION_ID").is_none());
        assert!(std::env::var_os("TWILIGHT_DEBUG_CRASHES").is_none());
        assert!(std::env::var_os("TWILIGHT_DEBUG_DIRECTORY").is_none());
        assert!(std::env::var_os("TWILIGHT_DEBUG_CRASH_HELPER").is_none());
    }

    #[test]
    fn install_capture_writes_attach_and_panic_receipts_and_reads_dump_caps() {
        let temp = tempfile::tempdir().expect("tempdir");
        let session_dir = temp.path().join("session-a");
        let status = install_in_process_capture("session-a", &session_dir);
        assert_eq!(status.main_state, "active");

        let attach_file = session_dir
            .join("crashes")
            .join(format!("attach-{}.json", std::process::id()));
        assert!(attach_file.is_file());
        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(&attach_file).unwrap()).unwrap();
        assert_eq!(parsed["status"], "attached");

        record_panic_message_for_test("synthetic-panic-test");
        let panic_count = fs::read_dir(session_dir.join("crashes"))
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("panic-")
            })
            .count();
        assert_eq!(panic_count, 1);

        // Create 3 dummy dumps + 1 failed attach receipt to verify summary aggregation.
        fs::write(session_dir.join("crashes/crash-1.dmp"), vec![1u8; 64]).unwrap();
        fs::write(session_dir.join("crashes/crash-2.dmp"), vec![2u8; 64]).unwrap();
        fs::write(session_dir.join("crashes/crash-3.dmp"), vec![3u8; 64]).unwrap();
        assert_eq!(count_existing_dumps(&session_dir.join("crashes")), MAX_SESSION_DUMPS);

        fs::write(
            session_dir.join("crashes/attach-99999.json"),
            r#"{"status":"failed","processId":99999,"stage":"launch","errorCode":5}"#,
        )
        .unwrap();

        let summary = collect_crash_status(&session_dir);
        assert_eq!(summary.dumps, 3);
        assert_eq!(summary.dump_bytes, 192);
        assert_eq!(summary.collectors.len(), 2);
        assert!(summary.warnings.iter().any(|w| w.contains("99999")));

        // Capacity-reached sentinel prevents further panic receipts.
        fs::write(session_dir.join("capacity-reached"), b"").unwrap();
        record_panic_message_for_test("blocked-after-capacity");
        let panic_count_after = fs::read_dir(session_dir.join("crashes"))
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("panic-")
            })
            .count();
        assert_eq!(panic_count_after, 1);

        clear_in_process_capture();
    }

    #[test]
    fn collect_windows_modules_returns_current_process_modules() {
        let records = collect_windows_modules(&[std::process::id()]);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["status"], "ok");
        assert!(
            records[0]["modules"]
                .as_array()
                .is_some_and(|arr| !arr.is_empty())
        );
    }
}
