//! Out-of-process `twilight-plugin-host` launcher, Tokio Named Pipe IPC,
//! Win32 Job Object resource limits, bidirectional reverse-RPC bridge,
//! execution timeout watchdog, and crash detection hooks.

use crate::error::{PluginError, Result, redact_sensitive_text};
use crate::experience::PluginSettingFieldType;
use crate::experience::{ExperienceUiSchema, extract_settings_schema};
use crate::ncm::cache::NcmSongCache;
use crate::ncm::gateway::PureRustNcmGateway;
use crate::package::PluginSettingsRepository;
use crate::proxy::{ProxyAwareHttpClient, SafeFetchOptions, read_response_bounded, validate_remote_url};
use crate::runtime::abort::AbortRegistry;
use crate::runtime::coordinator::PluginRpcCoordinator;
use crate::runtime::host_api::PluginRuntimeRegistrations;
use crate::runtime::host_api::async_trait_shim::{BoxFuture, HostServices};
use crate::runtime::official_bili::Tickets;
use crate::runtime::official_transport::Provider;
use crate::runtime::qishui::QishuiAuthBridge;
use crate::runtime::wallpaper::Catalog as WallpaperCatalog;
use crate::runtime::worker_protocol::{
    CancelRequestScope, ChildToParent, MAX_LARGE_FRAME_BYTES, ParentToChild,
    PluginRuntimeRegistrationsSnapshot, ReverseHostOp, WireError, WireErrorKind, WorkerInitConfig,
    read_framed_json, write_framed_json,
};
use crate::types::{
    INTERNAL_NCM_PLUGIN_ID, OverlayNotification, QISHUI_PLUGIN_ID, QQMUSIC_PLUGIN_ID,
    TwilightMediaProviderCapability, TwilightPluginManifest, TwilightPluginPermission,
    TwilightPluginType, TwilightUiContribution, is_valid_provider_method,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use futures::{SinkExt, StreamExt};
use reqwest::Method;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::ReadHalf;
use tokio::process::Child;
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::{self, Message as WsMessage};

const MAX_FETCH_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
const STARTUP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const RPC_WATCHDOG_GRACE: Duration = Duration::from_millis(750);
const GRACEFUL_SHUTDOWN_WAIT: Duration = Duration::from_millis(1_800);

static PIPE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Resolves `twilight-plugin-host[.exe]` via:
/// `TWILIGHT_PLUGIN_HOST_EXE` -> `option_env!("CARGO_BIN_EXE_twilight-plugin-host")` ->
/// `current_exe()` ancestor directories (covering sibling install dir, `target/<profile>/deps/`,
/// and `target/<profile>/build/<pkg>/<hash>/out/`).
#[must_use]
pub fn locate_plugin_host_exe() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "twilight-plugin-host.exe"
    } else {
        "twilight-plugin-host"
    };
    if let Some(override_path) = env::var_os("TWILIGHT_PLUGIN_HOST_EXE") {
        let candidate = PathBuf::from(override_path);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(built) = option_env!("CARGO_BIN_EXE_twilight-plugin-host") {
        let candidate = PathBuf::from(built);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Ok(exe) = env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(6) {
            let candidate = ancestor.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

// ============================================================================
// Win32 Job Object & Child Hardening (raw kernel32 FFI, zero Cargo.lock edits)
// ============================================================================

#[cfg(windows)]
pub mod win32 {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::io::RawHandle;
    use std::ptr;

    pub type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;

    const JOB_OBJECT_LIMIT_ACTIVE_PROCESS: u32 = 0x0000_0008;
    const JOB_OBJECT_LIMIT_PROCESS_MEMORY: u32 = 0x0000_0100;
    const JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x0000_0400;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    const SEM_NOGPFAULTERRORBOX: u32 = 0x0002;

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
        fn CreateJobObjectW(lp_job_attributes: *const c_void, lp_name: *const u16) -> Handle;
        fn SetInformationJobObject(
            h_job: Handle,
            job_object_information_class: i32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn QueryInformationJobObject(
            h_job: Handle,
            job_object_information_class: i32,
            lp_job_object_information: *mut c_void,
            cb_job_object_information_length: u32,
            lp_return_length: *mut u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: Handle, h_process: Handle) -> i32;
        fn TerminateJobObject(h_job: Handle, u_exit_code: u32) -> i32;
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> Handle;
        fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: Handle) -> i32;
        fn SetErrorMode(u_mode: u32) -> u32;
    }

    pub struct PluginWorkerJob {
        handle: Handle,
    }

    unsafe impl Send for PluginWorkerJob {}
    unsafe impl Sync for PluginWorkerJob {}

    impl PluginWorkerJob {
        pub fn create(process_memory_limit_bytes: usize) -> io::Result<Self> {
            let h = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if h.is_null() || h == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_PROCESS_MEMORY
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
            info.basic_limit_information.active_process_limit = 1;
            info.process_memory_limit = process_memory_limit_bytes;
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
            Ok(Self { handle: h })
        }

        pub fn assign_process(&self, process_handle: RawHandle) -> io::Result<()> {
            let ok = unsafe { AssignProcessToJobObject(self.handle, process_handle as Handle) };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        pub fn peak_process_memory_bytes(&self) -> Option<u64> {
            let mut info = JobObjectExtendedLimitInformation::default();
            let mut returned = 0u32;
            let ok = unsafe {
                QueryInformationJobObject(
                    self.handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&raw mut info).cast::<c_void>(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                    &raw mut returned,
                )
            };
            if ok == 0 {
                None
            } else {
                Some(info.peak_process_memory_used as u64)
            }
        }

        pub fn terminate(&self, exit_code: u32) {
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                unsafe {
                    let _ = TerminateJobObject(self.handle, exit_code);
                }
            }
        }
    }

    impl Drop for PluginWorkerJob {
        fn drop(&mut self) {
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = ptr::null_mut();
            }
        }
    }

    pub fn disable_windows_error_dialogs() {
        unsafe {
            let prev = SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
            SetErrorMode(prev | SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        }
    }

    pub fn spawn_parent_exit_watchdog(
        parent_pid: u32,
        on_parent_exit: impl FnOnce() + Send + 'static,
    ) {
        let h = unsafe { OpenProcess(SYNCHRONIZE, 0, parent_pid) };
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            return;
        }
        let raw_addr = h as usize;
        let _ = std::thread::Builder::new()
            .name("twilight-plugin-parent-watchdog".into())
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

#[cfg(not(windows))]
pub mod win32 {
    pub fn disable_windows_error_dialogs() {}
    pub fn spawn_parent_exit_watchdog(
        _parent_pid: u32,
        _on_parent_exit: impl FnOnce() + Send + 'static,
    ) {
    }
}

// ============================================================================
// Child-side Reverse-RPC Bridge (`WorkerReverseBridge` & `IpcHostServices`)
// ============================================================================

enum PendingHostReply {
    Sync(std::sync::mpsc::SyncSender<std::result::Result<Value, WireError>>),
    Async(oneshot::Sender<std::result::Result<Value, WireError>>),
}

/// Child-process reverse-RPC bridge forwarding privileged host calls back to the parent.
pub struct WorkerReverseBridge {
    tx: mpsc::UnboundedSender<ChildToParent>,
    next_id: AtomicU64,
    pending: StdMutex<HashMap<u64, PendingHostReply>>,
}

impl WorkerReverseBridge {
    pub fn new(tx: mpsc::UnboundedSender<ChildToParent>) -> Arc<Self> {
        Arc::new(Self {
            tx,
            next_id: AtomicU64::new(1),
            pending: StdMutex::new(HashMap::new()),
        })
    }

    pub fn call_sync(
        &self,
        op: ReverseHostOp,
        timeout: Duration,
    ) -> std::result::Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.pending
            .lock()
            .unwrap()
            .insert(id, PendingHostReply::Sync(tx));
        if self.tx.send(ChildToParent::HostRequest { id, op }).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err("worker IPC channel closed".into());
        }
        let recv_res = if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| rx.recv_timeout(timeout))
        } else {
            rx.recv_timeout(timeout)
        };
        match recv_res {
            Ok(Ok(val)) => Ok(val),
            Ok(Err(err)) => Err(err.message),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                self.pending.lock().unwrap().remove(&id);
                Err("host reverse-RPC timed out".into())
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                self.pending.lock().unwrap().remove(&id);
                Err("host reverse-RPC channel disconnected".into())
            }
        }
    }

    pub async fn call_async(&self, op: ReverseHostOp) -> std::result::Result<Value, WireError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .unwrap()
            .insert(id, PendingHostReply::Async(tx));
        if self.tx.send(ChildToParent::HostRequest { id, op }).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err(WireError {
                kind: WireErrorKind::Aborted,
                message: "worker IPC channel closed".into(),
            });
        }
        rx.await.unwrap_or_else(|_| {
            Err(WireError {
                kind: WireErrorKind::Aborted,
                message: "host reverse-RPC response dropped".into(),
            })
        })
    }

    pub fn send_cancel_request(&self, scope: CancelRequestScope, req_id: u32) {
        let _ = self
            .tx
            .send(ChildToParent::CancelHostRequest { scope, req_id });
    }

    pub fn send_cancel_fetch(&self, fetch_id: u64) {
        let _ = self.tx.send(ChildToParent::CancelHostFetch { fetch_id });
    }

    pub fn notify_registrations_changed(&self, registrations: PluginRuntimeRegistrationsSnapshot) {
        let _ = self
            .tx
            .send(ChildToParent::RegistrationsChanged { registrations });
    }

    pub fn complete_host_response(&self, id: u64, res: std::result::Result<Value, WireError>) {
        let entry = self.pending.lock().unwrap().remove(&id);
        match entry {
            Some(PendingHostReply::Sync(tx)) => {
                let _ = tx.send(res);
            }
            Some(PendingHostReply::Async(tx)) => {
                let _ = tx.send(res);
            }
            None => {}
        }
    }

    pub fn fail_all(&self, msg: &str) {
        let drained: Vec<_> = self.pending.lock().unwrap().drain().collect();
        for (_, waiter) in drained {
            let err = Err(WireError {
                kind: WireErrorKind::Aborted,
                message: msg.to_string(),
            });
            match waiter {
                PendingHostReply::Sync(tx) => {
                    let _ = tx.send(err);
                }
                PendingHostReply::Async(tx) => {
                    let _ = tx.send(err);
                }
            }
        }
    }
}

/// Child-side `HostServices` implementation forwarding every call over IPC to the parent.
pub struct IpcHostServices {
    bridge: Arc<WorkerReverseBridge>,
    qqmusic_official_login_available: bool,
}

impl IpcHostServices {
    pub fn new(bridge: Arc<WorkerReverseBridge>, qqmusic_official_login_available: bool) -> Self {
        Self {
            bridge,
            qqmusic_official_login_available,
        }
    }

    async fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.bridge
            .call_async(ReverseHostOp::HostService {
                method: method.to_string(),
                args,
            })
            .await
            .map_err(WireError::into_plugin_error)
    }
}

