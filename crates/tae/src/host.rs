//! Out-of-process audio host launcher, Windows named pipes / Unix socket pair,
//! Win32 Job Object lifecycle management, reverse-RPC `InputProvider` bridge,
//! 2-tier RPC watchdog, and automatic crash recovery/rehydration supervisor.

use crate::error::{TaeError, TaeResult};
use crate::ffi::{EngineEvent, EngineEventKind, EventHub, InputProviderSlot, SeekableInputStream};
use crate::host_protocol::{
    ChildToParent, FRAME_TAG_INPUT_READ_RESPONSE, FRAME_TAG_JSON, HostErrorPayload, HostMethod,
    HostValue, InputRpcOp, InputRpcResult, MAX_CONTROL_FRAME_BYTES, MAX_LARGE_FRAME_BYTES,
    ParentToChild, encode_input_read_response, read_tagged_frame,
    write_tagged_frame,
};
use crate::types::{
    AudioProcessingSettings, DspGraphConfig, OutputBackend, OutputConfig,
};
use crossbeam_channel::Sender;
use parking_lot::{Condvar, Mutex, RwLock};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::env;
#[cfg(windows)]
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const FAST_RPC_TIMEOUT: Duration = Duration::from_millis(1_500);
pub const SLOW_RPC_TIMEOUT: Duration = Duration::from_millis(20_000);
/// Budget for calls that may open the output device. Some USB DACs take 20–30 s per WASAPI
/// stream open; killing the host at 20 s also loses the transport the caller tries to restore,
/// so let the engine report the device failure itself.
pub const OUTPUT_OPEN_RPC_TIMEOUT: Duration = Duration::from_millis(60_000);
pub const STARTUP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const STABILITY_WINDOW_MS: u128 = 60_000;
pub const BASE_RESTART_BACKOFF_MS: u64 = 500;
pub const MAX_RESTART_BACKOFF_MS: u64 = 30_000;
pub const MAX_SHORT_LIVED_FAILURES: u32 = 3;

#[cfg(windows)]
static PIPE_SEQ: AtomicU64 = AtomicU64::new(1);
static IS_HOST_PROCESS: AtomicBool = AtomicBool::new(false);

static SHADOW_DIAGNOSTIC_CONTEXT: RwLock<Option<Value>> = RwLock::new(None);
static SHADOW_DEBUG_CAPTURE: RwLock<Option<(String, String)>> = RwLock::new(None);
static ISOLATED_ANALYSIS_COUNTS: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());
static LIVE_SUPERVISORS: Mutex<Vec<Weak<EngineSupervisor>>> = Mutex::new(Vec::new());
static SHARED_SEGMENT_WORKER: Mutex<Option<AnalysisWorkerClient>> = Mutex::new(None);

/// Marks the current process as `twilight-audio-host.exe` so static FFI helpers execute in-process.
pub fn mark_host_process() {
    IS_HOST_PROCESS.store(true, Ordering::Release);
}

#[must_use]
pub fn is_host_process() -> bool {
    IS_HOST_PROCESS.load(Ordering::Acquire)
}

pub fn record_analysis_deltas(deltas: &BTreeMap<String, u64>) {
    if deltas.is_empty() {
        return;
    }
    let mut counts = ISOLATED_ANALYSIS_COUNTS.lock();
    for (k, v) in deltas {
        if *v > 0 {
            *counts.entry(k.clone()).or_insert(0) += *v;
        }
    }
}

#[must_use]
pub fn accumulated_analysis_count(kind: &str) -> u64 {
    ISOLATED_ANALYSIS_COUNTS
        .lock()
        .get(kind)
        .copied()
        .unwrap_or(0)
}

fn validate_host_method_frame_size(method: &HostMethod) -> TaeResult<()> {
    let probe = ParentToChild::Request {
        id: u64::MAX,
        method: method.clone(),
    };
    let bytes = serde_json::to_vec(&probe)?;
    let total_len = bytes.len().saturating_add(1);
    let limit = method.max_request_frame_bytes();
    if total_len > limit {
        return Err(TaeError::EngineOperation(format!(
            "IPC payload size {total_len} exceeds limit {limit}"
        )));
    }
    Ok(())
}

pub fn set_global_diagnostic_context(context: &Value) -> TaeResult<()> {
    validate_host_method_frame_size(&HostMethod::SetDiagnosticContext {
        context: context.clone(),
    })?;
    *SHADOW_DIAGNOSTIC_CONTEXT.write() = Some(context.clone());
    let supervisors: Vec<Arc<EngineSupervisor>> = {
        let mut list = LIVE_SUPERVISORS.lock();
        list.retain(|w| w.strong_count() > 0);
        list.iter().filter_map(Weak::upgrade).collect()
    };
    let mut first_err: Option<TaeError> = None;
    for sup in supervisors {
        if sup.disposed.load(Ordering::Acquire) {
            continue;
        }
        if let Err(err) = sup.call(HostMethod::SetDiagnosticContext {
            context: context.clone(),
        }) {
            if first_err.is_none() {
                first_err = Some(err);
            }
        }
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(())
}

pub fn set_global_debug_capture(session_id: &str, directory: &str) -> TaeResult<()> {
    validate_host_method_frame_size(&HostMethod::SetDebugCapture {
        session_id: session_id.to_string(),
        directory: directory.to_string(),
    })?;
    *SHADOW_DEBUG_CAPTURE.write() = Some((session_id.to_string(), directory.to_string()));
    let supervisors: Vec<Arc<EngineSupervisor>> = {
        let mut list = LIVE_SUPERVISORS.lock();
        list.retain(|w| w.strong_count() > 0);
        list.iter().filter_map(Weak::upgrade).collect()
    };
    let mut first_err: Option<TaeError> = None;
    for sup in supervisors {
        if sup.disposed.load(Ordering::Acquire) {
            continue;
        }
        if let Err(err) = sup.call(HostMethod::SetDebugCapture {
            session_id: session_id.to_string(),
            directory: directory.to_string(),
        }) {
            if first_err.is_none() {
                first_err = Some(err);
            }
        }
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(())
}

/// Resolves `twilight-audio-host.exe` via `TAE_AUDIO_HOST_EXE` -> `exe.parent()` ->
/// `exe.parent().parent()` -> `TAE_HOST_EXE_BUILT`.
#[must_use]
pub fn locate_audio_host_exe() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "twilight-audio-host.exe"
    } else {
        "twilight-audio-host"
    };
    if let Some(override_path) = env::var_os("TAE_AUDIO_HOST_EXE") {
        let candidate = PathBuf::from(override_path);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return Some(sibling);
            }
            if let Some(parent_dir) = dir.parent() {
                let parent_sibling = parent_dir.join(exe_name);
                if parent_sibling.is_file() {
                    return Some(parent_sibling);
                }
            }
        }
    }
    if let Some(built) = option_env!("TAE_HOST_EXE_BUILT") {
        let candidate = PathBuf::from(built);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(windows)]
fn find_audio_engine_resource_dir(host_exe: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = host_exe.parent() {
        candidates.push(dir.to_path_buf());
        candidates.push(dir.join("resources").join("audio-engine"));
    }
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.join("resources").join("audio-engine"));
        candidates.push(cwd.join("..").join("resources").join("audio-engine"));
        candidates.push(
            cwd.join("..")
                .join("..")
                .join("resources")
                .join("audio-engine"),
        );
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    candidates.push(
        manifest_dir
            .join("..")
            .join("..")
            .join("resources")
            .join("audio-engine"),
    );

    candidates
        .into_iter()
        .find(|dir| dir.join("twilight-audio-engine.dll").is_file())
}

// ============================================================================
// Win32 Named Pipe, Job Object & Process Helpers (raw FFI, zero Cargo.lock edits)
// ============================================================================