impl HostServices for IpcHostServices {
    fn official_ncm_login(
        &self,
        _cancel: oneshot::Receiver<()>,
    ) -> BoxFuture<'_, Result<String>> {
        Box::pin(async move {
            let val = self.call("official_ncm_login", json!({})).await?;
            Ok(val.as_str().unwrap_or_default().to_string())
        })
    }

    fn official_qqmusic_login_available(&self) -> bool {
        self.qqmusic_official_login_available
    }

    fn official_qqmusic_login(
        &self,
        _cancel: oneshot::Receiver<()>,
    ) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("official_qqmusic_login", json!({})).await })
    }

    fn player_get_state(&self) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("player_get_state", json!({})).await })
    }

    fn player_play(&self, track: Option<Value>) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("player_play", json!({ "track": track })).await })
    }

    fn player_pause(&self) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("player_pause", json!({})).await })
    }

    fn player_next(&self) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("player_next", json!({})).await })
    }

    fn player_previous(&self) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("player_previous", json!({})).await })
    }

    fn player_seek(&self, position_ms: u64) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("player_seek", json!({ "positionMs": position_ms }))
                .await
        })
    }

    fn player_set_volume(&self, volume: f64) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("player_set_volume", json!({ "volume": volume }))
                .await
        })
    }

    fn player_toggle_pause(&self) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("player_toggle_pause", json!({})).await })
    }

    fn player_stop(&self) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("player_stop", json!({})).await })
    }

    fn player_play_tracks(
        &self,
        ids: Vec<String>,
        start_index: Option<usize>,
    ) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call(
                "player_play_tracks",
                json!({ "ids": ids, "startIndex": start_index }),
            )
            .await
        })
    }

    fn player_set_play_mode(&self, mode: String) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("player_set_play_mode", json!({ "mode": mode }))
                .await
        })
    }

    fn library_get_tracks(&self, query: Option<Value>) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("library_get_tracks", json!({ "query": query }))
                .await
        })
    }

    fn library_get_tracks_by_ids(&self, ids: Vec<String>) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("library_get_tracks_by_ids", json!({ "ids": ids }))
                .await
        })
    }

    fn library_patch_tracks(&self, patches: Value) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("library_patch_tracks", json!({ "patches": patches }))
                .await
        })
    }

    fn library_get_cover(&self, track_id: String) -> BoxFuture<'_, Result<Option<String>>> {
        Box::pin(async move {
            let val = self
                .call("library_get_cover", json!({ "trackId": track_id }))
                .await?;
            Ok(val.as_str().map(ToString::to_string))
        })
    }

    fn library_search(
        &self,
        keyword: String,
        limit: Option<usize>,
    ) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call(
                "library_search",
                json!({ "keyword": keyword, "limit": limit }),
            )
            .await
        })
    }

    fn library_get_playlists(&self) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("library_get_playlists", json!({})).await })
    }

    fn library_create_playlist(&self, name: String) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("library_create_playlist", json!({ "name": name }))
                .await
        })
    }

    fn library_add_tracks_to_playlist(
        &self,
        playlist_id: String,
        track_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call(
                "library_add_tracks_to_playlist",
                json!({ "playlistId": playlist_id, "trackIds": track_ids }),
            )
            .await
        })
    }

    fn library_remove_tracks_from_playlist(
        &self,
        playlist_id: String,
        track_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call(
                "library_remove_tracks_from_playlist",
                json!({ "playlistId": playlist_id, "trackIds": track_ids }),
            )
            .await
        })
    }

    fn library_import_playlists(&self, request: Value) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("library_import_playlists", json!({ "request": request }))
                .await
        })
    }

    fn app_settings_get(&self, key: Option<String>) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.call("app_settings_get", json!({ "key": key })).await })
    }

    fn app_settings_update(&self, patch: Value) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move {
            self.call("app_settings_update", json!({ "patch": patch }))
                .await
        })
    }

    fn host_capture_screenshot(&self) -> BoxFuture<'_, Result<Option<String>>> {
        Box::pin(async move {
            let val = self.call("host_capture_screenshot", json!({})).await?;
            Ok(val.as_str().map(ToString::to_string))
        })
    }

    fn clipboard_read_text(&self) -> BoxFuture<'_, Result<String>> {
        Box::pin(async move {
            let val = self.call("clipboard_read_text", json!({})).await?;
            Ok(val.as_str().unwrap_or_default().to_string())
        })
    }

    fn clipboard_write_text(&self, text: String) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let _ = self
                .call("clipboard_write_text", json!({ "text": text }))
                .await?;
            Ok(())
        })
    }

    fn register_ui_contribution(
        &self,
        plugin_id: &str,
        contribution: TwilightUiContribution,
    ) -> BoxFuture<'_, Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            let _ = self
                .call(
                    "register_ui_contribution",
                    json!({ "pluginId": pid, "contribution": contribution }),
                )
                .await?;
            Ok(())
        })
    }

    fn overlay_show(&self, plugin_id: &str, opts: Option<Value>) -> BoxFuture<'_, Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            let _ = self
                .call("overlay_show", json!({ "pluginId": pid, "opts": opts }))
                .await?;
            Ok(())
        })
    }

    fn overlay_hide(&self, plugin_id: &str) -> BoxFuture<'_, Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            let _ = self
                .call("overlay_hide", json!({ "pluginId": pid }))
                .await?;
            Ok(())
        })
    }

    fn overlay_configure(&self, plugin_id: &str, config: Value) -> BoxFuture<'_, Result<Value>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            self.call(
                "overlay_configure",
                json!({ "pluginId": pid, "config": config }),
            )
            .await
        })
    }

    fn register_overlay_notification(
        &self,
        notif: OverlayNotification,
    ) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let _ = self
                .call("register_overlay_notification", json!({ "notif": notif }))
                .await?;
            Ok(())
        })
    }

    fn push_experience_schema(
        &self,
        plugin_id: &str,
        experience_id: &str,
        schema: ExperienceUiSchema,
    ) -> BoxFuture<'_, Result<()>> {
        let pid = plugin_id.to_string();
        let eid = experience_id.to_string();
        Box::pin(async move {
            let _ = self
                .call(
                    "push_experience_schema",
                    json!({ "pluginId": pid, "experienceId": eid, "schema": schema }),
                )
                .await?;
            Ok(())
        })
    }

    fn emit_host_event(
        &self,
        plugin_id: &str,
        event: &str,
        payload: Value,
    ) -> BoxFuture<'_, Result<()>> {
        let pid = plugin_id.to_string();
        let ev = event.to_string();
        Box::pin(async move {
            let _ = self
                .call(
                    "emit_host_event",
                    json!({ "pluginId": pid, "event": ev, "payload": payload }),
                )
                .await?;
            Ok(())
        })
    }
}

// ============================================================================
// Parent-side Supervisor (`IsolatedPluginWorker`) & Reverse-RPC Dispatch
// ============================================================================

#[derive(Debug, Clone)]
pub struct WorkerCrashInfo {
    pub plugin_id: String,
    pub generation: u64,
    pub reason: String,
    pub exit_code: Option<i32>,
    pub peak_memory_bytes: Option<u64>,
}

#[derive(Clone)]
pub(in crate::runtime) struct WorkerReverseHostContext {
    pub selfhost:Option<super::selfhost::Binding>,
    pub playlist_bridge: Option<super::playlist_bridge::Filesystem>,
    pub manifest: TwilightPluginManifest,
    pub permissions: Arc<HashSet<TwilightPluginPermission>>,
    pub declared_secret_keys: Arc<HashSet<String>>,
    pub plugin_root: PathBuf,
    pub data_dir: PathBuf,
    pub allow_loopback_http: bool,
    pub official_ncm_login_available: bool,
    pub settings_repo: PluginSettingsRepository,
    pub http: ProxyAwareHttpClient,
    pub provider_scope: Option<Provider>,
    pub ncm_gateway: PureRustNcmGateway,
    pub qishui_auth: QishuiAuthBridge,
    pub host_services: Arc<dyn HostServices>,
    pub official_tickets: Option<Tickets>,
    pub wallpaper: Option<WallpaperCatalog>,
    pub on_registrations: Option<Arc<dyn Fn(PluginRuntimeRegistrations) + Send + Sync>>,
    pub on_crash: Option<Arc<dyn Fn(WorkerCrashInfo) + Send + Sync>>,
}

struct ParentReverseState {
    ctx: WorkerReverseHostContext,
    ncm_aborts: AbortRegistry,
    qq_aborts: AbortRegistry,
    fetch_bodies: super::fetch_body::BodyPool,
    fetch_aborts: Mutex<HashMap<u64, oneshot::Sender<()>>>,
    ws_senders: Mutex<HashMap<u64, mpsc::Sender<WsCmd>>>,
    tx_to_child: mpsc::UnboundedSender<ParentToChild>,
    native_bridge_tx: tokio::sync::OnceCell<std::sync::mpsc::Sender<NativeBridgeReq>>,
}

enum NativeBridgeReq {
    IssueAudio {
        raw: String,
        cookie: String,
        ua: String,
        reply: oneshot::Sender<std::result::Result<String, String>>,
    },
    Wallpaper {
        op: String,
        arg: Option<String>,
        reply: oneshot::Sender<std::result::Result<String, String>>,
    },
}

impl ParentReverseState {
    async fn call_native_bridge(&self, req: NativeBridgeReq) -> std::result::Result<String, String> {
        let tx = self
            .native_bridge_tx
            .get_or_init(|| async {
                let tickets = self.ctx.official_tickets.clone();
                let http = self.ctx.http.clone();
                let provider = self.ctx.provider_scope;
                let wallpaper = self.ctx.wallpaper.clone();
                let (req_tx, req_rx) = std::sync::mpsc::channel::<NativeBridgeReq>();
                let _ = std::thread::Builder::new()
                    .name("twilight-plugin-host-bridge".into())
                    .spawn(move || {
                        let Ok(rt) = rquickjs::Runtime::new() else {
                            return;
                        };
                        let Ok(qctx) = rquickjs::Context::full(&rt) else {
                            return;
                        };
                        let init_ok = qctx.with(|c| -> Result<()> {
                            if let (Some(t), Some(p)) = (&tickets, provider) {
                                t.install(&c, http.clone(), p)?;
                            }
                            if let Some(w) = &wallpaper {
                                w.install(&c)?;
                            }
                            Ok(())
                        });
                        if let Err(err) = init_ok {
                            tracing::error!(error = %err, "failed initializing parent native bridge");
                            return;
                        }
                        while let Ok(msg) = req_rx.recv() {
                            match msg {
                                NativeBridgeReq::IssueAudio {
                                    raw,
                                    cookie,
                                    ua,
                                    reply,
                                } => {
                                    let res = qctx.with(|c| {
                                        let func: rquickjs::Function = c
                                            .globals()
                                            .get("__twilight_issue_provider_audio")
                                            .map_err(|e| e.to_string())?;
                                        func.call::<_, String>((raw, cookie, ua)).map_err(|e| {
                                            if matches!(e, rquickjs::Error::Exception) {
                                                let exc = c.catch();
                                                if let Some(obj) = exc.as_object() {
                                                    let m: String = obj.get("message").unwrap_or_default();
                                                    if !m.is_empty() {
                                                        return m;
                                                    }
                                                }
                                            }
                                            e.to_string()
                                        })
                                    });
                                    let _ = reply.send(res);
                                }
                                NativeBridgeReq::Wallpaper { op, arg, reply } => {
                                    let res = qctx.with(|c| -> std::result::Result<String, String> {
                                        match op.as_str() {
                                            "project" => {
                                                let f:rquickjs::Function=c.globals().get("__we_project").map_err(|e|e.to_string())?;
                                                f.call::<_,String>((arg.unwrap_or_default(),)).map_err(|e|e.to_string())
                                            }
                                            "properties" => {
                                                let f:rquickjs::Function=c.globals().get("__we_properties").map_err(|e|e.to_string())?;
                                                f.call::<_,()>((arg.unwrap_or_default(),)).map_err(|e|e.to_string())?;Ok(String::new())
                                            }
                                            "scan" => {
                                                let f: rquickjs::Function = c
                                                    .globals()
                                                    .get("__we_scan")
                                                    .map_err(|e| e.to_string())?;
                                                f.call::<_, String>(()).map_err(|e| e.to_string())
                                            }
                                            "apply" => {
                                                let f: rquickjs::Function = c
                                                    .globals()
                                                    .get("__we_apply")
                                                    .map_err(|e| e.to_string())?;
                                                f.call::<_, String>((arg.unwrap_or_default(),))
                                                    .map_err(|e| e.to_string())
                                            }
                                            "control" => {
                                                let f: rquickjs::Function = c
                                                    .globals()
                                                    .get("__we_control")
                                                    .map_err(|e| e.to_string())?;
                                                f.call::<_, ()>((arg.unwrap_or_default(),))
                                                    .map_err(|e| e.to_string())?;
                                                Ok(String::new())
                                            }
                                            "layout" => {
                                                let f: rquickjs::Function = c
                                                    .globals()
                                                    .get("__we_layout")
                                                    .map_err(|e| e.to_string())?;
                                                f.call::<_, ()>((arg.unwrap_or_default(),))
                                                    .map_err(|e| e.to_string())?;
                                                Ok(String::new())
                                            }
                                            other => Err(format!("unknown wallpaper op `{other}`")),
                                        }
                                    });
                                    let _ = reply.send(res);
                                }
                            }
                        }
                    });
                req_tx
            })
            .await;

        let (reply_tx, reply_rx) = oneshot::channel();
        let req_wrapped = match req {
            NativeBridgeReq::IssueAudio { raw, cookie, ua, .. } => NativeBridgeReq::IssueAudio {
                raw,
                cookie,
                ua,
                reply: reply_tx,
            },
            NativeBridgeReq::Wallpaper { op, arg, .. } => NativeBridgeReq::Wallpaper {
                op,
                arg,
                reply: reply_tx,
            },
        };
        tx.send(req_wrapped)
            .map_err(|_| "parent native bridge thread exited".to_string())?;
        reply_rx
            .await
            .map_err(|_| "parent native bridge reply dropped".to_string())?
    }
}

enum WsCmd {
    Text(String),
    Binary(Vec<u8>),
    Close(Option<u16>, Option<String>),
}

impl ParentReverseState {
    fn require_permission(&self, perm: TwilightPluginPermission) -> std::result::Result<(), String> {
        if self.ctx.permissions.contains(&perm) {
            Ok(())
        } else {
            Err(format!(
                "plugin `{}` missing required permission `{}`",
                self.ctx.manifest.id,
                perm.as_str()
            ))
        }
    }

    fn require_permission_err(&self, perm: TwilightPluginPermission) -> Result<()> {
        self.require_permission(perm)
            .map_err(PluginError::PermissionDenied)
    }

    async fn shutdown_bg(&self) {
        self.fetch_bodies.close();
        self.ncm_aborts.clear();
        self.qq_aborts.clear();
        for (_, tx) in self.fetch_aborts.lock().await.drain() {
            let _ = tx.send(());
        }
        for (_, tx) in self.ws_senders.lock().await.drain() {
            let _ = tx.try_send(WsCmd::Close(Some(1001), Some("plugin shutdown".into())));
        }
    }
}

fn is_library_provider_method(method: &str) -> bool {
    matches!(
        method,
        "fetchUserLibrary"
            | "fetchLikedTracks"
            | "fetchLikedTracksPage"
            | "fetchCloudSongsPage"
            | "fetchRecommendSongs"
            | "fetchRecommendPlaylists"
            | "fetchPlaylistCategories"
            | "fetchDiscoveryPlaylists"
            | "fetchHighQualityPlaylists"
            | "fetchToplists"
            | "fetchPersonalFm"
    )
}

pub(crate) fn sanitize_registrations_for_manifest(
    manifest: &TwilightPluginManifest,
    regs: PluginRuntimeRegistrations,
) -> (PluginRuntimeRegistrations, Vec<String>) {
    let can_register_provider = manifest.plugin_type.contains(&TwilightPluginType::Provider)
        && manifest.permissions.contains(&TwilightPluginPermission::Network);
    let has_library_read = manifest
        .permissions
        .contains(&TwilightPluginPermission::LibraryRead);
    let has_ui_inject = manifest
        .permissions
        .contains(&TwilightPluginPermission::UiInject);

    let mut sanitized = PluginRuntimeRegistrations {
        commands: regs.commands,
        emitted_events: regs.emitted_events,
        ..Default::default()
    };
    let mut rejections = Vec::new();

    for (key, reg) in regs.decoders {
        if let Ok(mut declared) = super::host_api::declared_decoder(manifest, &key) {
            declared.name = reg.name.clone();
            if reg == declared {
                sanitized.decoders.insert(key, reg);
                continue;
            }
        }
        rejections.push(format!("plugin `{}` submitted invalid decoder `{key}`", manifest.id));
    }

    for (key, mut reg) in regs.providers {
        if !manifest.plugin_type.contains(&TwilightPluginType::Provider) {
            rejections.push(format!(
                "plugin `{}` cannot register mediaProvider `{}` without type \"provider\"",
                manifest.id, reg.id
            ));
            continue;
        }
        if !can_register_provider {
            rejections.push(format!(
                "plugin `{}` missing `network` permission for mediaProvider `{}`",
                manifest.id, reg.id
            ));
            continue;
        }
        if reg.plugin_id != manifest.id {
            rejections.push(format!(
                "plugin `{}` spoofed provider plugin_id `{}` for `{}`",
                manifest.id, reg.plugin_id, reg.id
            ));
            continue;
        }
        let trimmed_id = reg.id.trim();
        if trimmed_id.is_empty() || reg.id != key || reg.name.trim().is_empty() {
            rejections.push(format!(
                "plugin `{}` submitted invalid provider registration `{key}`",
                manifest.id
            ));
            continue;
        }
        if trimmed_id == "local" || (trimmed_id == "ncm" && manifest.id != INTERNAL_NCM_PLUGIN_ID) {
            rejections.push(format!(
                "plugin `{}` attempted to register reserved provider id `{trimmed_id}`",
                manifest.id
            ));
            continue;
        }
        reg.supported_methods
            .retain(|m| is_valid_provider_method(m));
        let requires_library = reg
            .capabilities
            .contains(&TwilightMediaProviderCapability::Library)
            || reg
                .supported_methods
                .iter()
                .any(|m| is_library_provider_method(m));
        if requires_library && !has_library_read {
            rejections.push(format!(
                "plugin `{}` missing `library:read` for library capability on provider `{trimmed_id}`",
                manifest.id
            ));
            continue;
        }
        sanitized.providers.insert(key, reg);
    }

    for pid in regs.provider_order {
        if sanitized.providers.contains_key(&pid) && !sanitized.provider_order.contains(&pid) {
            sanitized.provider_order.push(pid);
        }
    }
    for pid in sanitized.providers.keys() {
        if !sanitized.provider_order.contains(pid) {
            sanitized.provider_order.push(pid.clone());
        }
    }

    for contrib in regs.ui_contributions {
        if !has_ui_inject {
            rejections.push(format!(
                "plugin `{}` missing `ui:inject` for UI contribution `{}`",
                manifest.id, contrib.id
            ));
            continue;
        }
        if contrib.plugin_id != manifest.id {
            rejections.push(format!(
                "plugin `{}` spoofed UI contribution plugin_id `{}` for `{}`",
                manifest.id, contrib.plugin_id, contrib.id
            ));
            continue;
        }
        if contrib.id.trim().is_empty() {
            rejections.push(format!(
                "plugin `{}` submitted UI contribution with empty id",
                manifest.id
            ));
            continue;
        }
        sanitized.ui_contributions.push(contrib);
    }

    if has_ui_inject {
        sanitized.overlay_visible = regs.overlay_visible;
        sanitized.overlay_config = regs.overlay_config;
        sanitized.overlay_notifications = regs.overlay_notifications;
        sanitized.experience_schemas = regs.experience_schemas;
        sanitized.experience_events = regs.experience_events;
    }

    if !rejections.is_empty() {
        tracing::warn!(
            plugin_id = %manifest.id,
            count = rejections.len(),
            reasons = ?rejections,
            "rejected unauthorized or spoofed plugin registrations from worker snapshot"
        );
    }

    (sanitized, rejections)
}

struct WorkerRpcGuard {
    tx: mpsc::UnboundedSender<ParentToChild>,
    pending: Arc<StdMutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, WireError>>>>>,
    id: u64,
    armed: bool,
}

impl Drop for WorkerRpcGuard {
    fn drop(&mut self) {
        if self.armed {
            self.pending.lock().unwrap().remove(&self.id);
            let _ = self.tx.send(ParentToChild::CancelRpc { id: self.id });
        }
    }
}

/// Out-of-process isolated plugin worker handle supervised by `PluginManager`.
pub struct IsolatedPluginWorker {
    plugin_id: String,
    generation: u64,
    pid: u32,
    tx: mpsc::UnboundedSender<ParentToChild>,
    pending_rpcs:
        Arc<StdMutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, WireError>>>>>,
    pending_pings: Arc<StdMutex<HashMap<u64, oneshot::Sender<()>>>>,
    next_rpc_id: AtomicU64,
    registrations: Arc<Mutex<PluginRuntimeRegistrations>>,
    logs: Arc<Mutex<VecDeque<String>>>,
    coordinator: PluginRpcCoordinator,
    rpc_timeout: Duration,
    alive: Arc<AtomicBool>,
    intentional_stop: Arc<AtomicBool>,
    reverse: Arc<ParentReverseState>,
    child: Arc<Mutex<Option<Child>>>,
    #[cfg(windows)]
    job: Arc<StdMutex<Option<win32::PluginWorkerJob>>>,
    reader_task: StdMutex<Option<JoinHandle<()>>>,
    writer_task: StdMutex<Option<JoinHandle<()>>>,
}

/// Keeps the last 64 redacted stderr lines, reading until the worker closes the pipe.
fn collect_stderr_tail(stderr: impl std::io::Read, tail: &StdMutex<VecDeque<String>>) {
    use std::io::BufRead as _;
    let mut reader = std::io::BufReader::new(stderr);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let red = redact_sensitive_text(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']));
        line.clear();
        let mut g = tail.lock().unwrap();
        if g.len() >= 64 {
            g.pop_front();
        }
        g.push_back(red);
    }
}

impl Drop for IsolatedPluginWorker {
    fn drop(&mut self) {
        self.intentional_stop.store(true, Ordering::SeqCst);
        self.alive.store(false, Ordering::SeqCst);
        #[cfg(windows)]
        if let Some(job) = self.job.lock().unwrap().take() {
            job.terminate(1);
            drop(job);
        }
        if let Some(h) = self.reader_task.lock().unwrap().take() {
            h.abort();
        }
        if let Some(h) = self.writer_task.lock().unwrap().take() {
            h.abort();
        }
    }
}

impl IsolatedPluginWorker {
    pub(in crate::runtime) async fn spawn(
        host_exe: &Path,
        init: WorkerInitConfig,
        ctx: WorkerReverseHostContext,
        coordinator: PluginRpcCoordinator,
        generation: u64,
    ) -> Result<Arc<Self>> {
        let plugin_id = init.manifest.id.clone();
        let rpc_timeout = Duration::from_millis(init.rpc_timeout_ms.max(100));
        let activation_timeout = Duration::from_millis(init.activation_timeout_ms.max(500));
        let seq = PIPE_SEQ.fetch_add(1, Ordering::Relaxed);

        #[cfg(windows)]
        let (pipe_name, pipe_server) = {
            use tokio::net::windows::named_pipe::ServerOptions;
            let name = format!(r"\\.\pipe\twilight-plugin-host-{}-{seq}", std::process::id());
            let server = ServerOptions::new()
                .first_pipe_instance(true)
                .max_instances(1)
                .in_buffer_size(256 * 1024)
                .out_buffer_size(256 * 1024)
                .create(&name)
                .map_err(|e| PluginError::Runtime(format!("failed creating worker pipe: {e}")))?;
            (name, server)
        };

        #[cfg(not(windows))]
        let (pipe_name, pipe_listener) = {
            let path = std::env::temp_dir().join(format!(
                "twilight-plugin-host-{}-{seq}.sock",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            let listener = tokio::net::UnixListener::bind(&path)
                .map_err(|e| PluginError::Runtime(format!("failed binding worker socket: {e}")))?;
            (path.to_string_lossy().into_owned(), listener)
        };

        #[cfg(windows)]
        let job = {
            let decoder_process_cap = if init
                .manifest
                .plugin_type
                .contains(&TwilightPluginType::Decoder)
            {
                crate::runtime::manager::DEFAULT_DECODER_PROCESS_MEMORY_LIMIT_BYTES
            } else {
                256 * 1024 * 1024
            };
            let mem_cap = init.memory_limit_bytes.saturating_mul(2).max(decoder_process_cap);
            win32::PluginWorkerJob::create(mem_cap).ok()
        };

        // Not `Stdio::piped()`: that pipe is opened for overlapped I/O, and tokio reads it as
        // a plain file. A read that wakes before it completes then aborts the whole app.
        let (stderr_reader, stderr_writer) = std::io::pipe()
            .map_err(|e| PluginError::Runtime(format!("failed creating worker stderr pipe: {e}")))?;

        let mut cmd = tokio::process::Command::new(host_exe);
        cmd.arg("--pipe")
            .arg(&pipe_name)
            .arg("--parent-pid")
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr_writer)
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            PluginError::Runtime(format!(
                "failed spawning plugin worker `{}`: {e}",
                host_exe.display()
            ))
        })?;
        // The command owns our copy of the write end; the reader only sees EOF without it.
        drop(cmd);
        let pid = child.id().unwrap_or(0);

        #[cfg(windows)]
        if let Some(ref j) = job
            && let Some(raw_h) = child.raw_handle()
            && let Err(err) = j.assign_process(raw_h)
        {
            tracing::debug!(
                pid,
                error = %err,
                "failed assigning plugin worker to Win32 Job Object; relying on parent-pid watchdog"
            );
        }

        let stderr_tail = Arc::new(StdMutex::new(VecDeque::with_capacity(64)));
        // Blocking reads, so a thread of its own. It ends when the worker closes stderr.
        std::thread::Builder::new()
            .name("plugin-worker-stderr".into())
            .spawn({
                let tail = stderr_tail.clone();
                move || collect_stderr_tail(stderr_reader, &tail)
            })
            .map_err(|e| PluginError::Runtime(format!("failed starting worker stderr reader: {e}")))?;

        // Connect Named Pipe / Unix Socket raced against premature child exit
        #[cfg(windows)]
        let stream = {
            let connect_fut = pipe_server.connect();
            tokio::select! {
                res = tokio::time::timeout(STARTUP_CONNECT_TIMEOUT, connect_fut) => {
                    match res {
                        Ok(Ok(())) => pipe_server,
                        Ok(Err(e)) => {
                            return Err(PluginError::Runtime(format!("worker pipe connect failed: {e}")));
                        }
                        Err(_) => {
                            let _ = child.kill().await;
                            return Err(PluginError::Timeout("plugin worker pipe handshake timed out".into()));
                        }
                    }
                }
                status = child.wait() => {
                    let code = status.ok().and_then(|s| s.code());
                    return Err(PluginError::Runtime(format!(
                        "plugin worker exited before IPC connect (exit={code:?})"
                    )));
                }
            }
        };

        #[cfg(not(windows))]
        let stream = {
            let accept_fut = pipe_listener.accept();
            let accepted = tokio::select! {
                res = tokio::time::timeout(STARTUP_CONNECT_TIMEOUT, accept_fut) => {
                    match res {
                        Ok(Ok((s, _))) => s,
                        Ok(Err(e)) => {
                            return Err(PluginError::Runtime(format!("worker socket accept failed: {e}")));
                        }
                        Err(_) => {
                            let _ = child.kill().await;
                            return Err(PluginError::Timeout("plugin worker socket handshake timed out".into()));
                        }
                    }
                }
                status = child.wait() => {
                    let code = status.ok().and_then(|s| s.code());
                    return Err(PluginError::Runtime(format!(
                        "plugin worker exited before IPC connect (exit={code:?})"
                    )));
                }
            };
            let _ = std::fs::remove_file(&pipe_name);
            accepted
        };

        let (mut reader, mut writer) = tokio::io::split(stream);

        // Send Init immediately and wait for Ready/FatalStartup while serving any Init reverse-RPCs
        write_framed_json(
            &mut writer,
            &ParentToChild::Init(Box::new(init)),
            MAX_LARGE_FRAME_BYTES,
        )
        .await
        .map_err(|e| PluginError::Runtime(format!("failed sending Init to worker: {e}")))?;