#[cfg(windows)]
mod win32 {
    use std::ffi::{OsStr, c_void};
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, RawHandle};
    use std::ptr;

    pub type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;

    const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
    const PIPE_ACCESS_OUTBOUND: u32 = 0x0000_0002;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const ERROR_PIPE_CONNECTED: u32 = 535;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;

    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const INFINITE: u32 = 0xFFFF_FFFF;

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[cfg(target_arch = "x86_64")]
    const _: () = {
        assert!(std::mem::size_of::<JobObjectExtendedLimitInformation>() == 144);
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            lp_name: *const u16,
            dw_open_mode: u32,
            dw_pipe_mode: u32,
            n_max_instances: u32,
            n_out_buffer_size: u32,
            n_in_buffer_size: u32,
            n_default_time_out: u32,
            lp_security_attributes: *const c_void,
        ) -> Handle;
        fn ConnectNamedPipe(h_named_pipe: Handle, lp_overlapped: *mut c_void) -> i32;
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: Handle,
        ) -> Handle;
        fn CreateJobObjectW(lp_job_attributes: *const c_void, lp_name: *const u16) -> Handle;
        fn SetInformationJobObject(
            h_job: Handle,
            job_object_information_class: i32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: Handle, h_process: Handle) -> i32;
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> Handle;
        fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: Handle) -> i32;
    }

    fn wide_nul(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub struct RawPipeHandle(pub Handle);
    unsafe impl Send for RawPipeHandle {}

    pub fn create_named_pipe(name: &str, outbound: bool) -> io::Result<RawPipeHandle> {
        let wname = wide_nul(name);
        let open_mode = if outbound {
            PIPE_ACCESS_OUTBOUND
        } else {
            PIPE_ACCESS_INBOUND
        };
        let handle = unsafe {
            CreateNamedPipeW(
                wname.as_ptr(),
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                1,
                64 * 1024,
                64 * 1024,
                5_000,
                ptr::null(),
            )
        };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(RawPipeHandle(handle))
    }

    pub fn connect_pipe(raw: RawPipeHandle) -> io::Result<File> {
        let ok = unsafe { ConnectNamedPipe(raw.0, ptr::null_mut()) };
        if ok == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) {
                unsafe {
                    CloseHandle(raw.0);
                }
                return Err(err);
            }
        }
        // SAFETY: `raw.0` is an exclusively owned valid pipe handle.
        Ok(unsafe { File::from_raw_handle(raw.0 as RawHandle) })
    }

    pub fn poke_pipe_to_unblock(name: &str, for_outbound_server: bool) {
        let wname = wide_nul(name);
        let access = if for_outbound_server {
            GENERIC_READ
        } else {
            GENERIC_WRITE
        };
        let h = unsafe {
            CreateFileW(
                wname.as_ptr(),
                access,
                0,
                ptr::null(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            )
        };
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(h);
            }
        }
    }

    pub struct KillOnCloseJob(Handle);
    unsafe impl Send for KillOnCloseJob {}
    unsafe impl Sync for KillOnCloseJob {}

    impl KillOnCloseJob {
        pub fn create() -> io::Result<Self> {
            let h = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if h.is_null() || h == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = unsafe {
                SetInformationJobObject(
                    h,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&raw const info).cast::<c_void>(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                )
            };
            if ok == 0 {
                let err = io::Error::last_os_error();
                unsafe {
                    CloseHandle(h);
                }
                return Err(err);
            }
            Ok(Self(h))
        }

        pub fn assign_process(&self, process_handle: RawHandle) -> io::Result<()> {
            let ok = unsafe { AssignProcessToJobObject(self.0, process_handle as Handle) };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    impl Drop for KillOnCloseJob {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    pub fn spawn_parent_exit_watchdog(parent_pid: u32, on_parent_exit: impl FnOnce() + Send + 'static) {
        let h = unsafe { OpenProcess(SYNCHRONIZE, 0, parent_pid) };
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            return;
        }
        let raw_addr = h as usize;
        let _ = std::thread::Builder::new()
            .name("tae-parent-watchdog".into())
            .spawn(move || {
                let handle = raw_addr as Handle;
                let _ = unsafe { WaitForSingleObject(handle, INFINITE) };
                unsafe {
                    CloseHandle(handle);
                }
                on_parent_exit();
            });
    }
}

#[cfg(windows)]
pub fn spawn_parent_watchdog(parent_pid: u32, on_parent_exit: impl FnOnce() + Send + 'static) {
    win32::spawn_parent_exit_watchdog(parent_pid, on_parent_exit);
}

#[cfg(unix)]
pub fn spawn_parent_watchdog(parent_pid: u32, on_parent_exit: impl FnOnce() + Send + 'static) {
    unsafe extern "C" { fn getppid() -> i32; }
    thread::spawn(move || {
        // SAFETY: getppid has no arguments or preconditions. A reparented host
        // must exit even if a driver has blocked the ordinary EOF shutdown path.
        while unsafe { getppid() } as u32 == parent_pid {
            thread::sleep(Duration::from_secs(1));
        }
        on_parent_exit();
    });
}

#[cfg(windows)]
pub fn connect_client_pipes(p2c_name: &str, c2p_name: &str) -> io::Result<(File, File)> {
    let reader = OpenOptions::new().read(true).open(p2c_name)?;
    let writer = OpenOptions::new().write(true).open(c2p_name)?;
    Ok((reader, writer))
}

#[cfg(unix)]
pub fn connect_client_pipes(p2c_name: &str, c2p_name: &str) -> io::Result<(File, File)> {
    if (p2c_name, c2p_name) == ("socketpair", "socketpair") {
        use std::os::fd::AsFd;
        let socket = File::from(io::stdin().as_fd().try_clone_to_owned()?);
        return Ok((socket.try_clone()?, socket));
    }
    let reader = OpenOptions::new().read(true).open(p2c_name)?;
    let writer = OpenOptions::new().write(true).open(c2p_name)?;
    Ok((reader, writer))
}

// ============================================================================
// Low-level HostProcess Transport & Reverse-RPC Handling
// ============================================================================

struct OpenStreamMap {
    next_id: AtomicU64,
    streams: Mutex<HashMap<u64, Arc<dyn SeekableInputStream>>>,
}

impl OpenStreamMap {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            streams: Mutex::new(HashMap::new()),
        }
    }

    fn insert(&self, stream: Box<dyn SeekableInputStream>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let arc: Arc<dyn SeekableInputStream> = Arc::from(stream);
        self.streams.lock().insert(id, arc);
        id
    }

    fn get(&self, id: u64) -> Option<Arc<dyn SeekableInputStream>> {
        self.streams.lock().get(&id).cloned()
    }

    fn remove(&self, id: u64) {
        self.streams.lock().remove(&id);
    }

    fn clear(&self) {
        self.streams.lock().clear();
    }
}

fn slow_rpc_timeout_for(method: &HostMethod) -> Duration {
    match method {
        HostMethod::WaitDspRevision { timeout_ms, .. } => {
            SLOW_RPC_TIMEOUT.max(Duration::from_millis(timeout_ms.saturating_add(2_000)))
        }
        m if m.may_open_output() => OUTPUT_OPEN_RPC_TIMEOUT,
        _ => SLOW_RPC_TIMEOUT,
    }
}

fn fast_rpc_ceiling(default_ceiling: Instant, slow_deadlines: &[(u64, Instant)]) -> Instant {
    slow_deadlines
        .iter()
        .map(|(_, dl)| *dl)
        .max()
        .map_or(default_ceiling, |slow_dl| default_ceiling.max(slow_dl))
}

enum OutboundPacket {
    PreEncodedJson { bytes: Vec<u8>, limit: usize },
    Message(ParentToChild),
    BinaryInputRead { id: u64, code: i32, bytes: Vec<u8> },
}

enum PendingReply {
    Rpc(Sender<TaeResult<HostValue>>),
    Ready(Sender<Result<(u32, String), String>>),
}

struct HostTransport {
    pid: u32,
    tx: Mutex<Option<Sender<OutboundPacket>>>,
    pending: Mutex<HashMap<u64, PendingReply>>,
    next_req_id: AtomicU64,
    slow_in_flight: AtomicUsize,
    slow_deadlines: Mutex<Vec<(u64, Instant)>>,
    last_rx_seq: AtomicU64,
    dead: AtomicBool,
    crash_notified: AtomicBool,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    child: Mutex<Option<Child>>,
    #[cfg(windows)]
    _job: Option<win32::KillOnCloseJob>,
    writer_thread: Mutex<Option<JoinHandle<()>>>,
    reader_thread: Mutex<Option<JoinHandle<()>>>,
}