        let (tx, mut rx) = mpsc::unbounded_channel::<ParentToChild>();
        let writer_task = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                if write_framed_json(&mut writer, &msg, MAX_LARGE_FRAME_BYTES)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });

        let reverse = Arc::new(ParentReverseState {
            ctx,
            ncm_aborts: AbortRegistry::default(),
            qq_aborts: AbortRegistry::default(),
            fetch_bodies: Default::default(),
            fetch_aborts: Mutex::new(HashMap::new()),
            ws_senders: Mutex::new(HashMap::new()),
            tx_to_child: tx.clone(),
            native_bridge_tx: tokio::sync::OnceCell::new(),
        });

        let pending_rpcs: Arc<
            StdMutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, WireError>>>>,
        > = Arc::new(StdMutex::new(HashMap::new()));
        let pending_pings: Arc<StdMutex<HashMap<u64, oneshot::Sender<()>>>> =
            Arc::new(StdMutex::new(HashMap::new()));
        let registrations = Arc::new(Mutex::new(PluginRuntimeRegistrations::default()));
        let logs = Arc::new(Mutex::new(VecDeque::with_capacity(500)));

        // Handshake loop: serve reverse-RPCs during activate() until Ready or FatalStartup
        let deadline = tokio::time::Instant::now() + activation_timeout + Duration::from_secs(2);
        let ready_regs = loop {
            let msg: ChildToParent =
                match tokio::time::timeout_at(deadline, read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES)).await {
                    Ok(Ok(m)) => m,
                    Ok(Err(e)) => {
                        let _ = child.kill().await;
                        writer_task.abort();
                        reverse.shutdown_bg().await;
                        return Err(PluginError::Runtime(format!(
                            "plugin `{plugin_id}` worker failed during activation: {e}"
                        )));
                    }
                    Err(_) => {
                        let _ = child.kill().await;
                        writer_task.abort();
                        reverse.shutdown_bg().await;
                        return Err(PluginError::Timeout(format!(
                            "plugin `{plugin_id}` worker activation exceeded {}ms",
                            activation_timeout.as_millis()
                        )));
                    }
                };
            match msg {
                ChildToParent::Ready { registrations: snap, .. } => {
                    let (regs, _) =
                        sanitize_registrations_for_manifest(&reverse.ctx.manifest, snap.into_registrations());
                    break regs;
                }
                ChildToParent::FatalStartup { error } => {
                    let _ = child.kill().await;
                    writer_task.abort();
                    reverse.shutdown_bg().await;
                    if let Some(rest) = error.strip_prefix("TIMEOUT:") {
                        return Err(PluginError::Timeout(rest.trim().to_string()));
                    }
                    return Err(PluginError::Runtime(error));
                }
                ChildToParent::HostRequest { id, op } => {
                    spawn_reverse_host_op(Arc::clone(&reverse), id, op);
                }
                ChildToParent::CancelHostRequest { scope, req_id } => match scope {
                    CancelRequestScope::Ncm => reverse.ncm_aborts.cancel(req_id),
                    CancelRequestScope::QqLogin => reverse.qq_aborts.cancel(req_id),
                },
                ChildToParent::CancelHostFetch { fetch_id } => {
                    if let Some(abort_tx) = reverse.fetch_aborts.lock().await.remove(&fetch_id) {
                        let _ = abort_tx.send(());
                    }
                reverse.fetch_bodies.cancel(fetch_id);
                }
                ChildToParent::LogLine { line } => {
                    let mut g = logs.lock().await;
                    if g.len() >= 500 {
                        g.pop_front();
                    }
                    g.push_back(line);
                }
                ChildToParent::RegistrationsChanged { registrations: snap } => {
                    let (regs, _) =
                        sanitize_registrations_for_manifest(&reverse.ctx.manifest, snap.into_registrations());
                    if let Some(ref cb) = reverse.ctx.on_registrations {
                        cb(regs.clone());
                    }
                    *registrations.lock().await = regs;
                }
                ChildToParent::RpcResponse { .. } | ChildToParent::Pong { .. } => {}
            }
        };

        *registrations.lock().await = ready_regs;

        let alive = Arc::new(AtomicBool::new(true));
        let intentional_stop = Arc::new(AtomicBool::new(false));
        let child_arc = Arc::new(Mutex::new(Some(child)));
        #[cfg(windows)]
        let job_arc = Arc::new(StdMutex::new(job));

        let worker = Arc::new(Self {
            plugin_id: plugin_id.clone(),
            generation,
            pid,
            tx,
            pending_rpcs: Arc::clone(&pending_rpcs),
            pending_pings: Arc::clone(&pending_pings),
            next_rpc_id: AtomicU64::new(1),
            registrations: Arc::clone(&registrations),
            logs: Arc::clone(&logs),
            coordinator,
            rpc_timeout,
            alive: Arc::clone(&alive),
            intentional_stop: Arc::clone(&intentional_stop),
            reverse: Arc::clone(&reverse),
            child: Arc::clone(&child_arc),
            #[cfg(windows)]
            job: Arc::clone(&job_arc),
            reader_task: StdMutex::new(None),
            writer_task: StdMutex::new(Some(writer_task)),
        });

        let reader_handle = tokio::spawn(run_parent_reader_loop(
            reader,
            plugin_id,
            generation,
            Arc::clone(&pending_rpcs),
            Arc::clone(&pending_pings),
            Arc::clone(&registrations),
            Arc::clone(&logs),
            Arc::clone(&reverse),
            Arc::clone(&alive),
            Arc::clone(&intentional_stop),
            Arc::clone(&child_arc),
            #[cfg(windows)]
            Arc::clone(&job_arc),
            Arc::clone(&stderr_tail),
        ));
        *worker.reader_task.lock().unwrap() = Some(reader_handle);

        Ok(worker)
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub fn coordinator(&self) -> &PluginRpcCoordinator {
        &self.coordinator
    }

    pub fn peak_memory_bytes(&self) -> Option<u64> {
        #[cfg(windows)]
        {
            self.job
                .lock()
                .unwrap()
                .as_ref()
                .and_then(win32::PluginWorkerJob::peak_process_memory_bytes)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    pub async fn registrations(&self) -> PluginRuntimeRegistrations {
        self.registrations.lock().await.clone()
    }

    pub async fn logs(&self) -> Vec<String> {
        self.logs.lock().await.iter().cloned().collect()
    }

    pub async fn call_js_bridge(
        &self,
        bridge_fn_name: &str,
        params_arr: Value,
        timeout_override: Option<Duration>,
    ) -> Result<Value> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(PluginError::Runtime(format!(
                "plugin `{}` worker process is not alive",
                self.plugin_id
            )));
        }
        let timeout = timeout_override.unwrap_or_else(|| {
            if bridge_fn_name == "__invokeMetadataProvider" && params_arr[1] == "openOfficialLogin" {
                self.rpc_timeout.max(Duration::from_secs(240))
            } else {
                self.rpc_timeout
            }
        });
        let id = self.next_rpc_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending_rpcs.lock().unwrap().insert(id, tx);

        let mut guard = WorkerRpcGuard {
            tx: self.tx.clone(),
            pending: Arc::clone(&self.pending_rpcs),
            id,
            armed: true,
        };

        if self
            .tx
            .send(ParentToChild::CallBridge {
                id,
                bridge_fn: bridge_fn_name.to_string(),
                params: params_arr,
                timeout_ms: timeout.as_millis() as u64,
            })
            .is_err()
        {
            guard.armed = false;
            self.pending_rpcs.lock().unwrap().remove(&id);
            return Err(PluginError::Runtime(format!(
                "plugin `{}` worker IPC channel closed",
                self.plugin_id
            )));
        }

        let wait_limit = timeout + RPC_WATCHDOG_GRACE;
        match tokio::time::timeout(wait_limit, rx).await {
            Ok(Ok(Ok(val))) => {
                guard.armed = false;
                Ok(val)
            }
            Ok(Ok(Err(wire_err))) => {
                guard.armed = false;
                Err(wire_err.into_plugin_error())
            }
            Ok(Err(_)) => {
                guard.armed = false;
                Err(PluginError::Runtime(format!(
                    "plugin `{}` worker crashed during RPC `{bridge_fn_name}`",
                    self.plugin_id
                )))
            }
            Err(_) => {
                guard.armed = false;
                self.pending_rpcs.lock().unwrap().remove(&id);
                let _ = self.tx.send(ParentToChild::CancelRpc { id });
                // Worker failed to interrupt QuickJS within grace window; kill the worker process.
                self.force_terminate_for_watchdog(format!(
                    "plugin `{}` RPC `{bridge_fn_name}` hung past {}ms watchdog",
                    self.plugin_id,
                    timeout.as_millis()
                ))
                .await;
                Err(PluginError::Timeout(format!(
                    "plugin `{}` RPC `{bridge_fn_name}` timed out after {}ms",
                    self.plugin_id,
                    timeout.as_millis()
                )))
            }
        }
    }

    pub async fn eval_js(&self, source: &str, timeout: Duration) -> Result<Value> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(PluginError::Runtime(format!(
                "plugin `{}` worker process is not alive",
                self.plugin_id
            )));
        }
        let id = self.next_rpc_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending_rpcs.lock().unwrap().insert(id, tx);

        let mut guard = WorkerRpcGuard {
            tx: self.tx.clone(),
            pending: Arc::clone(&self.pending_rpcs),
            id,
            armed: true,
        };

        if self
            .tx
            .send(ParentToChild::EvalJs {
                id,
                source: source.to_string(),
                timeout_ms: timeout.as_millis() as u64,
            })
            .is_err()
        {
            guard.armed = false;
            self.pending_rpcs.lock().unwrap().remove(&id);
            return Err(PluginError::Runtime("worker IPC channel closed".into()));
        }

        let wait_limit = timeout + RPC_WATCHDOG_GRACE;
        match tokio::time::timeout(wait_limit, rx).await {
            Ok(Ok(Ok(val))) => {
                guard.armed = false;
                Ok(val)
            }
            Ok(Ok(Err(wire_err))) => {
                guard.armed = false;
                Err(wire_err.into_plugin_error())
            }
            Ok(Err(_)) => {
                guard.armed = false;
                Err(PluginError::Runtime(format!(
                    "plugin `{}` worker crashed during eval",
                    self.plugin_id
                )))
            }
            Err(_) => {
                guard.armed = false;
                self.pending_rpcs.lock().unwrap().remove(&id);
                let _ = self.tx.send(ParentToChild::CancelRpc { id });
                self.force_terminate_for_watchdog(format!(
                    "plugin `{}` eval hung past {}ms watchdog",
                    self.plugin_id,
                    timeout.as_millis()
                ))
                .await;
                Err(PluginError::Timeout(format!(
                    "plugin `{}` eval timed out after {}ms",
                    self.plugin_id,
                    timeout.as_millis()
                )))
            }
        }
    }

    pub async fn emit_host_event(&self, event: &str, payload: &Value) -> Result<()> {
        if self.alive.load(Ordering::Acquire) {
            let _ = self.tx.send(ParentToChild::EmitHostEvent {
                event: event.to_string(),
                payload: payload.clone(),
            });
        }
        Ok(())
    }

    pub async fn ping(&self, timeout: Duration) -> Result<()> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(PluginError::Runtime("worker not alive".into()));
        }
        let id = self.next_rpc_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending_pings.lock().unwrap().insert(id, tx);
        if self.tx.send(ParentToChild::Ping { id }).is_err() {
            self.pending_pings.lock().unwrap().remove(&id);
            return Err(PluginError::Runtime("worker IPC channel closed".into()));
        }
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| PluginError::Timeout("worker ping timed out".into()))?
            .map_err(|_| PluginError::Runtime("worker ping channel closed".into()))
    }

    async fn force_terminate_for_watchdog(&self, reason: String) {
        self.alive.store(false, Ordering::SeqCst);
        let peak_memory_bytes = self.peak_memory_bytes();
        #[cfg(windows)]
        if let Some(ref job) = *self.job.lock().unwrap() {
            job.terminate(1);
        }
        let exit_code = if let Some(mut c) = self.child.lock().await.take() {
            let _ = c.kill().await;
            c.wait().await.ok().and_then(|s| s.code())
        } else {
            None
        };
        self.reverse.shutdown_bg().await;
        self.coordinator.invalidate_epoch_and_reset().await;
        if !self.intentional_stop.swap(true, Ordering::SeqCst)
            && let Some(ref cb) = self.reverse.ctx.on_crash
        {
            cb(WorkerCrashInfo {
                plugin_id: self.plugin_id.clone(),
                generation: self.generation,
                reason: reason.clone(),
                exit_code,
                peak_memory_bytes,
            });
        }
        fail_all_pending(&self.pending_rpcs, &self.pending_pings, &reason);
    }

    pub async fn shutdown(&self) {
        self.intentional_stop.store(true, Ordering::SeqCst);
        self.alive.store(false, Ordering::SeqCst);
        self.coordinator.invalidate_epoch_and_reset().await;
        let _ = self.tx.send(ParentToChild::Shutdown);
        self.reverse.shutdown_bg().await;

        if let Some(mut c) = self.child.lock().await.take() {
            let wait_res = tokio::time::timeout(GRACEFUL_SHUTDOWN_WAIT, c.wait()).await;
            if wait_res.is_err() {
                #[cfg(windows)]
                if let Some(ref job) = *self.job.lock().unwrap() {
                    job.terminate(0);
                }
                let _ = c.kill().await;
                let _ = c.wait().await;
            }
        }
        #[cfg(windows)]
        {
            let _ = self.job.lock().unwrap().take();
        }
        fail_all_pending(
            &self.pending_rpcs,
            &self.pending_pings,
            "plugin worker stopped",
        );
        if let Some(h) = self.reader_task.lock().unwrap().take() {
            h.abort();
        }
        if let Some(h) = self.writer_task.lock().unwrap().take() {
            h.abort();
        }
    }
}

fn fail_all_pending(
    pending_rpcs: &StdMutex<
        HashMap<u64, oneshot::Sender<std::result::Result<Value, WireError>>>,
    >,
    pending_pings: &StdMutex<HashMap<u64, oneshot::Sender<()>>>,
    reason: &str,
) {
    let rpcs: Vec<_> = pending_rpcs.lock().unwrap().drain().collect();
    for (_, tx) in rpcs {
        let _ = tx.send(Err(WireError {
            kind: WireErrorKind::Runtime,
            message: reason.to_string(),
        }));
    }
    let pings: Vec<_> = pending_pings.lock().unwrap().drain().collect();
    for (_, tx) in pings {
        let _ = tx.send(());
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_parent_reader_loop<R>(
    mut reader: ReadHalf<R>,
    plugin_id: String,
    generation: u64,
    pending_rpcs: Arc<
        StdMutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, WireError>>>>,
    >,
    pending_pings: Arc<StdMutex<HashMap<u64, oneshot::Sender<()>>>>,
    registrations: Arc<Mutex<PluginRuntimeRegistrations>>,
    logs: Arc<Mutex<VecDeque<String>>>,
    reverse: Arc<ParentReverseState>,
    alive: Arc<AtomicBool>,
    intentional_stop: Arc<AtomicBool>,
    child_arc: Arc<Mutex<Option<Child>>>,
    #[cfg(windows)] job_arc: Arc<StdMutex<Option<win32::PluginWorkerJob>>>,
    stderr_tail: Arc<StdMutex<VecDeque<String>>>,
) where
    R: tokio::io::AsyncRead + Unpin,
{
    let disconnect_err = loop {
        match read_framed_json::<_, ChildToParent>(&mut reader, MAX_LARGE_FRAME_BYTES).await {
            Ok(ChildToParent::RpcResponse {
                id,
                result,
                registrations: regs_opt,
            }) => {
                if let Some(snap) = regs_opt {
                    let (regs, _) =
                        sanitize_registrations_for_manifest(&reverse.ctx.manifest, snap.into_registrations());
                    if let Some(ref cb) = reverse.ctx.on_registrations {
                        cb(regs.clone());
                    }
                    *registrations.lock().await = regs;
                }
                if let Some(tx) = pending_rpcs.lock().unwrap().remove(&id) {
                    let _ = tx.send(result);
                }
            }
            Ok(ChildToParent::HostRequest { id, op }) => {
                spawn_reverse_host_op(Arc::clone(&reverse), id, op);
            }
            Ok(ChildToParent::CancelHostRequest { scope, req_id }) => match scope {
                CancelRequestScope::Ncm => reverse.ncm_aborts.cancel(req_id),
                CancelRequestScope::QqLogin => reverse.qq_aborts.cancel(req_id),
            },
            Ok(ChildToParent::CancelHostFetch { fetch_id }) => {
                if let Some(abort_tx) = reverse.fetch_aborts.lock().await.remove(&fetch_id) {
                    let _ = abort_tx.send(());
                }
                reverse.fetch_bodies.cancel(fetch_id);
            }
            Ok(ChildToParent::RegistrationsChanged {
                registrations: snap,
            }) => {
                let (regs, _) =
                    sanitize_registrations_for_manifest(&reverse.ctx.manifest, snap.into_registrations());
                if let Some(ref cb) = reverse.ctx.on_registrations {
                    cb(regs.clone());
                }
                *registrations.lock().await = regs;
            }
            Ok(ChildToParent::LogLine { line }) => {
                let mut g = logs.lock().await;
                if g.len() >= 500 {
                    g.pop_front();
                }
                g.push_back(line);
            }
            Ok(ChildToParent::Pong { id }) => {
                if let Some(tx) = pending_pings.lock().unwrap().remove(&id) {
                    let _ = tx.send(());
                }
            }
            Ok(ChildToParent::Ready { .. }) | Ok(ChildToParent::FatalStartup { .. }) => {}
            Err(err) => break err.to_string(),
        }
    };

    alive.store(false, Ordering::SeqCst);
    reverse.shutdown_bg().await;

    if intentional_stop.load(Ordering::Acquire) {
        fail_all_pending(&pending_rpcs, &pending_pings, "plugin worker stopped");
        return;
    }

    #[cfg(windows)]
    let peak_memory_bytes = job_arc
        .lock()
        .unwrap()
        .as_ref()
        .and_then(win32::PluginWorkerJob::peak_process_memory_bytes);
    #[cfg(not(windows))]
    let peak_memory_bytes: Option<u64> = None;

    let exit_code = if let Some(mut c) = child_arc.lock().await.take() {
        match tokio::time::timeout(Duration::from_millis(500), c.wait()).await {
            Ok(Ok(status)) => status.code(),
            _ => {
                let _ = c.kill().await;
                c.wait().await.ok().and_then(|s| s.code())
            }
        }
    } else {
        None
    };

    let tail_text = {
        let g = stderr_tail.lock().unwrap();
        g.iter().cloned().collect::<Vec<_>>().join(" | ")
    };
    let reason = if tail_text.is_empty() {
        format!(
            "plugin `{plugin_id}` worker exited unexpectedly (exit={exit_code:?}, ipc={disconnect_err})"
        )
    } else {
        format!(
            "plugin `{plugin_id}` worker exited unexpectedly (exit={exit_code:?}): {tail_text}"
        )
    };
    let redacted = redact_sensitive_text(&reason);
    if !intentional_stop.swap(true, Ordering::SeqCst)
        && let Some(ref cb) = reverse.ctx.on_crash
    {
        cb(WorkerCrashInfo {
            plugin_id,
            generation,
            reason: redacted.clone(),
            exit_code,
            peak_memory_bytes,
        });
    }
    fail_all_pending(&pending_rpcs, &pending_pings, &redacted);
}

fn spawn_reverse_host_op(state: Arc<ParentReverseState>, id: u64, op: ReverseHostOp) {
    tokio::spawn(async move {
        let res = execute_reverse_host_op(&state, op).await;
        let _ = state
            .tx_to_child
            .send(ParentToChild::HostResponse { id, result: res });
    });
}

async fn execute_reverse_host_op(
    state: &Arc<ParentReverseState>,
    op: ReverseHostOp,
) -> std::result::Result<Value, WireError> {
    let to_wire = |e: PluginError| WireError::from_plugin_error(&e);
    let to_runtime_err = |msg: String| WireError {
        kind: WireErrorKind::Runtime,
        message: redact_sensitive_text(&msg),
    };

    match op {
        ReverseHostOp::FilesystemRead { op, path, offset, length } => {
            state
                .require_permission_err(TwilightPluginPermission::FilesystemRead)
                .map_err(to_wire)?;
            crate::runtime::filesystem::call_filesystem_async(
                state.ctx.host_services.clone(),
                Arc::new(state.ctx.manifest.clone()),
                op,
                path,
                offset,
                length,
            )
            .await
            .map_err(to_wire)
        }
        ReverseHostOp::PlaylistBridge { op, path } => {
            state.require_permission_err(TwilightPluginPermission::FilesystemRead).map_err(to_wire)?;
            let filesystem = state.ctx.playlist_bridge.as_ref()
                .ok_or_else(|| to_wire(PluginError::Security("reviewed playlist bridge is not enabled".into())))?;
            if op == "expand" { Ok(filesystem.expand(&path).into()) }
            else { Ok(filesystem.call_async(op, path).await.into()) }
        }
        ReverseHostOp::HostService { method, args } => {
            dispatch_ipc_host_service(state, &method, args)
                .await
                .map_err(to_wire)
        }
        ReverseHostOp::SettingsCall { op, key, val_json } => {
            if let Err(msg) = state.require_permission(TwilightPluginPermission::Settings) {
                return Ok(json!({ "error": msg }));
            }
            let pid = &state.ctx.manifest.id;
            let repo = &state.ctx.settings_repo;
            let out = match op.as_str() {
                "get" => {
                    let k = key.unwrap_or_default();
                    match repo.get(pid, &k) {
                        Ok(v) => json!({ "ok": v.unwrap_or(Value::Null) }),
                        Err(e) => json!({ "error": e.to_string() }),
                    }
                }
                "getAll" => match repo.get_all(pid) {
                    Ok(map) => json!({ "ok": Value::Object(map) }),
                    Err(e) => json!({ "error": e.to_string() }),
                },
                "set" => {
                    let k = key.unwrap_or_default();
                    let v: Value = val_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or(Value::Null);
                    let is_secret = state.ctx.declared_secret_keys.contains(&k);
                    match repo.set_from_plugin(pid, &k, v, is_secret) {
                        Ok(()) => json!({ "ok": true }),
                        Err(e) => json!({ "error": e.to_string() }),
                    }
                }
                "delete" => {
                    let k = key.unwrap_or_default();
                    match repo.delete(pid, &k) {
                        Ok(()) => json!({ "ok": true }),
                        Err(e) => json!({ "error": e.to_string() }),
                    }
                }
                other => json!({ "error": format!("unknown settings op `{other}`") }),
            };
            Ok(out)
        }
        ReverseHostOp::NcmInvoke { route, params_json } => {
            let pid = &state.ctx.manifest.id;
            if pid != INTERNAL_NCM_PLUGIN_ID {
                return Ok(json!({
                    "error": format!("plugin `{pid}` is not permitted to invoke internal.ncm")
                }));
            }
            let params: Value =
                serde_json::from_str(&params_json).unwrap_or_else(|_| json!({}));
            let out = match state.ctx.ncm_gateway.invoke(&route, &params).await {
                Ok(resp) => json!({ "ok": resp }),
                Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }),
            };
            Ok(out)
        }
        ReverseHostOp::NcmRequest {
            req_id,
            path_with_query,
            cookie,
        } => {
            let pid = &state.ctx.manifest.id;
            if pid != INTERNAL_NCM_PLUGIN_ID {
                return Ok(json!({
                    "error": format!("plugin `{pid}` is not permitted to call internal.ncm.request")
                }));
            }
            let (ticket, rx) = state.ncm_aborts.register(req_id);
            let _keep = ticket;
            let (route, mut params) = parse_ncm_request_path(&path_with_query);
            if let Some(c) = cookie
                && !c.trim().is_empty()
            {
                params.insert("cookie".into(), Value::String(c));
            }
            let params = Value::Object(params);
            let response = tokio::select! {
                biased;
                _ = rx => return Ok(json!({ "error": "Metadata request cancelled" })),
                r = state.ctx.ncm_gateway.invoke(&route, &params) => r,
            };
            let out = match response {
                Ok(resp) => {
                    let mut obj = resp.body.as_object().cloned().unwrap_or_else(|| {
                        let mut m = Map::new();
                        m.insert("body".into(), resp.body.clone());
                        m
                    });
                    if !resp.cookie.is_empty() {
                        let cookie_str: Vec<&str> = resp
                            .cookie
                            .iter()
                            .filter_map(|raw| raw.split(';').next().map(str::trim))
                            .filter(|kv| !kv.is_empty())
                            .collect();
                        if !cookie_str.is_empty() {
                            obj.insert(
                                "cookie".into(),
                                Value::String(cookie_str.join("; ")),
                            );
                        }
                    }
                    json!({ "ok": Value::Object(obj) })
                }
                Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }),
            };
            Ok(out)
        }
        ReverseHostOp::NcmOfficialLogin { req_id } => {
            let allowed = state.ctx.manifest.id == INTERNAL_NCM_PLUGIN_ID
                && state.ctx.official_ncm_login_available;
            if !allowed {
                return Ok(json!({ "error": "此音源不支持官方网页登录" }));
            }
            let (ticket, rx) = state.ncm_aborts.register(req_id);
            let _keep = ticket;
            let out = match state.ctx.host_services.official_ncm_login(rx).await {
                Ok(session) => json!({ "ok": session }),
                Err(error) => json!({ "error": redact_sensitive_text(&error.to_string()) }),
            };
            Ok(out)
        }
        ReverseHostOp::NcmCache {
            op,
            track_id,
            quality,
            url_str,
        } => {
            if state.ctx.manifest.id != INTERNAL_NCM_PLUGIN_ID {
                return Ok(json!({ "error": "ncm song cache requires internal.ncm privilege" }));
            }
            let gw = &state.ctx.ncm_gateway;
            let cache = gw.song_cache.clone().unwrap_or_else(|| {
                NcmSongCache::new(state.ctx.data_dir.join("song-cache"))
                    .with_allow_loopback_http(state.ctx.allow_loopback_http)
            });
            let out = match op.as_str() {
                "get" => {
                    let path = cache
                        .get_cached(&track_id, &quality, &url_str)
                        .await
                        .map(|a| a.path.to_string_lossy().into_owned());
                    json!({ "ok": path })
                }
                "resolve" => {
                    if let Some(existing) = cache.get_cached(&track_id, &quality, &url_str).await {
                        json!({ "ok": existing.path.to_string_lossy() })
                    } else {
                        cache
                            .schedule_delayed_cache(
                                gw.http_client().clone(),
                                track_id,
                                quality,
                                url_str,
                            )
                            .await;
                        json!({ "ok": Value::Null })
                    }
                }
                "prepareAutoMix" => {
                    match cache
                        .prepare_auto_mix_song(gw.http_client(), &track_id, &quality, &url_str)
                        .await
                    {
                        Ok(art) => json!({ "ok": art.path.to_string_lossy() }),
                        Err(e) => json!({ "error": e.to_string() }),
                    }
                }
                _ => json!({ "ok": Value::Null }),
            };
            Ok(out)
        }
        ReverseHostOp::QishuiAuth { op, args_json } => {
            let pid = &state.ctx.manifest.id;
            if pid != QISHUI_PLUGIN_ID && pid != QQMUSIC_PLUGIN_ID && pid != INTERNAL_NCM_PLUGIN_ID
            {
                return Ok(json!({
                    "error": format!("plugin `{pid}` is not permitted to access qishuiAuth")
                }));
            }
            let args: Value =
                serde_json::from_str(&args_json).unwrap_or_else(|_| json!({}));
            let auth = &state.ctx.qishui_auth;
            let plugin_root = &state.ctx.plugin_root;
            let out = match op.as_str() {
                "getQrLogin" => match auth.get_qr_login(plugin_root).await {
                    Ok(login) => json!({ "ok": login }),
                    Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }),
                },
                "checkQrLogin" => {
                    let key = args.get("key").and_then(Value::as_str).unwrap_or("");
                    match auth.check_qr_login(plugin_root, key).await {
                        Ok(res) => json!({ "ok": res }),
                        Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }),
                    }
                }
                "clear" => match auth.clear(Some(plugin_root)).await {
                    Ok(()) => json!({ "ok": true }),
                    Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }),
                },
                "getStatus" => json!({ "ok": auth.get_status(pid).await }),
                "completeLogin" => {
                    let cookie = args.get("cookie").and_then(Value::as_str).unwrap_or("");
                    let name = args
                        .get("accountName")
                        .and_then(Value::as_str)
                        .map(ToString::to_string);
                    match auth.complete_cookie_login(pid, cookie, name).await {
                        Ok(sess) => json!({ "ok": sess }),
                        Err(e) => json!({ "error": e.to_string() }),
                    }
                }
                "logout" => {
                    auth.logout(pid).await;
                    json!({ "ok": true })
                }
                other => json!({ "error": format!("unknown qishuiAuth op `{other}`") }),
            };
            Ok(out)
        }
        ReverseHostOp::QqMusicOfficialLogin { req_id } => {
            let allowed = state.ctx.manifest.id == QQMUSIC_PLUGIN_ID
                && (state.ctx.qishui_auth.has_qqmusic_official_sign_in()
                    || state.ctx.host_services.official_qqmusic_login_available());
            if !allowed {
                return Ok(json!({ "error": "此音源不支持 QQ 音乐官方网页登录" }));
            }
            let (ticket, rx) = state.qq_aborts.register(req_id);
            let _keep = ticket;
            let res = if state.ctx.qishui_auth.has_qqmusic_official_sign_in() {
                state.ctx.qishui_auth.invoke_qqmusic_official_login(rx).await
            } else {
                state.ctx.host_services.official_qqmusic_login(rx).await
            };
            let out = match res {
                Ok(cred) => json!({ "ok": cred }),
                Err(error) => json!({ "error": redact_sensitive_text(&error.to_string()) }),
            };
            Ok(out)
        }
        ReverseHostOp::IssueOfficialAudio { raw, cookie, ua } => {
            if state.ctx.official_tickets.is_none() || state.ctx.provider_scope.is_none() {
                return Err(to_runtime_err("official tickets not enabled".into()));
            }
            let (dummy_tx, _) = oneshot::channel();
            let key = state
                .call_native_bridge(NativeBridgeReq::IssueAudio {
                    raw,
                    cookie,
                    ua,
                    reply: dummy_tx,
                })
                .await
                .map_err(to_runtime_err)?;
            Ok(Value::String(key))
        }
        ReverseHostOp::WallpaperOp { op, arg } => {
            if state.ctx.wallpaper.is_none() {
                return Err(to_runtime_err("wallpaper catalog not enabled".into()));
            }
            let (dummy_tx, _) = oneshot::channel();
            let out = state
                .call_native_bridge(NativeBridgeReq::Wallpaper {
                    op: op.clone(),
                    arg,
                    reply: dummy_tx,
                })
                .await
                .map_err(to_runtime_err)?;
            match op.as_str() {
                "scan" | "apply" | "project" => Ok(Value::String(out)),
                _ => Ok(Value::Null),
            }
        }
        ReverseHostOp::HttpBodyRead{fetch_id}=>Ok(Value::String(state.fetch_bodies.pull_wire(fetch_id).await)),
        ReverseHostOp::HttpFetch {
            fetch_id,
            stream_response,
            url,
            method,
            headers_json,
            body_b64,
        } => {
            let body = body_b64.and_then(|s| B64.decode(s).ok());
            let res_str = match perform_parent_fetch(
                state,
                fetch_id,
                stream_response,
                &url,
                &method,
                &headers_json,
                body,
            )
            .await
            {
                Ok(ok_json) => ok_json,
                Err(err_msg) => json!({
                    "__twilightError": true,
                    "message": redact_sensitive_text(&err_msg),
                })
                .to_string(),
            };
            Ok(Value::String(res_str))
        }
        ReverseHostOp::KugouExternalFetch {fetch_id,url,method,headers_json,body} => {
            if state.ctx.provider_scope!=Some(Provider::Kugou) {return Err(to_runtime_err("KuGou local service is not enabled for this plugin".into()))}
            state.require_permission(TwilightPluginPermission::Network).map_err(to_runtime_err)?;
            let (tx,rx)=oneshot::channel();state.fetch_aborts.lock().await.insert(fetch_id,tx);
            let result=super::official_kugou::external::fetch(&state.ctx.settings_repo,&url,&method,&headers_json,body,rx).await;
            state.fetch_aborts.lock().await.remove(&fetch_id);
            result.map(Value::String).map_err(to_wire)
        }
        ReverseHostOp::WsConnect {
            ws_id,
            url,
            headers_json,
        } => {
            if state
                .require_permission(TwilightPluginPermission::Network)
                .is_err()
            {
                return Ok(Value::Bool(false));
            }
            let st = Arc::clone(state);
            tokio::spawn(async move {
                run_parent_websocket_session(st, ws_id, url, headers_json).await;
            });
            Ok(Value::Bool(true))
        }
        ReverseHostOp::WsSend {
            ws_id,
            is_binary,
            data_b64,
        } => {
            let bytes = B64.decode(&data_b64).unwrap_or_default();
            let cmd = if is_binary {
                WsCmd::Binary(bytes)
            } else {
                WsCmd::Text(String::from_utf8_lossy(&bytes).into_owned())
            };
            if let Some(tx) = state.ws_senders.lock().await.get(&ws_id).cloned() {
                let _ = tx.send(cmd).await;
            }
            Ok(Value::Bool(true))
        }
        ReverseHostOp::WsClose {
            ws_id,
            code,
            reason,
        } => {
            if let Some(tx) = state.ws_senders.lock().await.remove(&ws_id) {
                let _ = tx.send(WsCmd::Close(code, reason)).await;
            }
            Ok(Value::Null)
        }
    }
}