impl HostTransport {
    fn spawn(
        mode: &str,
        event_hub: Option<Arc<EventHub>>,
        input_slot: Option<Arc<InputProviderSlot>>,
        on_crash: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> TaeResult<Arc<Self>> {
        let host_exe = locate_audio_host_exe().ok_or_else(|| TaeError::ProcessFailed {
            binary: "twilight-audio-host.exe".into(),
            status: None,
            stderr: "twilight-audio-host.exe not found next to executable or TAE_AUDIO_HOST_EXE"
                .into(),
        })?;

        #[cfg(windows)]
        let seq = PIPE_SEQ.fetch_add(1, Ordering::Relaxed);
        #[cfg(windows)]
        let p2c_name = format!(r"\\.\pipe\twilight-audio-host-{}-{seq}-p2c", std::process::id());
        #[cfg(windows)]
        let c2p_name = format!(r"\\.\pipe\twilight-audio-host-{}-{seq}-c2p", std::process::id());

        #[cfg(windows)]
        let p2c_server = win32::create_named_pipe(&p2c_name, true)?;
        #[cfg(windows)]
        let c2p_server = win32::create_named_pipe(&c2p_name, false)?;

        #[cfg(windows)]
        let job = win32::KillOnCloseJob::create().ok();

        let mut cmd = Command::new(&host_exe);
        #[cfg(windows)]
        cmd.arg("--p2c").arg(&p2c_name).arg("--c2p").arg(&c2p_name).stdin(Stdio::null());
        #[cfg(unix)]
        let (p2c_file, c2p_file) = {
            use std::os::{fd::OwnedFd, unix::net::UnixStream};
            let (parent, child) = UnixStream::pair()?;
            // Keep stdout and stderr separate from binary frames, including native plugin logs.
            cmd.args(["--p2c", "socketpair", "--c2p", "socketpair"])
                .stdin(Stdio::from(OwnedFd::from(child)));
            (parent.try_clone()?, parent)
        };
        cmd.arg("--mode").arg(mode)
            .arg("--parent-pid")
            .arg(std::process::id().to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        #[cfg(windows)]
        if let Some(res_dir) = find_audio_engine_resource_dir(&host_exe) {
            let mut new_path = OsString::from(res_dir.as_os_str());
            if let Some(existing) = env::var_os("PATH") {
                new_path.push(";");
                new_path.push(existing);
            }
            cmd.env("PATH", new_path);
        }

        let mut child = cmd.spawn().map_err(|e| TaeError::ProcessFailed {
            binary: host_exe.display().to_string(),
            status: None,
            stderr: e.to_string(),
        })?;
        drop(cmd); // Close the parent's copy of the child socket before waiting for Ready.
        let pid = child.id();

        #[cfg(windows)]
        if let Some(j) = &job {
            use std::os::windows::io::AsRawHandle;
            if let Err(err) = j.assign_process(child.as_raw_handle()) {
                tracing::debug!(pid, error = %err, "failed to assign twilight-audio-host to job object; relying on parent-pid watchdog");
            }
        }

        let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(64)));
        if let Some(stdout) = child.stdout.take() {
            let _ = thread::Builder::new()
                .name(format!("tae-host-stdout-{pid}"))
                .spawn(move || {
                    let reader = BufReader::new(stdout);
                    for line in reader.lines().map_while(Result::ok) {
                        tracing::debug!(pid, stream = "stdout", "{line}");
                    }
                });
        }
        if let Some(stderr) = child.stderr.take() {
            let tail = Arc::clone(&stderr_tail);
            let _ = thread::Builder::new()
                .name(format!("tae-host-stderr-{pid}"))
                .spawn(move || {
                    let reader = BufReader::new(stderr);
                    for line in reader.lines().map_while(Result::ok) {
                        tracing::debug!(pid, stream = "stderr", "{line}");
                        let mut q = tail.lock();
                        if q.len() >= 64 {
                            q.pop_front();
                        }
                        q.push_back(line);
                    }
                });
        }

        #[cfg(windows)]
        let (p2c_file, c2p_file) = {
            let (conn_tx, conn_rx) = crossbeam_channel::bounded::<io::Result<(File, File)>>(1);
            let conn_thread = thread::Builder::new()
                .name(format!("tae-pipe-accept-{pid}"))
                .spawn(move || {
                    let res = (|| -> io::Result<(File, File)> {
                        let w = win32::connect_pipe(p2c_server)?;
                        let r = win32::connect_pipe(c2p_server)?;
                        Ok((w, r))
                    })();
                    let _ = conn_tx.send(res);
                })
                .map_err(TaeError::Io)?;

            let deadline = Instant::now() + STARTUP_CONNECT_TIMEOUT;
            loop {
                match conn_rx.recv_timeout(Duration::from_millis(15)) {
                    Ok(Ok(pair)) => {
                        let _ = conn_thread.join();
                        break pair;
                    }
                    Ok(Err(err)) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = conn_thread.join();
                        return Err(TaeError::ProcessFailed {
                            binary: host_exe.display().to_string(),
                            status: None,
                            stderr: format!("named pipe accept failed: {err}"),
                        });
                    }
                    Err(_) => {
                        if let Ok(Some(status)) = child.try_wait() {
                            win32::poke_pipe_to_unblock(&p2c_name, true);
                            win32::poke_pipe_to_unblock(&c2p_name, false);
                            let _ = conn_thread.join();
                            let tail = join_stderr(&stderr_tail);
                            return Err(TaeError::ProcessFailed {
                                binary: host_exe.display().to_string(),
                                status: status.code(),
                                stderr: if tail.is_empty() {
                                    "child exited before connecting IPC pipes".into()
                                } else {
                                    tail
                                },
                            });
                        }
                        if Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            win32::poke_pipe_to_unblock(&p2c_name, true);
                            win32::poke_pipe_to_unblock(&c2p_name, false);
                            let _ = conn_thread.join();
                            return Err(TaeError::ProcessFailed {
                                binary: host_exe.display().to_string(),
                                status: None,
                                stderr: "timed out waiting for twilight-audio-host pipe connection"
                                    .into(),
                            });
                        }
                    }
                }
            }
        };

        let (tx, rx) = crossbeam_channel::unbounded::<OutboundPacket>();
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Result<(u32, String), String>>(1);
        let mut initial_pending = HashMap::new();
        initial_pending.insert(0, PendingReply::Ready(ready_tx));

        let open_streams = Arc::new(OpenStreamMap::new());
        let transport = Arc::new(Self {
            pid,
            tx: Mutex::new(Some(tx)),
            pending: Mutex::new(initial_pending),
            next_req_id: AtomicU64::new(1),
            slow_in_flight: AtomicUsize::new(0),
            slow_deadlines: Mutex::new(Vec::new()),
            last_rx_seq: AtomicU64::new(0),
            dead: AtomicBool::new(false),
            crash_notified: AtomicBool::new(false),
            stderr_tail,
            child: Mutex::new(Some(child)),
            #[cfg(windows)]
            _job: job,
            writer_thread: Mutex::new(None),
            reader_thread: Mutex::new(None),
        });

        let w_handle = {
            let mut pipe_w = p2c_file;
            let weak = Arc::downgrade(&transport);
            thread::Builder::new()
                .name(format!("tae-host-writer-{pid}"))
                .spawn(move || {
                    while let Ok(pkt) = rx.recv() {
                        let write_res = match pkt {
                            OutboundPacket::PreEncodedJson { bytes, limit } => {
                                write_tagged_frame(&mut pipe_w, FRAME_TAG_JSON, &bytes, limit)
                            }
                            OutboundPacket::Message(msg) => match serde_json::to_vec(&msg) {
                                Ok(bytes) => {
                                    let limit = match &msg {
                                        ParentToChild::Request { method, .. } => {
                                            method.max_request_frame_bytes()
                                        }
                                        _ => MAX_CONTROL_FRAME_BYTES,
                                    };
                                    write_tagged_frame(&mut pipe_w, FRAME_TAG_JSON, &bytes, limit)
                                }
                                Err(e) => Err(io::Error::new(io::ErrorKind::InvalidData, e)),
                            },
                            OutboundPacket::BinaryInputRead { id, code, bytes } => {
                                let framed = encode_input_read_response(id, code, &bytes);
                                write_tagged_frame(
                                    &mut pipe_w,
                                    FRAME_TAG_INPUT_READ_RESPONSE,
                                    &framed,
                                    MAX_LARGE_FRAME_BYTES,
                                )
                            }
                        };
                        if let Err(err) = write_res {
                            if err.kind() == io::ErrorKind::InvalidInput
                                || err.kind() == io::ErrorKind::InvalidData
                            {
                                // Pre-write validation error: no bytes were written to `pipe_w`,
                                // so keep the live transport healthy.
                                tracing::warn!(
                                    error = %err,
                                    "dropped oversized or unserializable outbound IPC packet before pipe write"
                                );
                                continue;
                            }
                            if let Some(t) = weak.upgrade() {
                                t.mark_dead_and_fail_waiters(&format!("pipe write error: {err}"));
                            }
                            break;
                        }
                    }
                })
                .map_err(TaeError::Io)?
        };
        *transport.writer_thread.lock() = Some(w_handle);

        let r_handle = {
            let mut pipe_r = c2p_file;
            let t_clone = Arc::clone(&transport);
            let streams = Arc::clone(&open_streams);
            thread::Builder::new()
                .name(format!("tae-host-reader-{pid}"))
                .spawn(move || {
                    let (input_tx, input_rx) =
                        crossbeam_channel::unbounded::<(u64, InputRpcOp)>();
                    let input_workers: Vec<JoinHandle<()>> = if let (Some(slot), Some(tx_out)) =
                        (input_slot, t_clone.tx.lock().clone())
                    {
                        let streams_ref = Arc::clone(&streams);
                        (0..2)
                            .filter_map(|idx| {
                                let rx_in = input_rx.clone();
                                let slot_in = Arc::clone(&slot);
                                let tx_in = tx_out.clone();
                                let st_in = Arc::clone(&streams_ref);
                                thread::Builder::new()
                                    .name(format!("tae-input-rpc-{pid}-{idx}"))
                                    .spawn(move || {
                                        while let Ok((req_id, op)) = rx_in.recv() {
                                            handle_input_rpc(req_id, op, &slot_in, &st_in, &tx_in);
                                        }
                                    })
                                    .ok()
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    drop(input_rx);

                    let disconnect_reason = loop {
                        match read_tagged_frame(&mut pipe_r, MAX_LARGE_FRAME_BYTES) {
                            Ok((FRAME_TAG_JSON, payload)) => {
                                let msg: ChildToParent = match serde_json::from_slice(&payload) {
                                    Ok(m) => m,
                                    Err(err) => {
                                        break format!("protocol decode error: {err}");
                                    }
                                };
                                t_clone.last_rx_seq.fetch_add(1, Ordering::AcqRel);
                                match msg {
                                    ChildToParent::Ready {
                                        pid: child_pid,
                                        engine_version,
                                    } => {
                                        if let Some(PendingReply::Ready(tx)) =
                                            t_clone.pending.lock().remove(&0)
                                        {
                                            let _ = tx.send(Ok((child_pid, engine_version)));
                                        }
                                    }
                                    ChildToParent::FatalStartup { error } => {
                                        if let Some(PendingReply::Ready(tx)) =
                                            t_clone.pending.lock().remove(&0)
                                        {
                                            let _ = tx.send(Err(error.clone()));
                                        }
                                        break format!("fatal startup: {error}");
                                    }
                                    ChildToParent::Response {
                                        id,
                                        result,
                                        analysis_deltas,
                                    } => {
                                        record_analysis_deltas(&analysis_deltas);
                                        let mapped =
                                            result.map_err(HostErrorPayload::into_tae_error);
                                        if let Some(PendingReply::Rpc(tx)) =
                                            t_clone.pending.lock().remove(&id)
                                        {
                                            let _ = tx.send(mapped);
                                        }
                                    }
                                    ChildToParent::Event { name, payload_json } => {
                                        if let Some(hub) = &event_hub {
                                            let kind = EngineEventKind::from_name(&name);
                                            hub.publish(&EngineEvent {
                                                name,
                                                payload_json,
                                                kind,
                                            });
                                        }
                                    }
                                    ChildToParent::InputRequest { id, op } => {
                                        if input_tx.send((id, op)).is_err() {
                                            let _ = t_clone.send_packet(OutboundPacket::Message(
                                                ParentToChild::InputResponse {
                                                    id,
                                                    result: InputRpcResult::Unit,
                                                },
                                            ));
                                        }
                                    }
                                }
                            }
                            Ok((FRAME_TAG_INPUT_READ_RESPONSE, _)) => {
                                break "unexpected binary InputReadResponse from child".to_string();
                            }
                            Ok((tag, _)) => {
                                break format!("unknown IPC frame tag {tag}");
                            }
                            Err(err) => {
                                break format!("pipe closed: {err}");
                            }
                        }
                    };

                    drop(input_tx);
                    for w in input_workers {
                        let _ = w.join();
                    }
                    streams.clear();

                    let exit_detail = t_clone.reap_exit_detail(&disconnect_reason);
                    t_clone.mark_dead_and_fail_waiters(&exit_detail);
                    if !t_clone.crash_notified.swap(true, Ordering::AcqRel) {
                        if let Some(cb) = &on_crash {
                            cb(exit_detail);
                        }
                    }
                })
                .map_err(TaeError::Io)?
        };
        *transport.reader_thread.lock() = Some(r_handle);

        // Wait for ChildToParent::Ready or FatalStartup
        match ready_rx.recv_timeout(STARTUP_CONNECT_TIMEOUT) {
            Ok(Ok((_child_pid, _version))) => Ok(transport),
            Ok(Err(err)) => {
                transport.shutdown_cleanly();
                Err(TaeError::EngineOperation(format!(
                    "twilight-audio-host fatal startup: {err}"
                )))
            }
            Err(_) => {
                let tail = join_stderr(&transport.stderr_tail);
                transport.shutdown_cleanly();
                Err(TaeError::ProcessFailed {
                    binary: host_exe.display().to_string(),
                    status: None,
                    stderr: if tail.is_empty() {
                        "twilight-audio-host timed out before sending Ready".into()
                    } else {
                        tail
                    },
                })
            }
        }
    }

    fn reap_exit_detail(&self, fallback: &str) -> String {
        let mut child_guard = self.child.lock();
        if let Some(child) = child_guard.as_mut() {
            for _ in 0..10 {
                if let Ok(Some(status)) = child.try_wait() {
                    let tail = join_stderr(&self.stderr_tail);
                    let code_str = status
                        .code()
                        .map_or_else(|| "terminated".into(), |c| format!("exit code {c}"));
                    return if tail.is_empty() {
                        format!("twilight-audio-host exited ({code_str}): {fallback}")
                    } else {
                        format!("twilight-audio-host exited ({code_str}): {tail}")
                    };
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        let tail = join_stderr(&self.stderr_tail);
        if tail.is_empty() {
            fallback.to_string()
        } else {
            format!("{fallback}; stderr: {tail}")
        }
    }

    fn mark_dead_and_fail_waiters(&self, reason: &str) {
        self.dead.store(true, Ordering::Release);
        let mut pending = self.pending.lock();
        for (_, waiter) in pending.drain() {
            match waiter {
                PendingReply::Rpc(tx) => {
                    let _ = tx.send(Err(TaeError::EngineOperation(reason.to_string())));
                }
                PendingReply::Ready(tx) => {
                    let _ = tx.send(Err(reason.to_string()));
                }
            }
        }
    }

    // Serialize registration with the disconnect drain. Otherwise a waiter can
    // slip in after the final drain and stall until the slow RPC timeout.
    fn register_rpc(&self, id: u64, waiter: PendingReply) -> bool {
        let mut pending = self.pending.lock();
        if self.dead.load(Ordering::Acquire) {
            return false;
        }
        pending.insert(id, waiter);
        true
    }

    fn is_alive(&self) -> bool {
        if self.dead.load(Ordering::Acquire) {
            return false;
        }
        let mut guard = self.child.lock();
        let Some(child) = guard.as_mut() else {
            return false;
        };
        matches!(child.try_wait(), Ok(None))
    }

    fn kill_unresponsive(&self, reason: &str) {
        self.mark_dead_and_fail_waiters(reason);
        if let Some(child) = self.child.lock().as_mut() {
            let _ = child.kill();
        }
    }

    fn send_packet(&self, pkt: OutboundPacket) -> bool {
        let tx_opt = self.tx.lock().clone();
        tx_opt.is_some_and(|tx| tx.send(pkt).is_ok())
    }

    fn max_slow_deadline(&self, default_ceiling: Instant) -> Instant {
        let guard = self.slow_deadlines.lock();
        fast_rpc_ceiling(default_ceiling, &guard)
    }

    fn send_fire_and_forget(&self, method: HostMethod) {
        if self.dead.load(Ordering::Acquire) {
            return;
        }
        let id = self.next_req_id.fetch_add(1, Ordering::AcqRel);
        let limit = method.max_request_frame_bytes();
        let Ok(encoded_bytes) = serde_json::to_vec(&ParentToChild::Request { id, method }) else {
            return;
        };
        if encoded_bytes.len().saturating_add(1) > limit {
            return;
        }
        let _ = self.send_packet(OutboundPacket::PreEncodedJson {
            bytes: encoded_bytes,
            limit,
        });
    }

    fn call(&self, method: HostMethod) -> TaeResult<HostValue> {
        if self.dead.load(Ordering::Acquire) {
            return Err(TaeError::NotInitialized);
        }
        let is_slow = method.is_slow();
        let slow_timeout = slow_rpc_timeout_for(&method);
        let limit = method.max_request_frame_bytes();
        let id = self.next_req_id.fetch_add(1, Ordering::AcqRel);
        let encoded_bytes = serde_json::to_vec(&ParentToChild::Request { id, method })?;
        let total_len = encoded_bytes.len().saturating_add(1);
        if total_len > limit {
            return Err(TaeError::EngineOperation(format!(
                "IPC payload size {total_len} exceeds limit {limit}"
            )));
        }

        struct SlowGuard<'a> {
            in_flight: &'a AtomicUsize,
            deadlines: &'a Mutex<Vec<(u64, Instant)>>,
            id: u64,
            active: bool,
        }
        impl Drop for SlowGuard<'_> {
            fn drop(&mut self) {
                if self.active {
                    self.in_flight.fetch_sub(1, Ordering::AcqRel);
                    self.deadlines.lock().retain(|(entry_id, _)| *entry_id != self.id);
                }
            }
        }
        if is_slow {
            self.slow_in_flight.fetch_add(1, Ordering::AcqRel);
            self.slow_deadlines
                .lock()
                .push((id, Instant::now() + slow_timeout));
        }
        let _guard = SlowGuard {
            in_flight: &self.slow_in_flight,
            deadlines: &self.slow_deadlines,
            id,
            active: is_slow,
        };

        let (tx, rx) = crossbeam_channel::bounded(1);
        if !self.register_rpc(id, PendingReply::Rpc(tx)) {
            return Err(TaeError::NotInitialized);
        }
        if !self.send_packet(OutboundPacket::PreEncodedJson {
            bytes: encoded_bytes,
            limit,
        }) {
            self.pending.lock().remove(&id);
            return Err(TaeError::NotInitialized);
        }

        if is_slow {
            match rx.recv_timeout(slow_timeout) {
                Ok(res) => res,
                Err(_) => {
                    self.pending.lock().remove(&id);
                    let msg = format!(
                        "audio host slow RPC timed out after {}ms",
                        slow_timeout.as_millis()
                    );
                    self.kill_unresponsive(&msg);
                    Err(TaeError::EngineOperation(msg))
                }
            }
        } else {
            let started = Instant::now();
            loop {
                match rx.recv_timeout(FAST_RPC_TIMEOUT) {
                    Ok(res) => return res,
                    Err(_) => {
                        if self.dead.load(Ordering::Acquire) {
                            self.pending.lock().remove(&id);
                            return Err(TaeError::NotInitialized);
                        }
                        let effective_ceiling =
                            self.max_slow_deadline(started + SLOW_RPC_TIMEOUT);
                        if Instant::now() >= effective_ceiling {
                            self.pending.lock().remove(&id);
                            let msg = "audio host RPC exceeded slow ceiling".to_string();
                            self.kill_unresponsive(&msg);
                            return Err(TaeError::EngineOperation(msg));
                        }
                        // Probe unresponsive host even when `slow_in_flight > 0`, since `Ping`
                        // never depends on slow worker threads or `ctx.engine`.
                        if !self.probe_ping() {
                            self.pending.lock().remove(&id);
                            let msg = "audio host unresponsive (Ping/Pong health probe timed out)"
                                .to_string();
                            self.kill_unresponsive(&msg);
                            return Err(TaeError::EngineOperation(msg));
                        }
                    }
                }
            }
        }
    }

    fn probe_ping(&self) -> bool {
        if self.dead.load(Ordering::Acquire) {
            return false;
        }
        let seq_before = self.last_rx_seq.load(Ordering::Acquire);
        let id = self.next_req_id.fetch_add(1, Ordering::AcqRel);
        let (tx, rx) = crossbeam_channel::bounded(1);
        if !self.register_rpc(id, PendingReply::Rpc(tx)) {
            return false;
        }
        if !self.send_packet(OutboundPacket::Message(ParentToChild::Request {
            id,
            method: HostMethod::Ping,
        })) {
            self.pending.lock().remove(&id);
            return false;
        }
        match rx.recv_timeout(FAST_RPC_TIMEOUT) {
            Ok(Ok(_)) => true,
            Ok(Err(_)) => false,
            Err(_) => {
                self.pending.lock().remove(&id);
                // Any valid response/activity from child clears the probe
                self.last_rx_seq.load(Ordering::Acquire) > seq_before
                    && !self.dead.load(Ordering::Acquire)
            }
        }
    }

    fn shutdown_cleanly(&self) {
        self.crash_notified.store(true, Ordering::Release);
        let _ = self.send_packet(OutboundPacket::Message(ParentToChild::Shutdown));
        if let Some(child) = self.child.lock().as_mut() {
            let deadline = Instant::now() + Duration::from_millis(400);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }
        self.mark_dead_and_fail_waiters("audio host shut down");
        if let Some(h) = self.reader_thread.lock().take() {
            if h.thread().id() != thread::current().id() {
                let _ = h.join();
            }
        }
        let _ = self.tx.lock().take();
        if let Some(h) = self.writer_thread.lock().take() {
            if h.thread().id() != thread::current().id() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for HostTransport {
    fn drop(&mut self) {
        self.crash_notified.store(true, Ordering::Release);
        let _ = self.send_packet(OutboundPacket::Message(ParentToChild::Shutdown));
        if let Some(mut child) = self.child.lock().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.mark_dead_and_fail_waiters("audio host shut down");
        if let Some(h) = self.reader_thread.lock().take() {
            if h.thread().id() != thread::current().id() {
                let _ = h.join();
            }
        }
        let _ = self.tx.lock().take();
        if let Some(h) = self.writer_thread.lock().take() {
            if h.thread().id() != thread::current().id() {
                let _ = h.join();
            }
        }
    }
}

fn handle_input_rpc(
    req_id: u64,
    op: InputRpcOp,
    slot: &InputProviderSlot,
    streams: &OpenStreamMap,
    tx: &Sender<OutboundPacket>,
) {
    match op {
        InputRpcOp::Open { source } => {
            let result = match slot.open(&source) {
                Some(stream) => {
                    let local_path = stream
                        .local_path()
                        .and_then(|p| p.to_str())
                        .map(str::to_string);
                    let stream_id = streams.insert(stream);
                    InputRpcResult::Opened {
                        stream_id: Some(stream_id),
                        local_path,
                    }
                }
                None => InputRpcResult::Opened {
                    stream_id: None,
                    local_path: None,
                },
            };
            let _ = tx.send(OutboundPacket::Message(ParentToChild::InputResponse {
                id: req_id,
                result,
            }));
        }
        InputRpcOp::Size { stream_id } => {
            let sz = streams.get(stream_id).map_or(-1, |s| s.size());
            let _ = tx.send(OutboundPacket::Message(ParentToChild::InputResponse {
                id: req_id,
                result: InputRpcResult::Size(sz),
            }));
        }
        InputRpcOp::ReadAt {
            stream_id,
            offset,
            count,
        } => {
            let max_chunk = count.min(MAX_LARGE_FRAME_BYTES.saturating_sub(64));
            let (code, bytes) = if let Some(stream) = streams.get(stream_id) {
                let mut buf = vec![0u8; max_chunk];
                let n = stream.read_at(offset, &mut buf);
                if n > 0 {
                    buf.truncate((n as usize).min(buf.len()));
                } else {
                    buf.clear();
                }
                (n, buf)
            } else {
                (-1, Vec::new())
            };
            let _ = tx.send(OutboundPacket::BinaryInputRead {
                id: req_id,
                code,
                bytes,
            });
        }
        InputRpcOp::Cancel { stream_id } => {
            if let Some(stream) = streams.get(stream_id) {
                stream.cancel();
            }
            let _ = tx.send(OutboundPacket::Message(ParentToChild::InputResponse {
                id: req_id,
                result: InputRpcResult::Unit,
            }));
        }
        InputRpcOp::Close { stream_id } => {
            streams.remove(stream_id);
            let _ = tx.send(OutboundPacket::Message(ParentToChild::InputResponse {
                id: req_id,
                result: InputRpcResult::Unit,
            }));
        }
    }
}

fn join_stderr(tail: &Mutex<VecDeque<String>>) -> String {
    tail.lock()
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join(" | ")
}

// ============================================================================
// EngineSupervisor (Stateful Out-of-Process `Engine` Proxy)
// ============================================================================

#[derive(Default)]
struct EngineShadowState {
    state_events: bool,
    visualization_demand: bool,
    input_provider_enabled: bool,
    output_backend: Option<OutputBackend>,
    output_device: Option<String>,
    output_config: Option<OutputConfig>,
    dsp_config: Option<AudioProcessingSettings>,
    dsp_graph: Option<DspGraphConfig>,
    last_applied_dsp: Option<(
        u64,
        AudioProcessingSettings,
        DspGraphConfig,
        String,
        Option<String>,
    )>,
    convolver_ir_path: Option<String>,
    automix_mode: Option<String>,
    play_mode: Option<String>,
    playback_rate: Option<f64>,
    volume: Option<f64>,
}

struct CrashControlState {
    short_lived_failures: u32,
    fatal_reason: Option<String>,
    recovering: bool,
    cancel_recovery_seq: u64,
    last_spawned_at: Instant,
}

pub(crate) struct EngineSupervisor {
    client: RwLock<Option<Arc<HostTransport>>>,
    generation: AtomicU64,
    unplanned_crash_count: AtomicU64,
    disposed: AtomicBool,
    intentional_stop: AtomicBool,
    event_hub: Arc<EventHub>,
    input_slot: Arc<InputProviderSlot>,
    shadow: Mutex<EngineShadowState>,
    crash_ctrl: Arc<(Mutex<CrashControlState>, Condvar)>,
}

impl EngineSupervisor {
    pub fn start(
        event_hub: Arc<EventHub>,
        input_slot: Arc<InputProviderSlot>,
    ) -> TaeResult<Arc<Self>> {
        let sup = Arc::new(Self {
            client: RwLock::new(None),
            generation: AtomicU64::new(1),
            unplanned_crash_count: AtomicU64::new(0),
            disposed: AtomicBool::new(false),
            intentional_stop: AtomicBool::new(false),
            event_hub,
            input_slot,
            shadow: Mutex::new(EngineShadowState {
                state_events: true,
                ..Default::default()
            }),
            crash_ctrl: Arc::new((
                Mutex::new(CrashControlState {
                    short_lived_failures: 0,
                    fatal_reason: None,
                    recovering: false,
                    cancel_recovery_seq: 0,
                    last_spawned_at: Instant::now(),
                }),
                Condvar::new(),
            )),
        });

        let client = sup.spawn_transport()?;
        sup.apply_global_shadows(&client);
        *sup.client.write() = Some(client);

        LIVE_SUPERVISORS.lock().push(Arc::downgrade(&sup));
        Ok(sup)
    }

    fn spawn_transport(self: &Arc<Self>) -> TaeResult<Arc<HostTransport>> {
        let weak = Arc::downgrade(self);
        let on_crash: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |reason| {
            if let Some(sup) = weak.upgrade() {
                sup.handle_unexpected_exit(reason);
            }
        });
        let transport = HostTransport::spawn(
            "engine",
            Some(Arc::clone(&self.event_hub)),
            Some(Arc::clone(&self.input_slot)),
            Some(on_crash),
        )?;
        self.crash_ctrl.0.lock().last_spawned_at = Instant::now();
        Ok(transport)
    }

    fn apply_global_shadows(&self, transport: &HostTransport) {
        if let Some(ctx) = SHADOW_DIAGNOSTIC_CONTEXT.read().clone() {
            let _ = transport.call(HostMethod::SetDiagnosticContext { context: ctx });
        }
        if let Some((sid, dir)) = SHADOW_DEBUG_CAPTURE.read().clone() {
            let _ = transport.call(HostMethod::SetDebugCapture {
                session_id: sid,
                directory: dir,
            });
        }
    }

    fn handle_unexpected_exit(self: &Arc<Self>, reason: String) {
        if self.disposed.load(Ordering::Acquire) || self.intentional_stop.load(Ordering::Acquire) {
            return;
        }
        let crashes = self.unplanned_crash_count.fetch_add(1, Ordering::AcqRel) + 1;
        let gen_now = self.generation.load(Ordering::Acquire);
        self.event_hub.publish(&EngineEvent {
            name: "host-crashed".into(),
            payload_json: json!({
                "reason": reason,
                "crashCount": crashes,
                "generation": gen_now,
            })
            .to_string(),
            kind: EngineEventKind::Error,
        });

        let (lock, cv) = &*self.crash_ctrl;
        let (backoff_ms, seq, fatal) = {
            let mut st = lock.lock();
            let lived_ms = st.last_spawned_at.elapsed().as_millis();
            if lived_ms >= STABILITY_WINDOW_MS {
                st.short_lived_failures = 1;
            } else {
                st.short_lived_failures = st.short_lived_failures.saturating_add(1);
            }
            if st.short_lived_failures >= MAX_SHORT_LIVED_FAILURES {
                st.fatal_reason = Some(format!(
                    "audio host crashed {} consecutive times: {reason}",
                    st.short_lived_failures
                ));
                st.recovering = false;
                (0, st.cancel_recovery_seq, true)
            } else {
                let shift = st.short_lived_failures.saturating_sub(1).min(10);
                let backoff = BASE_RESTART_BACKOFF_MS
                    .saturating_mul(1u64 << shift)
                    .min(MAX_RESTART_BACKOFF_MS);
                st.recovering = true;
                (backoff, st.cancel_recovery_seq, false)
            }
        };

        if fatal {
            *self.client.write() = None;
            let fatal_msg = self
                .crash_ctrl
                .0
                .lock()
                .fatal_reason
                .clone()
                .unwrap_or(reason);
            self.event_hub.publish(&EngineEvent {
                name: "host-fatal".into(),
                payload_json: json!({
                    "reason": fatal_msg,
                    "crashCount": crashes,
                    "generation": gen_now,
                })
                .to_string(),
                kind: EngineEventKind::Error,
            });
            cv.notify_all();
            return;
        }

        let sup = Arc::clone(self);
        let _ = thread::Builder::new()
            .name("tae-host-recover".into())
            .spawn(move || {
                // Drop dead client promptly so callers see NotInitialized instead of waiting on dead pipe.
                {
                    let mut guard = sup.client.write();
                    if guard.as_ref().is_some_and(|c| c.dead.load(Ordering::Acquire)) {
                        *guard = None;
                    }
                }

                // Cancellable exponential backoff sleep
                {
                    let (lock, cv) = &*sup.crash_ctrl;
                    let mut st = lock.lock();
                    let deadline = Instant::now() + Duration::from_millis(backoff_ms);
                    while Instant::now() < deadline {
                        if sup.disposed.load(Ordering::Acquire)
                            || st.cancel_recovery_seq != seq
                            || st.fatal_reason.is_some()
                        {
                            st.recovering = false;
                            return;
                        }
                        let rem = deadline.saturating_duration_since(Instant::now());
                        let _ = cv.wait_for(&mut st, rem);
                    }
                    if sup.disposed.load(Ordering::Acquire)
                        || st.cancel_recovery_seq != seq
                        || st.fatal_reason.is_some()
                    {
                        st.recovering = false;
                        return;
                    }
                }

                // Respawn and rehydrate under client.write()
                let mut guard = sup.client.write();
                {
                    let st = sup.crash_ctrl.0.lock();
                    if sup.disposed.load(Ordering::Acquire)
                        || st.cancel_recovery_seq != seq
                        || st.fatal_reason.is_some()
                    {
                        return;
                    }
                }
                match sup.spawn_transport() {
                    Ok(new_client) => {
                        sup.apply_global_shadows(&new_client);
                        sup.rehydrate_full_shadow(&new_client);
                        let new_gen = sup.generation.fetch_add(1, Ordering::AcqRel) + 1;
                        let new_pid = new_client.pid;
                        *guard = Some(new_client);
                        sup.crash_ctrl.0.lock().recovering = false;
                        sup.event_hub.publish(&EngineEvent {
                            name: "host-restarted".into(),
                            payload_json: json!({
                                "generation": new_gen,
                                "pid": new_pid,
                            })
                            .to_string(),
                            kind: EngineEventKind::Other,
                        });
                    }
                    Err(err) => {
                        drop(guard);
                        sup.crash_ctrl.0.lock().recovering = false;
                        sup.handle_unexpected_exit(format!("respawn failed: {err}"));
                    }
                }
            });
    }

    fn rehydrate_basic_shadow(&self, client: &HostTransport) {
        let (state_events, vis_demand, input_enabled) = {
            let s = self.shadow.lock();
            (s.state_events, s.visualization_demand, s.input_provider_enabled)
        };
        let _ = client.call(HostMethod::SetStateEventsEnabled {
            enabled: state_events,
        });
        let _ = client.call(HostMethod::SetVisualizationDemand { active: vis_demand });
        if input_enabled {
            let _ = client.call(HostMethod::SetInputProviderEnabled { enabled: true });
        }
    }

    fn rehydrate_full_shadow(&self, client: &HostTransport) {
        self.rehydrate_basic_shadow(client);
        let shadow = {
            let s = self.shadow.lock();
            (
                s.output_backend.clone(),
                s.output_device.clone(),
                s.output_config.clone(),
                s.last_applied_dsp.clone(),
                s.dsp_config.clone(),
                s.dsp_graph.clone(),
                s.convolver_ir_path.clone(),
                s.automix_mode.clone(),
                s.play_mode.clone(),
                s.playback_rate,
                s.volume,
            )
        };
        let (
            output_backend,
            output_device,
            output_config,
            last_applied_dsp,
            dsp_config,
            dsp_graph,
            convolver_ir_path,
            automix_mode,
            play_mode,
            playback_rate,
            volume,
        ) = shadow;

        // Rehydrate volume FIRST before output device opens, so restarted host never blasts at 1.0!
        if let Some(vol) = volume {
            if let Err(e) = client.call(HostMethod::SetVolume { volume: vol }) {
                tracing::warn!(error = %e, "rehydrate volume failed");
            }
        }
        if let Some(backend) = output_backend {
            if let Err(e) = client.call(HostMethod::SetOutputBackend { backend }) {
                tracing::warn!(error = %e, "rehydrate output backend failed");
            }
        }
        if let Some(device_id) = output_device {
            if let Err(e) = client.call(HostMethod::SetOutputDevice { device_id }) {
                tracing::warn!(error = %e, "rehydrate output device failed");
            }
        }
        if let Some(config) = output_config {
            if let Err(e) = client.call(HostMethod::SetOutputConfig { config }) {
                tracing::warn!(error = %e, "rehydrate output config failed");
            }
        }
        if let Some((revision, processing, graph, graph_update_mode, scene_id)) = last_applied_dsp
        {
            if let Err(e) = client.call(HostMethod::ApplyDspState {
                revision,
                processing,
                graph,
                graph_update_mode,
                scene_id,
            }) {
                tracing::warn!(error = %e, "rehydrate ApplyDspState failed");
            }
        } else {
            if let Some(processing) = dsp_config {
                if let Err(e) = client.call(HostMethod::SetDspConfig { processing }) {
                    tracing::warn!(error = %e, "rehydrate SetDspConfig failed");
                }
            }
            if let Some(graph) = dsp_graph {
                if let Err(e) = client.call(HostMethod::SetDspGraph { graph }) {
                    tracing::warn!(error = %e, "rehydrate SetDspGraph failed");
                }
            }
        }
        if let Some(ir_path) = convolver_ir_path {
            if let Err(e) = client.call(HostMethod::LoadImpulseResponse { ir_path }) {
                tracing::warn!(error = %e, "rehydrate LoadImpulseResponse failed");
            }
        }
        if let Some(mode) = automix_mode {
            let normalized = crate::types::AutoMixMode::from_wire_str(&mode)
                .as_wire()
                .to_string();
            let _ = client.call(HostMethod::SetAutoMixMode { mode: normalized });
        }
        if let Some(mode) = play_mode {
            let _ = client.call(HostMethod::SetPlayMode { mode });
        }
        if let Some(rate) = playback_rate {
            let _ = client.call(HostMethod::SetPlaybackRate { rate });
        }
        // Explicitly ensure transport remains Stopped and source empty!
        let _ = client.call(HostMethod::Stop);
    }

    pub fn restart_with(
        self: &Arc<Self>,
        maintenance: impl FnOnce() -> TaeResult<()>,
    ) -> TaeResult<()> {
        // Cancel any pending backoff recovery and clear fatal latch first
        {
            let (lock, cv) = &*self.crash_ctrl;
            let mut st = lock.lock();
            st.cancel_recovery_seq = st.cancel_recovery_seq.saturating_add(1);
            st.fatal_reason = None;
            st.short_lived_failures = 0;
            st.recovering = false;
            cv.notify_all();
        }

        let mut guard = self.client.write();
        self.intentional_stop.store(true, Ordering::Release);
        if let Some(old) = guard.take() {
            old.shutdown_cleanly();
        }
        self.intentional_stop.store(false, Ordering::Release);

        let maintenance_result = maintenance();

        let new_client = self.spawn_transport()?;
        self.apply_global_shadows(&new_client);
        self.rehydrate_basic_shadow(&new_client);
        let new_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let new_pid = new_client.pid;
        *guard = Some(new_client);
        drop(guard);

        self.event_hub.publish(&EngineEvent {
            name: "host-restarted".into(),
            payload_json: json!({
                "generation": new_gen,
                "pid": new_pid,
                "manual": true,
            })
            .to_string(),
            kind: EngineEventKind::Other,
        });

        maintenance_result
    }

    pub fn call(&self, method: HostMethod) -> TaeResult<HostValue> {
        let guard = self.client.read_recursive();
        let Some(client) = guard.as_ref() else {
            if let Some(reason) = self.unavailable_reason() {
                return Err(TaeError::EngineOperation(reason));
            }
            return Err(TaeError::NotInitialized);
        };
        let res = client.call(method.clone())?;
        drop(guard);
        self.record_shadow_on_success(&method);
        Ok(res)
    }

    pub fn send_cancel_automix(&self, cancel_id: u64) {
        let guard = self.client.read_recursive();
        if let Some(client) = guard.as_ref() {
            client.send_fire_and_forget(HostMethod::CancelAutoMix { cancel_id });
        }
    }

    fn record_shadow_on_success(&self, method: &HostMethod) {
        let mut s = self.shadow.lock();
        match method {
            HostMethod::SetStateEventsEnabled { enabled } => s.state_events = *enabled,
            HostMethod::SetVisualizationDemand { active } => s.visualization_demand = *active,
            HostMethod::SetInputProviderEnabled { enabled } => s.input_provider_enabled = *enabled,
            HostMethod::SetOutputBackend { backend } => s.output_backend = Some(backend.clone()),
            HostMethod::SetOutputDevice { device_id } => s.output_device = Some(device_id.clone()),
            HostMethod::SetOutputConfig { config } => s.output_config = Some(config.clone()),
            HostMethod::SetDspConfig { processing } => {
                s.dsp_config = Some(processing.clone());
                if let Some((_, last_processing, _, _, _)) = s.last_applied_dsp.as_mut() {
                    *last_processing = processing.clone();
                }
            }
            HostMethod::SetDspGraph { graph } => {
                s.dsp_graph = Some(graph.clone());
                if let Some((_, _, last_graph, _, _)) = s.last_applied_dsp.as_mut() {
                    *last_graph = graph.clone();
                }
            }
            HostMethod::ApplyDspState {
                revision,
                processing,
                graph,
                graph_update_mode,
                scene_id,
            } => {
                s.dsp_config = Some(processing.clone());
                s.dsp_graph = Some(graph.clone());
                s.last_applied_dsp = Some((
                    *revision,
                    processing.clone(),
                    graph.clone(),
                    graph_update_mode.clone(),
                    scene_id.clone(),
                ));
            }
            HostMethod::LoadImpulseResponse { ir_path } => {
                s.convolver_ir_path = Some(ir_path.clone());
            }
            HostMethod::UnloadImpulseResponse => {
                s.convolver_ir_path = None;
            }
            HostMethod::SetAutoMixMode { mode } => {
                s.automix_mode = Some(
                    crate::types::AutoMixMode::from_wire_str(&mode)
                        .as_wire()
                        .to_string(),
                )
            }
            HostMethod::SetPlayMode { mode } => s.play_mode = Some(mode.clone()),
            HostMethod::SetPlaybackRate { rate } => s.playback_rate = Some(*rate),
            HostMethod::SetVolume { volume } => s.volume = Some(*volume),
            _ => {}
        }
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn host_pid(&self) -> Option<u32> {
        let guard = self.client.read_recursive();
        guard
            .as_ref()
            .filter(|c| !c.dead.load(Ordering::Acquire))
            .map(|c| c.pid)
    }

    #[must_use]
    pub fn can_restart_host(&self) -> bool {
        !self.disposed.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn unavailable_reason(&self) -> Option<String> {
        self.crash_ctrl.0.lock().fatal_reason.clone()
    }

    #[must_use]
    pub fn unplanned_crash_count(&self) -> u64 {
        self.unplanned_crash_count.load(Ordering::Acquire)
    }

    pub fn shutdown(&self) {
        self.disposed.store(true, Ordering::Release);
        self.intentional_stop.store(true, Ordering::Release);
        {
            let (lock, cv) = &*self.crash_ctrl;
            let mut st = lock.lock();
            st.cancel_recovery_seq = st.cancel_recovery_seq.saturating_add(1);
            cv.notify_all();
        }
        if let Some(client) = self.client.write().take() {
            client.shutdown_cleanly();
        }
    }
}

impl Drop for EngineSupervisor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ============================================================================
// AnalysisWorkerClient (`--mode analysis-worker` for AudioAnalysisPool & RenderPcmSegment)
// ============================================================================

pub(crate) struct AnalysisWorkerClient {
    transport: Arc<HostTransport>,
}

impl AnalysisWorkerClient {
    pub fn spawn() -> TaeResult<Self> {
        let transport = HostTransport::spawn("analysis-worker", None, None, None)?;
        if let Some(ctx) = SHADOW_DIAGNOSTIC_CONTEXT.read().clone() {
            let _ = transport.call(HostMethod::SetDiagnosticContext { context: ctx });
        }
        if let Some((sid, dir)) = SHADOW_DEBUG_CAPTURE.read().clone() {
            let _ = transport.call(HostMethod::SetDebugCapture {
                session_id: sid,
                directory: dir,
            });
        }
        Ok(Self { transport })
    }

    #[must_use]
    pub fn pid(&self) -> u32 {
        self.transport.pid
    }

    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.transport.is_alive()
    }

    // A dying child can still pass try_wait. Check the idle IPC channel before
    // assigning a job, especially one which writes a PCM segment to disk.
    pub fn ready_for_job(&self) -> bool {
        self.is_alive() && self.transport.probe_ping()
    }

    pub fn call(&self, method: HostMethod) -> TaeResult<HostValue> {
        self.transport.call(method)
    }

    pub fn send_cancel_automix(&self, cancel_id: u64) {
        self.transport
            .send_fire_and_forget(HostMethod::CancelAutoMix { cancel_id });
    }
}

impl Drop for AnalysisWorkerClient {
    fn drop(&mut self) {
        self.transport.shutdown_cleanly();
    }
}

pub fn render_pcm_segment_isolated(
    source: &str,
    output_path: &Path,
    start_seconds: f64,
    end_seconds: f64,
    virtual_pregap_seconds: f64,
) -> TaeResult<()> {
    let out_str = output_path
        .to_str()
        .ok_or(TaeError::InvalidArgument)?
        .to_string();
    let mut guard = SHARED_SEGMENT_WORKER.lock();
    let need_respawn = guard.as_ref().is_none_or(|w| !w.ready_for_job());
    if need_respawn {
        *guard = Some(AnalysisWorkerClient::spawn()?);
    }
    let worker = guard.as_ref().ok_or(TaeError::NotInitialized)?;
    let res = worker.call(HostMethod::RenderPcmSegment {
        source: source.to_string(),
        output_path: out_str,
        start_seconds,
        end_seconds,
        virtual_pregap_seconds,
    });
    if !worker.is_alive() {
        *guard = None;
    }
    match res? {
        HostValue::Unit => Ok(()),
        _ => Err(TaeError::InternalError),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_host_method_frame_size_rejects_oversized_control_payload() {
        let small = HostMethod::SetDiagnosticContext {
            context: json!({ "k": "v" }),
        };
        assert!(validate_host_method_frame_size(&small).is_ok());

        let oversized = HostMethod::SetDiagnosticContext {
            context: json!({ "blob": "x".repeat(MAX_CONTROL_FRAME_BYTES + 1024) }),
        };
        let err = validate_host_method_frame_size(&oversized).unwrap_err();
        assert!(err.to_string().contains("exceeds limit"));

        let large_ok = HostMethod::SetDspGraph {
            graph: DspGraphConfig::default(),
        };
        assert_eq!(large_ok.max_request_frame_bytes(), MAX_LARGE_FRAME_BYTES);
    }

    #[test]
    fn record_shadow_syncs_last_applied_dsp_and_individual_dsp_updates() {
        let sup = EngineSupervisor {
            client: RwLock::new(None),
            generation: AtomicU64::new(1),
            unplanned_crash_count: AtomicU64::new(0),
            disposed: AtomicBool::new(false),
            intentional_stop: AtomicBool::new(false),
            event_hub: Arc::new(EventHub::new()),
            input_slot: Arc::new(InputProviderSlot::new()),
            shadow: Mutex::new(EngineShadowState::default()),
            crash_ctrl: Arc::new((
                Mutex::new(CrashControlState {
                    short_lived_failures: 0,
                    fatal_reason: None,
                    recovering: false,
                    cancel_recovery_seq: 0,
                    last_spawned_at: Instant::now(),
                }),
                Condvar::new(),
            )),
        };

        let mut proc1 = AudioProcessingSettings::default();
        proc1.crossfade_seconds = 1.5;
        let mut graph1 = DspGraphConfig::default();
        graph1.bypass_all = false;
        sup.record_shadow_on_success(&HostMethod::ApplyDspState {
            revision: 7,
            processing: proc1,
            graph: graph1,
            graph_update_mode: "replace".into(),
            scene_id: Some("scene-a".into()),
        });

        let mut proc2 = AudioProcessingSettings::default();
        proc2.crossfade_seconds = 4.25;
        sup.record_shadow_on_success(&HostMethod::SetDspConfig {
            processing: proc2.clone(),
        });

        let mut graph2 = DspGraphConfig::default();
        graph2.bypass_all = true;
        sup.record_shadow_on_success(&HostMethod::SetDspGraph {
            graph: graph2.clone(),
        });

        let s = sup.shadow.lock();
        assert!((s.dsp_config.as_ref().unwrap().crossfade_seconds - 4.25).abs() < 1e-9);
        assert!(s.dsp_graph.as_ref().unwrap().bypass_all);
        let (rev, ref last_proc, ref last_graph, ref mode, ref scene) =
            *s.last_applied_dsp.as_ref().unwrap();
        assert_eq!(rev, 7);
        assert!((last_proc.crossfade_seconds - 4.25).abs() < 1e-9);
        assert!(last_graph.bypass_all);
        assert_eq!(mode, "replace");
        assert_eq!(scene.as_deref(), Some("scene-a"));
    }

    #[test]
    fn fast_rpc_ceiling_respects_extended_wait_dsp_revision_deadline() {
        let now = Instant::now();
        let wait_long = HostMethod::WaitDspRevision {
            target_revision: 12,
            timeout_ms: 25_000,
        };
        let timeout = slow_rpc_timeout_for(&wait_long);
        assert_eq!(timeout, Duration::from_millis(27_000));

        let default_ceiling = now + SLOW_RPC_TIMEOUT;
        let extended = now + timeout;
        assert_eq!(
            fast_rpc_ceiling(default_ceiling, &[(42, extended)]),
            extended
        );
        assert_eq!(fast_rpc_ceiling(default_ceiling, &[]), default_ceiling);
    }

    #[test]
    fn output_opening_rpcs_outlast_a_slow_device_open() {
        let play = HostMethod::Play {
            source: "a.flac".into(),
            start_time_seconds: 0.,
        };
        assert!(play.is_slow());
        assert_eq!(slow_rpc_timeout_for(&play), OUTPUT_OPEN_RPC_TIMEOUT);
        assert_eq!(slow_rpc_timeout_for(&HostMethod::Next), OUTPUT_OPEN_RPC_TIMEOUT);
        let analysis = HostMethod::MetadataJson { source: "a.flac".into() };
        assert_eq!(slow_rpc_timeout_for(&analysis), SLOW_RPC_TIMEOUT);
    }
}