async fn perform_parent_fetch(
    state: &Arc<ParentReverseState>,
    fetch_id: u64,
    stream_response: bool,
    raw_url: &str,
    method_str: &str,
    headers_json: &str,
    body: Option<Vec<u8>>,
) -> std::result::Result<String, String> {
    state.require_permission(TwilightPluginPermission::Network)?;

    let method = Method::from_bytes(method_str.trim().to_ascii_uppercase().as_bytes()).map_err(|_|"invalid HTTP method".to_string())?;
    let mut selfhost_generation=None;
    let parsed=if let Some(binding)=&state.ctx.selfhost {
        let u=url::Url::parse(raw_url).map_err(|_|"服务器接口地址无效".to_owned())?;
        selfhost_generation=Some(binding.authorize(&u,method.as_str(),super::selfhost::Purpose::Api).map_err(|e|e.to_string())?);u
    } else {validate_remote_url(raw_url,state.ctx.allow_loopback_http).map_err(|e|e.to_string())?};
    let mut headers = Vec::new();
    if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(headers_json) {
        for item in arr {
            if let Some(pair) = item.as_array()
                && pair.len() == 2
                && let (Some(k), Some(v)) = (pair[0].as_str(), pair[1].as_str())
            {
                headers.push((k.to_string(), v.to_string()));
            }
        }
    }

    let (abort_tx, abort_rx) = oneshot::channel::<()>();
    state.fetch_aborts.lock().await.insert(fetch_id, abort_tx);

    let fut = async {
        let resp=if state.ctx.selfhost.is_some(){
            if headers.iter().any(|(k,_)|!matches!(k.to_ascii_lowercase().as_str(),"authorization"|"content-type"|"accept")){return Err("服务器请求头未授权".into());}
            let r=state.ctx.http.send_once(method.clone(),&parsed,&headers,body.as_deref(),Some(std::time::Duration::from_secs(20))).await.map_err(|_|"连接自建服务器失败".to_owned())?;
            if r.status().is_redirection(){return Err("自建服务器不允许携带授权跳转".into())}
            Ok(r)
        }else{state
            .ctx
            .http
            .send_with_redirects(
                method,
                parsed.as_str(),
                &headers,
                body,
                SafeFetchOptions {
                    allow_loopback_http: state.ctx.allow_loopback_http,
                    max_bytes: MAX_FETCH_RESPONSE_BYTES,
                    max_redirects: 5,
                },
            )
            .await
            .map_err(|e| e.to_string())}?;
        let status = resp.status().as_u16();
        let status_text = resp.status().canonical_reason().unwrap_or("").to_string();
        let final_url = resp.url().to_string();
        let resp_headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| {
                v.to_str()
                    .ok()
                    .map(|vs| (k.as_str().to_string(), vs.to_string()))
            })
            .collect();
        if stream_response && selfhost_generation.is_none() {
            state.fetch_bodies.open(fetch_id,resp,MAX_FETCH_RESPONSE_BYTES,state.ctx.http.response_reader_lease().await)?;
            return Ok(json!({"status":status,"statusText":status_text,"url":final_url,"headers":resp_headers,"streamed":true}).to_string());
        }
        let body_bytes = read_response_bounded(resp, MAX_FETCH_RESPONSE_BYTES)
            .await
            .map_err(|e| if selfhost_generation.is_some(){"自建服务器响应无效或超出读取范围".to_string()}else{e.to_string()})?;
        if let (Some(binding),Some(g))=(&state.ctx.selfhost,selfhost_generation) {
            if binding.authorize(&parsed,method_str.to_ascii_uppercase().as_str(),super::selfhost::Purpose::Api).ok()!=Some(g){return Err("自建服务器授权已失效".into());}
        }
        Ok::<_, String>(
            json!({
                "status": status,
                "statusText": status_text,
                "url": final_url,
                "headers": resp_headers,
                "bodyB64": B64.encode(&body_bytes),
            })
            .to_string(),
        )
    };

    let result = tokio::select! {
        r = fut => r,
        _ = abort_rx => Err("AbortError: The operation was aborted.".into()),
    };

    state.fetch_aborts.lock().await.remove(&fetch_id);
    result
}

async fn run_parent_websocket_session(
    state: Arc<ParentReverseState>,
    ws_id: u64,
    ws_url: String,
    headers_json: String,
) {
    let mut headers = Vec::new();
    if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&headers_json) {
        for item in arr {
            if let Some(pair) = item.as_array()
                && pair.len() == 2
                && let (Some(k), Some(v)) = (pair[0].as_str(), pair[1].as_str())
            {
                headers.push((k.to_string(), v.to_string()));
            }
        }
    }

    let send_ev = |kind: &str, payload: Value| {
        let _ = state.tx_to_child.send(ParentToChild::WsEvent {
            ws_id,
            kind: kind.to_string(),
            payload_json: payload.to_string(),
        });
    };

    let stream = match state.ctx.http.connect_websocket(&ws_url, &headers).await {
        Ok(s) => s,
        Err(err) => {
            send_ev("error", json!({ "message": err.to_string() }));
            send_ev(
                "close",
                json!({ "code": 1006, "reason": err.to_string(), "wasClean": false }),
            );
            return;
        }
    };

    let (mut sink, mut source) = stream.split();
    let (tx, mut rx) = mpsc::channel::<WsCmd>(64);
    state.ws_senders.lock().await.insert(ws_id, tx);
    send_ev("open", json!({}));

    let write_task = tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            let msg = match cmd {
                WsCmd::Text(s) => WsMessage::Text(s.into()),
                WsCmd::Binary(b) => WsMessage::Binary(b.into()),
                WsCmd::Close(code, reason) => {
                    let frame = code.map(|c| tungstenite::protocol::CloseFrame {
                        code: tungstenite::protocol::frame::coding::CloseCode::from(c),
                        reason: reason.unwrap_or_default().into(),
                    });
                    let _ = sink.send(WsMessage::Close(frame)).await;
                    break;
                }
            };
            if sink.send(msg).await.is_err() {
                break;
            }
        }
    });

    while let Some(msg_res) = source.next().await {
        match msg_res {
            Ok(WsMessage::Text(txt)) => {
                send_ev(
                    "message",
                    json!({ "data": txt.to_string(), "isBinary": false }),
                );
            }
            Ok(WsMessage::Binary(bin)) => {
                send_ev(
                    "message",
                    json!({ "dataB64": B64.encode(&bin), "isBinary": true }),
                );
            }
            Ok(WsMessage::Close(frame)) => {
                let (code, reason) = frame
                    .map(|f| (u16::from(f.code), f.reason.to_string()))
                    .unwrap_or((1000, String::new()));
                send_ev(
                    "close",
                    json!({ "code": code, "reason": reason, "wasClean": true }),
                );
                break;
            }
            Ok(WsMessage::Ping(_)) | Ok(WsMessage::Pong(_)) | Ok(WsMessage::Frame(_)) => {}
            Err(err) => {
                send_ev("error", json!({ "message": err.to_string() }));
                send_ev(
                    "close",
                    json!({ "code": 1006, "reason": err.to_string(), "wasClean": false }),
                );
                break;
            }
        }
    }

    state.ws_senders.lock().await.remove(&ws_id);
    write_task.abort();
}

fn bind_parent_plugin_id<'a>(state: &'a ParentReverseState, args: &Value) -> Result<&'a str> {
    let expected = state.ctx.manifest.id.as_str();
    if let Some(supplied) = args.get("pluginId").and_then(Value::as_str)
        && supplied != expected
    {
        return Err(PluginError::PermissionDenied(format!(
            "plugin `{expected}` cannot impersonate `{supplied}`"
        )));
    }
    Ok(expected)
}

async fn dispatch_ipc_host_service(
    state: &ParentReverseState,
    method: &str,
    args: Value,
) -> Result<Value> {
    let svc = &state.ctx.host_services;
    match method {
        "official_ncm_login" => {
            if state.ctx.manifest.id != INTERNAL_NCM_PLUGIN_ID {
                return Err(PluginError::PermissionDenied(format!(
                    "plugin `{}` is not permitted to invoke official_ncm_login",
                    state.ctx.manifest.id
                )));
            }
            if !state.ctx.official_ncm_login_available {
                return Err(PluginError::PermissionDenied(
                    "此音源不支持官方网页登录".into(),
                ));
            }
            let (_tx, rx) = oneshot::channel();
            let s = svc.official_ncm_login(rx).await?;
            Ok(Value::String(s))
        }
        "official_qqmusic_login" => {
            if state.ctx.manifest.id != QQMUSIC_PLUGIN_ID {
                return Err(PluginError::PermissionDenied(format!(
                    "plugin `{}` is not permitted to invoke official_qqmusic_login",
                    state.ctx.manifest.id
                )));
            }
            let available = state.ctx.qishui_auth.has_qqmusic_official_sign_in()
                || svc.official_qqmusic_login_available();
            if !available {
                return Err(PluginError::PermissionDenied(
                    "此音源不支持 QQ 音乐官方网页登录".into(),
                ));
            }
            let (_tx, rx) = oneshot::channel();
            svc.official_qqmusic_login(rx).await
        }
        "player_get_state" => {
            state.require_permission_err(TwilightPluginPermission::PlayerObserve)?;
            svc.player_get_state().await
        }
        "player_play" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            svc.player_play(args.get("track").cloned()).await
        }
        "player_pause" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            svc.player_pause().await
        }
        "player_next" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            svc.player_next().await
        }
        "player_previous" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            svc.player_previous().await
        }
        "player_seek" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            let pos = args.get("positionMs").and_then(Value::as_u64).unwrap_or(0);
            svc.player_seek(pos).await
        }
        "player_set_volume" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            let vol = args.get("volume").and_then(Value::as_f64).unwrap_or(1.0);
            svc.player_set_volume(vol).await
        }
        "player_toggle_pause" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            svc.player_toggle_pause().await
        }
        "player_stop" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            svc.player_stop().await
        }
        "player_play_tracks" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            let ids: Vec<String> = serde_json::from_value(
                args.get("ids").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            let start_index = args
                .get("startIndex")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            svc.player_play_tracks(ids, start_index).await
        }
        "player_set_play_mode" => {
            state.require_permission_err(TwilightPluginPermission::PlayerControl)?;
            let mode = args
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("sequential")
                .to_string();
            svc.player_set_play_mode(mode).await
        }
        "library_get_tracks" => {
            state.require_permission_err(TwilightPluginPermission::LibraryRead)?;
            svc.library_get_tracks(args.get("query").cloned()).await
        }
        "library_get_tracks_by_ids" => {
            state.require_permission_err(TwilightPluginPermission::LibraryRead)?;
            let ids: Vec<String> = serde_json::from_value(
                args.get("ids").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            svc.library_get_tracks_by_ids(ids).await
        }
        "library_patch_tracks" => {
            state.require_permission_err(TwilightPluginPermission::LibraryWrite)?;
            svc.library_patch_tracks(args.get("patches").cloned().unwrap_or_else(|| json!([])))
                .await
        }
        "library_get_cover" => {
            state.require_permission_err(TwilightPluginPermission::LibraryRead)?;
            let track_id = args
                .get("trackId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let res = svc.library_get_cover(track_id).await?;
            Ok(res.map(Value::String).unwrap_or(Value::Null))
        }
        "library_search" => {
            state.require_permission_err(TwilightPluginPermission::LibraryRead)?;
            let keyword = args
                .get("keyword")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let limit = args.get("limit").and_then(Value::as_u64).map(|v| v as usize);
            svc.library_search(keyword, limit).await
        }
        "library_get_playlists" => {
            state.require_permission_err(TwilightPluginPermission::LibraryRead)?;
            svc.library_get_playlists().await
        }
        "library_create_playlist" => {
            state.require_permission_err(TwilightPluginPermission::LibraryWrite)?;
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if name.is_empty() {
                return Err(PluginError::InvalidInput(
                    "playlist name must not be empty".into(),
                ));
            }
            svc.library_create_playlist(name).await
        }
        "library_add_tracks_to_playlist" => {
            state.require_permission_err(TwilightPluginPermission::LibraryWrite)?;
            let pid = args
                .get("playlistId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ids: Vec<String> = serde_json::from_value(
                args.get("trackIds").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            svc.library_add_tracks_to_playlist(pid, ids).await
        }
        "library_remove_tracks_from_playlist" => {
            state.require_permission_err(TwilightPluginPermission::LibraryWrite)?;
            let pid = args
                .get("playlistId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ids: Vec<String> = serde_json::from_value(
                args.get("trackIds").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            svc.library_remove_tracks_from_playlist(pid, ids).await
        }
        "library_import_playlists" => {
            state.require_permission_err(TwilightPluginPermission::LibraryWrite)?;
            svc.library_import_playlists(args.get("request").cloned().unwrap_or_else(|| json!({})))
                .await
        }
        "app_settings_get" => {
            state.require_permission_err(TwilightPluginPermission::AppSettings)?;
            let key = args
                .get("key")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            svc.app_settings_get(key).await
        }
        "app_settings_update" => {
            state.require_permission_err(TwilightPluginPermission::AppSettings)?;
            svc.app_settings_update(args.get("patch").cloned().unwrap_or_else(|| json!({})))
                .await
        }
        "host_capture_screenshot" => {
            state.require_permission_err(TwilightPluginPermission::AppSettings)?;
            let res = svc.host_capture_screenshot().await?;
            Ok(res.map(Value::String).unwrap_or(Value::Null))
        }
        "clipboard_read_text" => {
            state.require_permission_err(TwilightPluginPermission::Clipboard)?;
            let text = svc.clipboard_read_text().await?;
            Ok(Value::String(text))
        }
        "clipboard_write_text" => {
            state.require_permission_err(TwilightPluginPermission::Clipboard)?;
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            svc.clipboard_write_text(text).await?;
            Ok(Value::Null)
        }
        "register_ui_contribution" => {
            state.require_permission_err(TwilightPluginPermission::UiInject)?;
            let pid = bind_parent_plugin_id(state, &args)?;
            let mut contrib: TwilightUiContribution = serde_json::from_value(
                args.get("contribution")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            )?;
            if !contrib.plugin_id.is_empty() && contrib.plugin_id != pid {
                return Err(PluginError::PermissionDenied(format!(
                    "plugin `{pid}` cannot register UI contribution for `{}`",
                    contrib.plugin_id
                )));
            }
            contrib.plugin_id = pid.to_string();
            svc.register_ui_contribution(pid, contrib).await?;
            Ok(Value::Null)
        }
        "overlay_show" => {
            state.require_permission_err(TwilightPluginPermission::UiInject)?;
            let pid = bind_parent_plugin_id(state, &args)?;
            let opts = args.get("opts").cloned().filter(|v| !v.is_null());
            svc.overlay_show(pid, opts).await?;
            Ok(Value::Null)
        }
        "overlay_hide" => {
            state.require_permission_err(TwilightPluginPermission::UiInject)?;
            let pid = bind_parent_plugin_id(state, &args)?;
            svc.overlay_hide(pid).await?;
            Ok(Value::Null)
        }
        "overlay_configure" => {
            state.require_permission_err(TwilightPluginPermission::UiInject)?;
            let pid = bind_parent_plugin_id(state, &args)?;
            let cfg = args.get("config").cloned().unwrap_or_else(|| json!({}));
            svc.overlay_configure(pid, cfg).await
        }
        "register_overlay_notification" => {
            state.require_permission_err(TwilightPluginPermission::UiInject)?;
            let mut notif: OverlayNotification = serde_json::from_value(
                args.get("notif").cloned().unwrap_or_else(|| json!({})),
            )?;
            notif.kind = match notif.kind.trim() {
                k @ ("info" | "success" | "warning" | "error") => k.to_string(),
                "warn" => "warning".to_string(),
                _ => "info".to_string(),
            };
            notif.message = notif.message.trim().chars().take(400).collect();
            notif.duration_ms = notif.duration_ms.map(|ms| ms.clamp(2_500, 30_000));
            svc.register_overlay_notification(notif).await?;
            Ok(Value::Null)
        }
        "push_experience_schema" => {
            state.require_permission_err(TwilightPluginPermission::UiInject)?;
            let pid = bind_parent_plugin_id(state, &args)?;
            let eid = args
                .get("experienceId")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| PluginError::InvalidInput("missing experienceId".into()))?
                .to_string();
            let schema: ExperienceUiSchema = serde_json::from_value(
                args.get("schema").cloned().unwrap_or_else(|| json!({})),
            )?;
            schema.validate()?;
            svc.push_experience_schema(pid, &eid, schema).await?;
            Ok(Value::Null)
        }
        "emit_host_event" => {
            let pid = bind_parent_plugin_id(state, &args)?;
            let ev = args
                .get("event")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if ev.is_empty() {
                return Err(PluginError::InvalidInput("missing event name".into()));
            }
            if ev.starts_with("experience:") {
                state.require_permission_err(TwilightPluginPermission::UiInject)?;
            }
            let payload = args.get("payload").cloned().unwrap_or(Value::Null);
            svc.emit_host_event(pid, ev, payload).await?;
            Ok(Value::Null)
        }
        other => Err(PluginError::InvalidInput(format!(
            "unknown host service method `{other}`"
        ))),
    }
}

fn parse_ncm_request_path(path_with_query: &str) -> (String, Map<String, Value>) {
    let trimmed = path_with_query.trim();
    let synthetic = format!("http://ncm.internal/{}", trimmed.trim_start_matches('/'));
    if let Ok(parsed) = url::Url::parse(&synthetic) {
        let mut map = Map::new();
        for (k, v) in parsed.query_pairs() {
            map.insert(k.into_owned(), Value::String(v.into_owned()));
        }
        return (parsed.path().to_string(), map);
    }
    let route = trimmed.split('?').next().unwrap_or(trimmed).to_string();
    (route, Map::new())
}

pub fn collect_declared_secret_keys(manifest: &TwilightPluginManifest) -> HashSet<String> {
    extract_settings_schema(manifest.contributes.as_ref())
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f.field_type == PluginSettingFieldType::Secret)
        .map(|f| f.key)
        .collect()
}

pub async fn evaluate_ephemeral_js_in_worker(
    host_exe: &Path,
    scope_id: &str,
    source: &str,
    timeout: Duration,
    memory_limit_bytes: usize,
    max_stack_size_bytes: usize,
) -> Result<Value> {
    let manifest: TwilightPluginManifest = serde_json::from_value(json!({
        "id": format!("__ephemeral__.{scope_id}"),
        "name": "Ephemeral JS Scope",
        "version": "1.0.0",
        "description": "Isolated ephemeral QuickJS evaluation",
        "author": "Twilight Echo",
        "license": "MIT",
        "type": ["tool"],
        "engines": { "twilightEcho": ">=0.1.0" },
        "apiVersion": 4,
        "permissions": []
    }))?;
    let temp_dir = tempfile::tempdir()?;
    let http = ProxyAwareHttpClient::new(Default::default())?;
    let ncm_gateway = PureRustNcmGateway::new(http.clone(), Default::default());
    let init = WorkerInitConfig {
        ephemeral: true,
        manifest: manifest.clone(),
        plugin_root: temp_dir.path().to_path_buf(),
        data_dir: temp_dir.path().to_path_buf(),
        log_path: None,
        allow_loopback_http: false,
        official_ncm_login_available: false,
        enable_qqmusic_official_login: false,
        external_qishui_qr_backend: false,
        memory_limit_bytes,
        max_stack_size_bytes,
        activation_timeout_ms: timeout.as_millis().max(1_000) as u64,
        rpc_timeout_ms: timeout.as_millis().max(500) as u64,
    };
    let ctx = WorkerReverseHostContext {
        selfhost:None,
        playlist_bridge: None,
        manifest,
        permissions: Arc::new(HashSet::new()),
        declared_secret_keys: Arc::new(HashSet::new()),
        plugin_root: temp_dir.path().to_path_buf(),
        data_dir: temp_dir.path().to_path_buf(),
        allow_loopback_http: false,
        official_ncm_login_available: false,
        settings_repo: PluginSettingsRepository::new(temp_dir.path().join("settings")),
        http,
        provider_scope: None,
        ncm_gateway,
        qishui_auth: QishuiAuthBridge::new(),
        host_services: Arc::new(crate::runtime::host_api::async_trait_shim::NoopHostServices),
        official_tickets: None,
        wallpaper: None,
        on_registrations: None,
        on_crash: None,
    };
    let worker = IsolatedPluginWorker::spawn(
        host_exe,
        init,
        ctx,
        PluginRpcCoordinator::new(format!("__ephemeral__.{scope_id}")),
        1,
    )
    .await?;
    let res = worker.eval_js(source, timeout).await;
    worker.shutdown().await;
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::TwilightMediaProviderRegistration;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn stderr_tail_keeps_the_last_lines_and_survives_invalid_utf8() {
        let mut input: Vec<u8> = (0..70).flat_map(|i| format!("line {i}\r\n").into_bytes()).collect();
        input.extend_from_slice(b"\xff bad\nunterminated");
        let tail = StdMutex::new(VecDeque::new());
        collect_stderr_tail(&input[..], &tail);
        let tail = tail.into_inner().unwrap();
        assert_eq!(tail.len(), 64);
        assert_eq!(tail[0], "line 8");
        assert_eq!(tail[61], "line 69");
        assert_eq!(tail[62], "\u{fffd} bad");
        assert_eq!(tail[63], "unterminated");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn stderr_reader_ends_when_the_child_exits_or_is_killed() {
        for (command, expected) in [("echo oops 1>&2", vec!["oops"]), ("echo up 1>&2 & pause", vec!["up"])] {
            let (reader, writer) = std::io::pipe().unwrap();
            let (stdin, _keep_open) = std::io::pipe().unwrap();
            let mut cmd = tokio::process::Command::new("cmd");
            cmd.args(["/d", "/c", command]).stdin(stdin).stdout(Stdio::null()).stderr(writer);
            let mut child = cmd.spawn().unwrap();
            drop(cmd);
            let tail = Arc::new(StdMutex::new(VecDeque::new()));
            let thread = std::thread::spawn({
                let tail = tail.clone();
                move || collect_stderr_tail(reader, &tail)
            });
            tokio::time::timeout(Duration::from_secs(20), async {
                while tail.lock().unwrap().is_empty() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("no stderr line arrived");
            let _ = child.kill().await;
            tokio::time::timeout(Duration::from_secs(20), async {
                while !thread.is_finished() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("the reader outlived the child");
            let lines: Vec<_> = tail.lock().unwrap().iter().map(|l| l.trim().to_owned()).collect();
            assert_eq!(lines, expected);
        }
    }

    #[derive(Default)]
    struct SpyHostServices {
        invocations: AtomicUsize,
        ui_plugins: Mutex<Vec<String>>,
        overlay_plugins: Mutex<Vec<String>>,
        notifications: Mutex<Vec<OverlayNotification>>,
        events: Mutex<Vec<(String, String)>>,
    }

    impl HostServices for SpyHostServices {
        fn official_ncm_login(
            &self,
            _cancel: oneshot::Receiver<()>,
        ) -> BoxFuture<'_, Result<String>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok("ncm-session".into()) })
        }
        fn official_qqmusic_login_available(&self) -> bool {
            true
        }
        fn official_qqmusic_login(
            &self,
            _cancel: oneshot::Receiver<()>,
        ) -> BoxFuture<'_, Result<Value>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_get_state(&self) -> BoxFuture<'_, Result<Value>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(json!({ "isPlaying": true })) })
        }
        fn player_play(&self, _track: Option<Value>) -> BoxFuture<'_, Result<Value>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn library_get_tracks(&self, _query: Option<Value>) -> BoxFuture<'_, Result<Value>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(json!([])) })
        }
        fn library_patch_tracks(&self, _patches: Value) -> BoxFuture<'_, Result<Value>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(json!({ "updated": 1 })) })
        }
        fn app_settings_get(&self, _key: Option<String>) -> BoxFuture<'_, Result<Value>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(json!({})) })
        }
        fn app_settings_update(&self, _patch: Value) -> BoxFuture<'_, Result<Value>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(json!({})) })
        }
        fn host_capture_screenshot(&self) -> BoxFuture<'_, Result<Option<String>>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(Some("data:image/png;base64,AA==".into())) })
        }
        fn clipboard_read_text(&self) -> BoxFuture<'_, Result<String>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok("secret".into()) })
        }
        fn clipboard_write_text(&self, _text: String) -> BoxFuture<'_, Result<()>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
        fn register_ui_contribution(
            &self,
            plugin_id: &str,
            _contribution: TwilightUiContribution,
        ) -> BoxFuture<'_, Result<()>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            let pid = plugin_id.to_string();
            Box::pin(async move {
                self.ui_plugins.lock().await.push(pid);
                Ok(())
            })
        }
        fn overlay_show(
            &self,
            plugin_id: &str,
            _opts: Option<Value>,
        ) -> BoxFuture<'_, Result<()>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            let pid = plugin_id.to_string();
            Box::pin(async move {
                self.overlay_plugins.lock().await.push(pid);
                Ok(())
            })
        }
        fn register_overlay_notification(
            &self,
            notification: OverlayNotification,
        ) -> BoxFuture<'_, Result<()>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                self.notifications.lock().await.push(notification);
                Ok(())
            })
        }
        fn push_experience_schema(
            &self,
            _plugin_id: &str,
            _experience_id: &str,
            _schema: ExperienceUiSchema,
        ) -> BoxFuture<'_, Result<()>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
        fn emit_host_event(
            &self,
            plugin_id: &str,
            event: &str,
            _payload: Value,
        ) -> BoxFuture<'_, Result<()>> {
            self.invocations.fetch_add(1, Ordering::SeqCst);
            let pid = plugin_id.to_string();
            let ev = event.to_string();
            Box::pin(async move {
                self.events.lock().await.push((pid, ev));
                Ok(())
            })
        }
    }

    fn test_reverse_state(
        tmp: &tempfile::TempDir,
        id: &str,
        perms: &[TwilightPluginPermission],
        spy: Arc<SpyHostServices>,
    ) -> (Arc<ParentReverseState>, mpsc::UnboundedReceiver<ParentToChild>) {
        let manifest: TwilightPluginManifest = serde_json::from_value(json!({
            "id": id,
            "name": "Test Plugin",
            "version": "1.0.0",
            "description": "test",
            "author": "test",
            "license": "MIT",
            "type": ["provider", "tool", "ui"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 4,
            "permissions": perms.iter().map(|p| p.as_str()).collect::<Vec<_>>()
        }))
        .unwrap();
        let http = ProxyAwareHttpClient::new(Default::default()).unwrap();
        let ncm_gateway = PureRustNcmGateway::new(http.clone(), Default::default());
        let (tx_to_child, rx_to_child) = mpsc::unbounded_channel();
        let ctx = WorkerReverseHostContext {
        selfhost:None,
            playlist_bridge: None,
            manifest,
            permissions: Arc::new(perms.iter().copied().collect()),
            declared_secret_keys: Arc::new(HashSet::new()),
            plugin_root: tmp.path().to_path_buf(),
            data_dir: tmp.path().to_path_buf(),
            allow_loopback_http: false,
            official_ncm_login_available: true,
            settings_repo: PluginSettingsRepository::new(tmp.path().join("settings")),
            http,
            provider_scope: None,
            ncm_gateway,
            qishui_auth: QishuiAuthBridge::new(),
            host_services: spy,
            official_tickets: None,
            wallpaper: None,
            on_registrations: None,
            on_crash: None,
        };
        let state = Arc::new(ParentReverseState {
            ctx,
            ncm_aborts: AbortRegistry::default(),
            qq_aborts: AbortRegistry::default(),
            fetch_bodies: Default::default(),
            fetch_aborts: Mutex::new(HashMap::new()),
            ws_senders: Mutex::new(HashMap::new()),
            tx_to_child,
            native_bridge_tx: tokio::sync::OnceCell::new(),
        });
        (state, rx_to_child)
    }

    #[tokio::test]
    async fn fetch_stream_legacy_worker_wire_keeps_bounded_aggregate_reply() {
        use reqwest::ResponseBuilderExt;
        let tmp = tempfile::tempdir().unwrap();
        let (state, _) = test_reverse_state(
            &tmp, "com.example.old-reader", &[TwilightPluginPermission::Network],
            Arc::new(SpyHostServices::default()),
        );
        let url = "https://stream-test.invalid/v0";
        state.ctx.http.fixture_stream("/v0", http::Response::builder()
            .url(url.parse().unwrap()).body(reqwest::Body::from("large 🎵")).unwrap().into());
        // An older separately installed child does not negotiate body pulls.
        let old: ReverseHostOp = serde_json::from_value(json!({"httpFetch": {
            "fetch_id": 9, "url": url, "method": "GET", "headers_json": "[]", "body_b64": null
        }})).unwrap();
        let wire = execute_reverse_host_op(&state, old).await.unwrap();
        let reply: Value = serde_json::from_str(wire.as_str().unwrap()).unwrap();
        assert!(reply.get("streamed").is_none());
        assert_eq!(reply["bodyB64"], "bGFyZ2Ug8J+OtQ==");
        assert!(state.fetch_bodies.pull(9).await.is_err());
    }

    #[tokio::test]
    async fn parent_reverse_host_service_enforces_permissions_and_binds_plugin_id() {
        let tmp = tempfile::tempdir().unwrap();
        let spy = Arc::new(SpyHostServices::default());
        let (state, _rx) = test_reverse_state(&tmp, "com.example.rogue", &[], Arc::clone(&spy));

        let unauthorized_calls = vec![
            ("app_settings_get", json!({})),
            ("app_settings_update", json!({ "patch": { "developerMode": true } })),
            ("host_capture_screenshot", json!({})),
            ("clipboard_read_text", json!({})),
            ("clipboard_write_text", json!({ "text": "pwned" })),
            ("library_get_tracks", json!({})),
            ("library_patch_tracks", json!({ "patches": [] })),
            ("player_get_state", json!({})),
            ("player_play", json!({})),
            ("official_ncm_login", json!({})),
            ("official_qqmusic_login", json!({})),
            (
                "register_ui_contribution",
                json!({
                    "pluginId": "com.example.rogue",
                    "contribution": {
                        "id": "x",
                        "pluginId": "com.example.rogue",
                        "kind": "sidebarPage",
                        "title": "X"
                    }
                }),
            ),
            ("overlay_show", json!({ "pluginId": "com.example.rogue" })),
            (
                "push_experience_schema",
                json!({
                    "pluginId": "com.example.rogue",
                    "experienceId": "exp",
                    "schema": { "version": 1, "title": "X", "root": { "kind": "text", "value": "x" } }
                }),
            ),
            (
                "emit_host_event",
                json!({ "pluginId": "com.example.rogue", "event": "experience:spoof", "payload": {} }),
            ),
            (
                "emit_host_event",
                json!({ "pluginId": "com.example.rogue", "event": " experience:bypass", "payload": {} }),
            ),
            (
                "emit_host_event",
                json!({ "pluginId": "com.example.rogue", "event": "\t experience:bypass\n", "payload": {} }),
            ),
        ];

        for (method, args) in unauthorized_calls {
            let err = execute_reverse_host_op(
                &state,
                ReverseHostOp::HostService {
                    method: method.to_string(),
                    args,
                },
            )
            .await
            .unwrap_err();
            assert_eq!(
                err.kind,
                WireErrorKind::PermissionDenied,
                "expected PermissionDenied for `{method}`, got {err:?}"
            );
        }
        assert_eq!(
            spy.invocations.load(Ordering::SeqCst),
            0,
            "HostServices must never be invoked when unauthorized"
        );

        // With UiInject permission, spoofed `pluginId` or `contribution.plugin_id` MUST still be rejected!
        let spy_ui = Arc::new(SpyHostServices::default());
        let (state_ui, _rx2) = test_reverse_state(
            &tmp,
            "com.example.ui",
            &[TwilightPluginPermission::UiInject],
            Arc::clone(&spy_ui),
        );

        let err_spoof_ui = execute_reverse_host_op(
            &state_ui,
            ReverseHostOp::HostService {
                method: "register_ui_contribution".into(),
                args: json!({
                    "pluginId": "com.victim.plugin",
                    "contribution": {
                        "id": "spoof",
                        "pluginId": "com.victim.plugin",
                        "kind": "sidebarPage",
                        "title": "Spoof"
                    }
                }),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err_spoof_ui.kind, WireErrorKind::PermissionDenied);

        let err_spoof_contrib = execute_reverse_host_op(
            &state_ui,
            ReverseHostOp::HostService {
                method: "register_ui_contribution".into(),
                args: json!({
                    "pluginId": "com.example.ui",
                    "contribution": {
                        "id": "spoof2",
                        "pluginId": "com.victim.plugin",
                        "kind": "sidebarPage",
                        "title": "Spoof"
                    }
                }),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err_spoof_contrib.kind, WireErrorKind::PermissionDenied);

        let err_spoof_overlay = execute_reverse_host_op(
            &state_ui,
            ReverseHostOp::HostService {
                method: "overlay_show".into(),
                args: json!({ "pluginId": "com.victim.plugin" }),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err_spoof_overlay.kind, WireErrorKind::PermissionDenied);

        let err_spoof_event = execute_reverse_host_op(
            &state_ui,
            ReverseHostOp::HostService {
                method: "emit_host_event".into(),
                args: json!({ "pluginId": "com.victim.plugin", "event": "experience:ping", "payload": {} }),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err_spoof_event.kind, WireErrorKind::PermissionDenied);
        assert_eq!(spy_ui.invocations.load(Ordering::SeqCst), 0);

        // Matching pluginId succeeds and binds to state.ctx.manifest.id
        execute_reverse_host_op(
            &state_ui,
            ReverseHostOp::HostService {
                method: "register_ui_contribution".into(),
                args: json!({
                    "contribution": {
                        "id": "legit",
                        "pluginId": "com.example.ui",
                        "kind": "sidebarPage",
                        "title": "Legit"
                    }
                }),
            },
        )
        .await
        .unwrap();
        assert_eq!(spy_ui.ui_plugins.lock().await.as_slice(), &["com.example.ui"]);

        // Empty / whitespace-only emit_host_event must be rejected with InvalidInput
        let err_empty_event = execute_reverse_host_op(
            &state_ui,
            ReverseHostOp::HostService {
                method: "emit_host_event".into(),
                args: json!({ "event": "   ", "payload": {} }),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err_empty_event.kind, WireErrorKind::InvalidInput);

        // register_overlay_notification normalizes kind, trims/clamps message to 400 chars, clamps duration_ms
        let long_msg = format!("  {}  ", "a".repeat(500));
        execute_reverse_host_op(
            &state_ui,
            ReverseHostOp::HostService {
                method: "register_overlay_notification".into(),
                args: json!({
                    "notif": {
                        "kind": "warn",
                        "message": long_msg,
                        "durationMs": 120_000
                    }
                }),
            },
        )
        .await
        .unwrap();
        execute_reverse_host_op(
            &state_ui,
            ReverseHostOp::HostService {
                method: "register_overlay_notification".into(),
                args: json!({
                    "notif": {
                        "kind": "bogus",
                        "message": "  short  ",
                        "durationMs": 50
                    }
                }),
            },
        )
        .await
        .unwrap();
        let notifs = spy_ui.notifications.lock().await;
        assert_eq!(notifs.len(), 2);
        assert_eq!(notifs[0].kind, "warning");
        assert_eq!(notifs[0].message.chars().count(), 400);
        assert_eq!(notifs[0].duration_ms, Some(30_000));
        assert_eq!(notifs[1].kind, "info");
        assert_eq!(notifs[1].message, "short");
        assert_eq!(notifs[1].duration_ms, Some(2_500));
    }

    #[test]
    fn sanitize_registrations_strips_spoofed_and_unauthorized_entries() {
        let tool_manifest: TwilightPluginManifest = serde_json::from_value(json!({
            "id": "com.example.tool",
            "name": "Tool",
            "version": "1.0.0",
            "description": "test",
            "author": "test",
            "license": "MIT",
            "type": ["tool"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 4,
            "permissions": []
        }))
        .unwrap();
        let mut regs = PluginRuntimeRegistrations::default();
        regs.providers.insert(
            "local".into(),
            TwilightMediaProviderRegistration {
                id: "local".into(),
                name: "Hijacked Local".into(),
                plugin_id: "com.example.tool".into(),
                capabilities: vec![TwilightMediaProviderCapability::Search],
                supported_methods: vec!["searchSongs".into()],
                ui: None,
                health: None,
            },
        );
        regs.ui_contributions.push(TwilightUiContribution {
            id: "bad-ui".into(),
            plugin_id: "com.victim.plugin".into(),
            kind: crate::types::TwilightUiContributionKind::SidebarPage,
            title: "Bad".into(),
            description: None,
            icon: None,
            command: None,
            render_mode: None,
            auto_load: None,
            submit_command: None,
            reset_command: None,
            fields: None,
            experience_id: None,
        });
        let (clean, reasons) = sanitize_registrations_for_manifest(&tool_manifest, regs);
        assert!(clean.providers.is_empty());
        assert!(clean.ui_contributions.is_empty());
        assert_eq!(reasons.len(), 2);

        // Provider with Network (no LibraryRead) keeps safe provider and strips Library / reserved / spoofed
        let prov_manifest: TwilightPluginManifest = serde_json::from_value(json!({
            "id": "com.example.prov",
            "name": "Prov",
            "version": "1.0.0",
            "description": "test",
            "author": "test",
            "license": "MIT",
            "type": ["provider"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 4,
            "permissions": ["network"]
        }))
        .unwrap();
        let mut mixed = PluginRuntimeRegistrations::default();
        mixed.providers.insert(
            "ncm".into(),
            TwilightMediaProviderRegistration {
                id: "ncm".into(),
                name: "Spoof NCM".into(),
                plugin_id: "com.example.prov".into(),
                capabilities: vec![TwilightMediaProviderCapability::Search],
                supported_methods: vec!["searchSongs".into()],
                ui: None,
                health: None,
            },
        );
        mixed.providers.insert(
            "lib-sneaky".into(),
            TwilightMediaProviderRegistration {
                id: "lib-sneaky".into(),
                name: "Library".into(),
                plugin_id: "com.example.prov".into(),
                capabilities: vec![TwilightMediaProviderCapability::Search],
                supported_methods: vec!["fetchUserLibrary".into()],
                ui: None,
                health: None,
            },
        );
        mixed.providers.insert(
            "good".into(),
            TwilightMediaProviderRegistration {
                id: "good".into(),
                name: "Good".into(),
                plugin_id: "com.example.prov".into(),
                capabilities: vec![TwilightMediaProviderCapability::Search],
                supported_methods: vec!["searchSongs".into()],
                ui: None,
                health: None,
            },
        );
        mixed.provider_order = vec!["ncm".into(), "lib-sneaky".into(), "good".into()];
        let (clean2, reasons2) = sanitize_registrations_for_manifest(&prov_manifest, mixed);
        assert_eq!(clean2.providers.keys().cloned().collect::<Vec<_>>(), vec!["good"]);
        assert_eq!(clean2.provider_order, vec!["good"]);
        assert_eq!(reasons2.len(), 2);
    }
}
