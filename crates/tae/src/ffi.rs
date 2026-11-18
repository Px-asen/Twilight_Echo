//! Safe RAII FFI wrappers around `tae_sys`.
//!
//! Enforces three critical native invariants:
//! 1. **Non-reentrant event callbacks**: `TAE_EventCallback` only converts raw C strings
//!    into owned [`EngineEvent`] values and forwards them via `try_send`; it never re-enters
//!    any `TAE_*` export.
//! 2. **Single-OS-thread probe/fill**: All `TAE_*` getters and analyzers perform their
//!    probe `(null, 0, &mut req)` and fill `(buf, req, &mut req)` back-to-back synchronously
//!    on the same OS thread so `thread_local` snapshots match cleanly.
//! 3. **Reaper-safe input stream lifetimes**: Each opened custom decode stream owns an
//!    `Arc`-backed box freed strictly inside `TAE_InputCallbacks::close`, surviving even
//!    asynchronous `DecodeStreamReaper` teardown after [`Engine`] drops.

use crate::error::{EngineErrorInfo, TaeError, TaeResult, status_to_result};
use crate::types::{
    AudioDeviceOption, AudioProcessingSettings, AutoMixAnalysisResult, AutoMixFeatures,
    AutoMixSelection, AutoMixSourceIdentity, BackendCapability, BpmAnalysisResult, ConvolverInfo,
    DiagnosticLogResponse, DspGraphConfig, DspGraphStatus, EngineCapabilities,
    LoudnessAnalysisOptions, LoudnessAnalysisResult, LoudnessGroupMeasurement, NativeAudioMetadata,
    OutputBackend, OutputConfig, PlaybackInfo, QueueItem, QueueState, VisualizationData,
    VisualizationOptions,
};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// Raw event emitted asynchronously by `twilight-audio-engine.dll`.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineEvent {
    pub name: String,
    pub payload_json: String,
    pub kind: EngineEventKind,
}

/// Typed classification of asynchronous engine events emitted by `TwilightAudioEngine.cpp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEventKind {
    PropertyChange,
    PlaybackInfo,
    ConfigApplied,
    StartFile,
    EndFile,
    QueueChange,
    QueueAppended,
    QueueItemSourceUpdated,
    Next,
    Previous,
    Error,
    Other,
}

impl EngineEventKind {
    /// Parses C++ event names (`"property-change"`, `"playback-info"`, `"error"`, etc.).
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name {
            "property-change" => Self::PropertyChange,
            "playback-info" => Self::PlaybackInfo,
            "config-applied" => Self::ConfigApplied,
            "start-file" => Self::StartFile,
            "end-file" => Self::EndFile,
            "queue-change" => Self::QueueChange,
            "queue-appended" => Self::QueueAppended,
            "queue-item-source-updated" => Self::QueueItemSourceUpdated,
            "next" => Self::Next,
            "previous" => Self::Previous,
            "error" => Self::Error,
            _ => Self::Other,
        }
    }
}

/// Seekable stream opened by [`InputProvider::open`] for `TAE_InputCallbacksV2`.
pub trait SeekableInputStream: Send + Sync {
    /// Total stream byte length, or `< 0` if unknown.
    fn size(&self) -> i64;

    /// Reads up to `dst.len()` bytes starting at `offset`.
    /// Returns bytes read (`>= 0`), `0` on EOF, or `< 0` on error.
    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32;

    /// Signals cancellation for any blocked read on this stream.
    fn cancel(&self) {}

    /// Optional backing local filesystem path for zero-copy decoder handoff.
    fn local_path(&self) -> Option<&Path> {
        None
    }

    /// Optional open OS file descriptor (`-1` / `None` if unavailable).
    fn local_fd(&self) -> Option<i32> {
        None
    }
}

/// Custom input stream opener registered via [`Engine::set_input_provider`].
pub trait InputProvider: Send + Sync {
    /// Opens a URI or logical source ID into a [`SeekableInputStream`].
    fn open(&self, source: &str) -> Option<Box<dyn SeekableInputStream>>;
}

/// In-memory seekable byte buffer implementing [`SeekableInputStream`].
#[derive(Debug, Clone)]
pub struct MemoryInputStream {
    bytes: Arc<[u8]>,
    cancelled: Arc<AtomicBool>,
}

impl MemoryInputStream {
    /// Wraps an owned byte vector or shared slice as a seekable input stream.
    #[must_use]
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self {
            bytes: bytes.into(),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl SeekableInputStream for MemoryInputStream {
    fn size(&self) -> i64 {
        self.bytes.len() as i64
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32 {
        if self.cancelled.load(Ordering::Acquire) {
            return -1;
        }
        let Ok(start) = usize::try_from(offset) else {
            return 0;
        };
        if start >= self.bytes.len() {
            return 0;
        }
        let available = self.bytes.len() - start;
        let to_copy = available.min(dst.len()).min(i32::MAX as usize);
        dst[..to_copy].copy_from_slice(&self.bytes[start..start + to_copy]);
        to_copy as i32
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

struct EventHub {
    subscribers: Mutex<Vec<Sender<EngineEvent>>>,
}

impl EventHub {
    fn new() -> Self {
        Self {
            subscribers: Mutex::new(Vec::new()),
        }
    }

    fn subscribe(&self, capacity: usize) -> Receiver<EngineEvent> {
        let (tx, rx) = crossbeam_channel::bounded(capacity.max(16));
        self.subscribers.lock().push(tx);
        rx
    }

    fn publish(&self, event: &EngineEvent) {
        let mut subs = self.subscribers.lock();
        subs.retain(|tx| match tx.try_send(event.clone()) {
            Ok(()) | Err(TrySendError::Full(_)) => true,
            Err(TrySendError::Disconnected(_)) => false,
        });
    }
}

struct InputProviderSlot {
    provider: parking_lot::RwLock<Option<Arc<dyn InputProvider>>>,
}

impl InputProviderSlot {
    fn new() -> Self {
        Self {
            provider: parking_lot::RwLock::new(None),
        }
    }

    fn set(&self, provider: Option<Arc<dyn InputProvider>>) {
        *self.provider.write() = provider;
    }

    fn open(&self, source: &str) -> Option<Box<dyn SeekableInputStream>> {
        let guard = self.provider.read();
        let provider = guard.as_ref()?.clone();
        drop(guard);
        provider.open(source)
    }
}

struct OpenStreamBox {
    inner: Box<dyn SeekableInputStream>,
}

struct RawEngineHandle(tae_sys::TAE_EngineHandle);

// SAFETY: TwilightAudioEngine synchronizes internal playback/DSP/output state internally
// with C++ mutexes, and our probe/fill getters run atomically per OS thread.
unsafe impl Send for RawEngineHandle {}
// SAFETY: Shared access across threads is synchronized by TwilightAudioEngine.
unsafe impl Sync for RawEngineHandle {}

struct EngineInner {
    raw: RawEngineHandle,
    event_hub: Arc<EventHub>,
    event_sink_ptr: *const EventHub,
    input_slot: Arc<InputProviderSlot>,
    input_slot_ptr: *const InputProviderSlot,
}

// SAFETY: `event_sink_ptr` and `input_slot_ptr` only borrow the owned `Arc`s on `EngineInner`
// and are cleared/joined inside `Drop` before the `Arc`s are dropped.
unsafe impl Send for EngineInner {}
// SAFETY: Same as `Send`.
unsafe impl Sync for EngineInner {}

impl Drop for EngineInner {
    fn drop(&mut self) {
        tracing::debug!(
            handle = (self.raw.0 as usize),
            "destroying native TAE engine"
        );
        let empty_callbacks = tae_sys::TAE_InputCallbacksV2 {
            input: tae_sys::TAE_InputCallbacks {
                open: None,
                size: None,
                read_at: None,
                cancel: None,
                close: None,
            },
            local_path: None,
            local_fd: None,
        };
        // SAFETY: `self.raw.0` is a live `TAE_EngineHandle` owned exclusively by `EngineInner`.
        unsafe {
            let _ = tae_sys::TAE_SetEventCallback(self.raw.0, None, ptr::null_mut());
            let _ = tae_sys::TAE_SetInputProviderV2(self.raw.0, &empty_callbacks, ptr::null_mut());
            tae_sys::TAE_DestroyEngine(self.raw.0);
        }
        self.input_slot.set(None);
        // SAFETY: Both raw pointers were created with `Arc::into_raw` in `Engine::new` and
        // `TAE_DestroyEngine` has joined internal engine threads.
        unsafe {
            let _ = Arc::from_raw(self.event_sink_ptr);
            let _ = Arc::from_raw(self.input_slot_ptr);
        }
    }
}

/// Safe, cheaply cloneable handle to an instance of `twilight-audio-engine.dll`.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<EngineInner>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("handle", &(self.inner.raw.0 as usize))
            .finish()
    }
}

impl Engine {
    /// Creates a new native audio engine instance (`TAE_CreateEngine`) and installs the event hub.
    pub fn new() -> TaeResult<Self> {
        let mut handle: tae_sys::TAE_EngineHandle = ptr::null_mut();
        // SAFETY: `handle` points to initialized local pointer storage.
        let status = unsafe { tae_sys::TAE_CreateEngine(&mut handle) };
        status_to_result(status, || None)?;
        if handle.is_null() {
            return Err(TaeError::NotInitialized);
        }

        let event_hub = Arc::new(EventHub::new());
        let event_sink_ptr = Arc::into_raw(Arc::clone(&event_hub));
        let input_slot = Arc::new(InputProviderSlot::new());
        let input_slot_ptr = Arc::into_raw(Arc::clone(&input_slot));

        // SAFETY: `handle` is live and `event_sink_ptr` remains valid until `Drop` post-destroy.
        unsafe {
            let _ = tae_sys::TAE_SetEventCallback(
                handle,
                Some(event_callback_trampoline),
                event_sink_ptr as *mut c_void,
            );
        }
        tracing::debug!(handle = (handle as usize), "created native TAE engine");

        Ok(Self {
            inner: Arc::new(EngineInner {
                raw: RawEngineHandle(handle),
                event_hub,
                event_sink_ptr,
                input_slot,
                input_slot_ptr,
            }),
        })
    }

    /// Returns the raw underlying handle for diagnostics or specialized interop.
    #[must_use]
    pub fn raw_handle(&self) -> tae_sys::TAE_EngineHandle {
        self.inner.raw.0
    }

    /// Subscribes to asynchronous engine events emitted from native audio threads.
    #[must_use]
    pub fn subscribe_events(&self) -> Receiver<EngineEvent> {
        self.inner.event_hub.subscribe(1024)
    }

    /// Controls whether verbose state/position events are emitted (`TAE_SetStateEventsEnabled`).
    pub fn set_state_events_enabled(&self, enabled: bool) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status =
            unsafe { tae_sys::TAE_SetStateEventsEnabled(self.inner.raw.0, c_int::from(enabled)) };
        self.check_status(status)
    }

    /// Registers (or clears when `None`) the V2 seekable custom input provider (`TAE_SetInputProviderV2`).
    pub fn set_input_provider(&self, provider: Option<Arc<dyn InputProvider>>) -> TaeResult<()> {
        self.inner.input_slot.set(provider.clone());
        if provider.is_none() {
            let empty = tae_sys::TAE_InputCallbacksV2 {
                input: tae_sys::TAE_InputCallbacks {
                    open: None,
                    size: None,
                    read_at: None,
                    cancel: None,
                    close: None,
                },
                local_path: None,
                local_fd: None,
            };
            // SAFETY: `raw.0` is live; clears callbacks cleanly.
            let status = unsafe {
                tae_sys::TAE_SetInputProviderV2(self.inner.raw.0, &empty, ptr::null_mut())
            };
            return self.check_status(status);
        }

        let callbacks = tae_sys::TAE_InputCallbacksV2 {
            input: tae_sys::TAE_InputCallbacks {
                open: Some(input_open_trampoline),
                size: Some(input_size_trampoline),
                read_at: Some(input_read_at_trampoline),
                cancel: Some(input_cancel_trampoline),
                close: Some(input_close_trampoline),
            },
            local_path: Some(input_local_path_trampoline),
            local_fd: Some(input_local_fd_trampoline),
        };
        // SAFETY: `'static` C trampoline pointers + valid `input_slot_ptr`.
        let status = unsafe {
            tae_sys::TAE_SetInputProviderV2(
                self.inner.raw.0,
                &callbacks,
                self.inner.input_slot_ptr as *mut c_void,
            )
        };
        self.check_status(status)
    }

    /// Sets global diagnostic JSON context (`TAE_SetDiagnosticContext`).
    pub fn set_diagnostic_context(context: &Value) -> TaeResult<()> {
        let c_json = CString::new(serde_json::to_string(context)?)?;
        // SAFETY: Valid NUL-terminated JSON string.
        unsafe { tae_sys::TAE_SetDiagnosticContext(c_json.as_ptr()) };
        Ok(())
    }

    /// Configures native crash/diagnostic file capture under `directory` (`TAE_SetDebugCapture`).
    pub fn set_debug_capture(session_id: &str, directory: &str) -> TaeResult<()> {
        let c_session = CString::new(session_id)?;
        let c_dir = CString::new(directory)?;
        // SAFETY: Static C API accepting null-terminated strings.
        unsafe { tae_sys::TAE_SetDebugCapture(c_session.as_ptr(), c_dir.as_ptr()) };
        Ok(())
    }

    /// Queries global native execution counter (`TAE_GetAnalysisExecutionCount`).
    #[must_use]
    pub fn analysis_execution_count(analysis_kind: &str) -> u64 {
        let Ok(c_kind) = CString::new(analysis_kind) else {
            return 0;
        };
        // SAFETY: Static C API returning atomic counter.
        unsafe { tae_sys::TAE_GetAnalysisExecutionCount(c_kind.as_ptr()) }
    }

    /// Fetches structured last error details from `TAE_GetLastError`, if available.
    #[must_use]
    pub fn last_error_info(&self) -> Option<EngineErrorInfo> {
        let mut req: usize = 0;
        // SAFETY: Same-thread probe call with null buffer.
        let probe =
            unsafe { tae_sys::TAE_GetLastError(self.inner.raw.0, ptr::null_mut(), 0, &mut req) };
        if probe != tae_sys::TAE_Result::TAE_RESULT_OK || req == 0 {
            return None;
        }
        let mut buf = vec![0u8; req];
        // SAFETY: Immediate same-thread fill into mutable buffer of exact required size.
        let fill = unsafe {
            tae_sys::TAE_GetLastError(
                self.inner.raw.0,
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len(),
                &mut req,
            )
        };
        if fill != tae_sys::TAE_Result::TAE_RESULT_OK {
            return None;
        }
        let text = extract_cstr_string(&buf).ok()?;
        if text.trim().is_empty() {
            return None;
        }
        serde_json::from_str::<EngineErrorInfo>(&text)
            .ok()
            .or_else(|| {
                Some(EngineErrorInfo {
                    message: text,
                    ..Default::default()
                })
            })
    }

    fn check_status(&self, status: tae_sys::TAE_Result) -> TaeResult<()> {
        status_to_result(status, || self.last_error_info())
    }

    /// Queries raw capabilities JSON (`TAE_GetEngineCapabilities`).
    pub fn capabilities_json(&self) -> TaeResult<String> {
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetEngineCapabilities(handle, buf, cap, req)
        })
    }

    /// Queries native capabilities (`TAE_GetEngineCapabilities`).
    pub fn capabilities(&self) -> TaeResult<EngineCapabilities> {
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetEngineCapabilities(handle, buf, cap, req)
        })
    }

    /// Enumerates raw JSON output backends (`TAE_EnumerateBackends`).
    pub fn enumerate_backends_json(&self) -> TaeResult<String> {
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_EnumerateBackends(handle, buf, cap, req)
        })
    }

    /// Enumerates compiled & runtime-available output backends (`TAE_EnumerateBackends`).
    pub fn enumerate_backends(&self) -> TaeResult<Vec<BackendCapability>> {
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_EnumerateBackends(handle, buf, cap, req)
        })
    }

    /// Enumerates raw JSON audio devices (`TAE_EnumerateDevices`).
    pub fn enumerate_devices_json(&self) -> TaeResult<String> {
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_EnumerateDevices(handle, buf, cap, req)
        })
    }

    /// Enumerates WASAPI/CoreAudio/ALSA endpoints and ASIO drivers (`TAE_EnumerateDevices`).
    pub fn enumerate_devices(&self) -> TaeResult<Vec<AudioDeviceOption>> {
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_EnumerateDevices(handle, buf, cap, req)
        })
    }

    /// Sets the requested output backend (`TAE_SetOutputBackend`).
    pub fn set_output_backend(&self, backend: &OutputBackend) -> TaeResult<()> {
        let c_backend = CString::new(backend.as_str())?;
        // SAFETY: `raw.0` is valid and `c_backend` is NUL-terminated.
        let status = unsafe { tae_sys::TAE_SetOutputBackend(self.inner.raw.0, c_backend.as_ptr()) };
        self.check_status(status)
    }

    /// Selects the output device (`TAE_SetOutputDevice`).
    pub fn set_output_device(&self, device_id: &str) -> TaeResult<()> {
        let c_device = CString::new(device_id)?;
        // SAFETY: `raw.0` is valid and `c_device` is NUL-terminated.
        let status = unsafe { tae_sys::TAE_SetOutputDevice(self.inner.raw.0, c_device.as_ptr()) };
        self.check_status(status)
    }

    /// Applies full output configuration JSON (`TAE_SetOutputConfig`).
    pub fn set_output_config(&self, config: &OutputConfig) -> TaeResult<()> {
        let json = serde_json::to_string(config)?;
        let c_json = CString::new(json)?;
        // SAFETY: `raw.0` is valid and `c_json` is valid JSON.
        let status = unsafe { tae_sys::TAE_SetOutputConfig(self.inner.raw.0, c_json.as_ptr()) };
        self.check_status(status)
    }

    /// Loads playback queue and prepares `start_index` (`TAE_LoadQueue`).
    pub fn load_queue(&self, items: &[QueueItem], start_index: i32) -> TaeResult<()> {
        let c_json = CString::new(serde_json::to_string(items)?)?;
        // SAFETY: `raw.0` is valid and `c_json` is valid JSON.
        let status = unsafe {
            tae_sys::TAE_LoadQueue(self.inner.raw.0, c_json.as_ptr(), start_index as c_int)
        };
        self.check_status(status)
    }

    /// Atomically rebinds the active queue while preserving playback when expectation matches (`TAE_RebindQueue`).
    pub fn rebind_queue(
        &self,
        items: &[QueueItem],
        start_index: i32,
        mode: &str,
        expected_item: Option<&QueueItem>,
        expected_index: i32,
    ) -> TaeResult<bool> {
        let queue_json = CString::new(serde_json::to_string(items)?)?;
        let mode_c = CString::new(mode)?;
        let expected_json = match expected_item {
            Some(item) => CString::new(serde_json::to_string(item)?)?,
            None => CString::new("")?,
        };
        let mut applied: c_int = 0;
        // SAFETY: `raw.0` is valid and `applied` is non-null.
        let status = unsafe {
            tae_sys::TAE_RebindQueue(
                self.inner.raw.0,
                queue_json.as_ptr(),
                start_index as c_int,
                mode_c.as_ptr(),
                expected_json.as_ptr(),
                expected_index as c_int,
                &mut applied,
            )
        };
        self.check_status(status)?;
        Ok(applied != 0)
    }

    /// Appends queue items dynamically (`TAE_AppendQueueItems`), returning first inserted index.
    pub fn append_queue_items(&self, items: &[QueueItem]) -> TaeResult<i32> {
        let c_json = CString::new(serde_json::to_string(items)?)?;
        let mut first_idx: c_int = -1;
        // SAFETY: `raw.0` is valid and `first_idx` is non-null.
        let status = unsafe {
            tae_sys::TAE_AppendQueueItems(self.inner.raw.0, c_json.as_ptr(), &mut first_idx)
        };
        self.check_status(status)?;
        Ok(first_idx)
    }

    /// Updates a queued item's playable source URI/path in place (`TAE_UpdateQueueItemSource`).
    pub fn update_queue_item_source(&self, index: i32, source: &str) -> TaeResult<()> {
        let c_src = CString::new(source)?;
        // SAFETY: `raw.0` is valid and `c_src` is NUL-terminated.
        let status = unsafe {
            tae_sys::TAE_UpdateQueueItemSource(self.inner.raw.0, index as c_int, c_src.as_ptr())
        };
        self.check_status(status)
    }

    /// Queries full queue state (`TAE_GetQueueState`).
    pub fn queue_state(&self) -> TaeResult<QueueState> {
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetQueueState(handle, buf, cap, req)
        })
    }

    /// Queries raw queue JSON list (`TAE_GetQueue`).
    pub fn queue_json(&self) -> TaeResult<String> {
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetQueue(handle, buf, cap, req)
        })
    }

    /// Queries upcoming track descriptor (`TAE_GetUpcomingTrack`).
    pub fn upcoming_track_json(&self) -> TaeResult<String> {
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetUpcomingTrack(handle, buf, cap, req)
        })
    }

    /// Selects queue item index (`TAE_SelectQueueIndex`).
    pub fn select_queue_index(&self, index: i32) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_SelectQueueIndex(self.inner.raw.0, index as c_int) };
        self.check_status(status)
    }

    /// Starts playback of `source` at `start_time_seconds` (`TAE_Play`).
    pub fn play(&self, source: &str, start_time_seconds: f64) -> TaeResult<()> {
        let c_source = CString::new(source)?;
        // SAFETY: `raw.0` is valid and `c_source` is NUL-terminated.
        let status =
            unsafe { tae_sys::TAE_Play(self.inner.raw.0, c_source.as_ptr(), start_time_seconds) };
        self.check_status(status)
    }

    /// Pre-loads `source` paused at `start_time_seconds` (`TAE_Load`).
    pub fn load(&self, source: &str, start_time_seconds: f64) -> TaeResult<()> {
        let c_source = CString::new(source)?;
        // SAFETY: `raw.0` is valid.
        let status =
            unsafe { tae_sys::TAE_Load(self.inner.raw.0, c_source.as_ptr(), start_time_seconds) };
        self.check_status(status)
    }

    /// Pauses playback (`TAE_Pause`).
    pub fn pause(&self) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_Pause(self.inner.raw.0) };
        self.check_status(status)
    }

    /// Sets paused state explicitly (`TAE_SetPaused`).
    pub fn set_paused(&self, paused: bool) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_SetPaused(self.inner.raw.0, c_int::from(paused)) };
        self.check_status(status)
    }

    /// Configures pause-at-track-end behavior (`TAE_SetPauseAtTrackEnd`).
    pub fn set_pause_at_track_end(&self, enabled: bool) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status =
            unsafe { tae_sys::TAE_SetPauseAtTrackEnd(self.inner.raw.0, c_int::from(enabled)) };
        self.check_status(status)
    }

    /// Stops playback and resets transport position (`TAE_Stop`).
    pub fn stop(&self) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_Stop(self.inner.raw.0) };
        self.check_status(status)
    }

    /// Advances to next queued track (`TAE_Next`).
    pub fn next(&self) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_Next(self.inner.raw.0) };
        self.check_status(status)
    }

    /// Returns to previous queued track (`TAE_Previous`).
    pub fn previous(&self) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_Previous(self.inner.raw.0) };
        self.check_status(status)
    }

    /// Seeks playback to `position_seconds` (`TAE_Seek`).
    pub fn seek(&self, position_seconds: f64) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_Seek(self.inner.raw.0, position_seconds) };
        self.check_status(status)
    }

    /// Sets linear software volume (`TAE_SetVolume`).
    pub fn set_volume(&self, volume: f64) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_SetVolume(self.inner.raw.0, volume) };
        self.check_status(status)
    }

    /// Sets playback speed multiplier (`TAE_SetPlaybackRate`).
    pub fn set_playback_rate(&self, rate: f64) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_SetPlaybackRate(self.inner.raw.0, rate) };
        self.check_status(status)
    }

    /// Sets A-B loop interval (`TAE_SetLoopRange`).
    pub fn set_loop_range(&self, start_seconds: f64, end_seconds: f64) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status =
            unsafe { tae_sys::TAE_SetLoopRange(self.inner.raw.0, start_seconds, end_seconds) };
        self.check_status(status)
    }

    /// Sets queue play mode string (`"sequence"`, `"loop"`, `"single"`, `"shuffle"`, `TAE_SetPlayMode`).
    pub fn set_play_mode(&self, mode: &str) -> TaeResult<()> {
        let c_mode = CString::new(mode)?;
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_SetPlayMode(self.inner.raw.0, c_mode.as_ptr()) };
        self.check_status(status)
    }

    /// Queries full raw JSON playback & output snapshot (`TAE_GetPlaybackInfo`).
    pub fn playback_info_json(&self) -> TaeResult<String> {
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetPlaybackInfo(handle, buf, cap, req)
        })
    }

    /// Queries full playback & output snapshot (`TAE_GetPlaybackInfo`).
    pub fn playback_info(&self) -> TaeResult<PlaybackInfo> {
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetPlaybackInfo(handle, buf, cap, req)
        })
    }

    /// Applies classic DSP configuration JSON (`TAE_SetDspConfig`).
    pub fn set_dsp_config(&self, processing: &AudioProcessingSettings) -> TaeResult<()> {
        let c_json = CString::new(serde_json::to_string(processing)?)?;
        // SAFETY: `raw.0` is valid and `c_json` is valid JSON.
        let status = unsafe { tae_sys::TAE_SetDspConfig(self.inner.raw.0, c_json.as_ptr()) };
        self.check_status(status)
    }

    /// Queries active classic DSP configuration (`TAE_GetDspConfig`).
    pub fn dsp_config(&self) -> TaeResult<AudioProcessingSettings> {
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetDspConfig(handle, buf, cap, req)
        })
    }

    /// Applies unified DSP graph alone (`TAE_SetDspGraph`).
    pub fn set_dsp_graph(&self, graph: &DspGraphConfig) -> TaeResult<()> {
        let c_json = CString::new(serde_json::to_string(graph)?)?;
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_SetDspGraph(self.inner.raw.0, c_json.as_ptr()) };
        self.check_status(status)
    }

    /// Atomically applies processing settings + unified DSP graph (`TAE_ApplyDspState`).
    pub fn apply_dsp_state(
        &self,
        revision: u64,
        processing: &AudioProcessingSettings,
        graph: &DspGraphConfig,
        graph_update_mode: &str,
        scene_id: Option<&str>,
    ) -> TaeResult<()> {
        if revision == 0 {
            return Err(TaeError::InvalidArgument);
        }
        let mut payload = serde_json::json!({
            "revision": revision,
            "graphUpdateMode": graph_update_mode,
            "processing": processing,
            "graph": graph,
        });
        if let Some(id) = scene_id.filter(|s| !s.is_empty()) {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("sceneId".into(), Value::String(id.to_string()));
            }
        }
        let c_json = CString::new(serde_json::to_string(&payload)?)?;
        // SAFETY: `raw.0` is valid, `revision != 0`, and `c_json` holds serialized JSON.
        let status =
            unsafe { tae_sys::TAE_ApplyDspState(self.inner.raw.0, revision, c_json.as_ptr()) };
        self.check_status(status)
    }

    /// Queries live DSP graph raw JSON status (`TAE_GetDspGraphStatus`).
    pub fn dsp_graph_status_json(&self) -> TaeResult<String> {
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetDspGraphStatus(handle, buf, cap, req)
        })
    }

    /// Queries live DSP graph compilation/meter status (`TAE_GetDspGraphStatus`).
    pub fn dsp_graph_status(&self) -> TaeResult<DspGraphStatus> {
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetDspGraphStatus(handle, buf, cap, req)
        })
    }

    /// Polls `dsp_graph_status()` until `revision >= target_revision` (or timeout).
    pub fn wait_dsp_revision(
        &self,
        target_revision: u64,
        timeout: Duration,
    ) -> TaeResult<DspGraphStatus> {
        let deadline = Instant::now() + timeout;
        loop {
            let status = self.dsp_graph_status()?;
            if status.revision >= target_revision || Instant::now() >= deadline {
                return Ok(status);
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Loads an impulse response WAV/FLAC file into the native convolver (`TAE_LoadImpulseResponse`).
    pub fn load_impulse_response(&self, ir_path: &Path) -> TaeResult<()> {
        let path_str = ir_path.to_str().ok_or(TaeError::InvalidArgument)?;
        let c_path = CString::new(path_str)?;
        // SAFETY: `raw.0` is valid and `c_path` is NUL-terminated.
        let status = unsafe { tae_sys::TAE_LoadImpulseResponse(self.inner.raw.0, c_path.as_ptr()) };
        self.check_status(status)
    }

    /// Unloads the active convolver impulse response (`TAE_UnloadImpulseResponse`).
    pub fn unload_impulse_response(&self) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_UnloadImpulseResponse(self.inner.raw.0) };
        self.check_status(status)
    }

    /// Queries loaded convolver IR metadata (`TAE_GetConvolverInfo`).
    pub fn convolver_info(&self) -> TaeResult<ConvolverInfo> {
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetConvolverInfo(handle, buf, cap, req)
        })
    }

    /// Enables or disables visualization ring-buffer capture (`TAE_SetVisualizationDemand`).
    pub fn set_visualization_demand(&self, active: bool) -> TaeResult<()> {
        // SAFETY: `raw.0` is valid.
        let status =
            unsafe { tae_sys::TAE_SetVisualizationDemand(self.inner.raw.0, c_int::from(active)) };
        self.check_status(status)
    }

    /// Captures raw visualization JSON (`TAE_GetVisualizationData`).
    pub fn visualization_data_json(&self, options: &VisualizationOptions) -> TaeResult<String> {
        let c_opts = CString::new(serde_json::to_string(options)?)?;
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetVisualizationData(handle, c_opts.as_ptr(), buf, cap, req)
        })
    }

    /// Captures current spectrum/waveform/oscilloscope/LUFS visualization frame (`TAE_GetVisualizationData`).
    pub fn visualization_data(
        &self,
        options: &VisualizationOptions,
    ) -> TaeResult<VisualizationData> {
        let c_opts = CString::new(serde_json::to_string(options)?)?;
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetVisualizationData(handle, c_opts.as_ptr(), buf, cap, req)
        })
    }

    /// Queries raw frequency spectrum bins (`TAE_GetSpectrumData`).
    pub fn spectrum_data(&self, bins: usize) -> TaeResult<Vec<f32>> {
        let count = bins.clamp(1, 8192);
        let mut out = vec![0.0_f32; count];
        let mut written: usize = 0;
        // SAFETY: `raw.0` is valid and `out` holds `count` elements.
        let status = unsafe {
            tae_sys::TAE_GetSpectrumData(self.inner.raw.0, out.as_mut_ptr(), count, &mut written)
        };
        self.check_status(status)?;
        out.truncate(written.min(count));
        Ok(out)
    }

    /// Queries raw JSON native metadata for `source` (`TAE_GetMetadata`).
    pub fn metadata_json(&self, source: &str) -> TaeResult<String> {
        let c_source = CString::new(source)?;
        self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetMetadata(handle, c_source.as_ptr(), buf, cap, req)
        })
    }

    /// Queries native metadata for a track file path or custom source URI (`TAE_GetMetadata`).
    pub fn metadata(&self, source: &str) -> TaeResult<NativeAudioMetadata> {
        let c_source = CString::new(source)?;
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_GetMetadata(handle, c_source.as_ptr(), buf, cap, req)
        })
    }

    /// Probes paginated native diagnostic logs (`TAE_GetDiagnosticLog`).
    pub fn diagnostic_log(
        &self,
        since_sequence: u64,
        max_entries: usize,
    ) -> TaeResult<DiagnosticLogResponse> {
        let mut req: usize = 0;
        let mut next_seq: u64 = 0;
        // SAFETY: Probe call on same OS thread with null buffer.
        let probe = unsafe {
            tae_sys::TAE_GetDiagnosticLog(
                self.inner.raw.0,
                since_sequence,
                max_entries,
                ptr::null_mut(),
                0,
                &mut req,
                &mut next_seq,
            )
        };
        self.check_status(probe)?;
        if req == 0 {
            return Ok(DiagnosticLogResponse {
                entries: Vec::new(),
                next_sequence: next_seq,
            });
        }
        let mut buf = vec![0u8; req];
        // SAFETY: Immediate same-thread fill with `req`-sized buffer.
        let fill = unsafe {
            tae_sys::TAE_GetDiagnosticLog(
                self.inner.raw.0,
                since_sequence,
                max_entries,
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len(),
                &mut req,
                &mut next_seq,
            )
        };
        self.check_status(fill)?;
        let json = extract_cstr_string(&buf)?;
        if let Ok(mut parsed) = serde_json::from_str::<DiagnosticLogResponse>(&json) {
            if parsed.next_sequence == 0 {
                parsed.next_sequence = next_seq;
            }
            return Ok(parsed);
        }
        let entries = serde_json::from_str(&json)?;
        Ok(DiagnosticLogResponse {
            entries,
            next_sequence: next_seq,
        })
    }

    /// Analyzes BPM & beat grid for `source` (`TAE_AnalyzeBpm`).
    pub fn analyze_bpm(
        &self,
        source: &str,
        options_json: Option<&str>,
    ) -> TaeResult<BpmAnalysisResult> {
        let c_source = CString::new(source)?;
        let c_opts = options_json.map(CString::new).transpose()?;
        let opts_ptr = c_opts.as_ref().map_or(ptr::null(), |s| s.as_ptr());
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_AnalyzeBpm(handle, c_source.as_ptr(), opts_ptr, buf, cap, req)
        })
    }

    /// Analyzes single-track EBU R128 loudness (`TAE_AnalyzeLoudness`).
    pub fn analyze_loudness(
        &self,
        source: &str,
        options: &LoudnessAnalysisOptions,
    ) -> TaeResult<LoudnessAnalysisResult> {
        let c_source = CString::new(source)?;
        let c_opts = CString::new(serde_json::to_string(options)?)?;
        let res: LoudnessAnalysisResult =
            self.probe_fill_typed(|handle, buf, cap, req| unsafe {
                tae_sys::TAE_AnalyzeLoudness(
                    handle,
                    c_source.as_ptr(),
                    c_opts.as_ptr(),
                    buf,
                    cap,
                    req,
                )
            })?;
        if !res.available {
            if let Some(err) = &res.error {
                return Err(TaeError::EngineOperation(err.clone()));
            }
        }
        Ok(res)
    }

    /// Analyzes album or track batch loudness (`TAE_AnalyzeLoudness` with `segments`).
    pub fn analyze_loudness_group(
        &self,
        options: &LoudnessAnalysisOptions,
    ) -> TaeResult<LoudnessGroupMeasurement> {
        let c_source = CString::new("")?;
        let c_opts = CString::new(serde_json::to_string(options)?)?;
        let raw_json = self.probe_fill_json(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_AnalyzeLoudness(handle, c_source.as_ptr(), c_opts.as_ptr(), buf, cap, req)
        })?;
        let parsed: LoudnessGroupMeasurement = serde_json::from_str(&raw_json)?;
        if let Some(err) = parsed.error.as_deref().filter(|s| !s.is_empty()) {
            return Err(TaeError::EngineOperation(err.to_string()));
        }
        Ok(parsed)
    }

    /// Sets AutoMix mode string (`TAE_SetAutoMixMode`).
    pub fn set_automix_mode(&self, mode: &str) -> TaeResult<()> {
        let c_mode = CString::new(mode)?;
        // SAFETY: `raw.0` is valid.
        let status = unsafe { tae_sys::TAE_SetAutoMixMode(self.inner.raw.0, c_mode.as_ptr()) };
        self.check_status(status)
    }

    /// Raw JSON output of `TAE_AnalyzeAutoMix` / `TAE_AnalyzeAutoMixCancellable`.
    pub fn analyze_automix_json(
        &self,
        source: &str,
        options_json: Option<&str>,
        cancel: Option<&AutoMixCancel>,
    ) -> TaeResult<String> {
        if cancel.is_some_and(AutoMixCancel::is_cancelled) {
            return Err(TaeError::Cancelled);
        }
        let c_source = CString::new(source)?;
        let c_opts = options_json.map(CString::new).transpose()?;
        let opts_ptr = c_opts.as_ref().map_or(ptr::null(), |s| s.as_ptr());

        let json = match cancel {
            Some(token) => self.probe_fill_json(|handle, buf, cap, req| unsafe {
                tae_sys::TAE_AnalyzeAutoMixCancellable(
                    handle,
                    c_source.as_ptr(),
                    opts_ptr,
                    token.raw(),
                    buf,
                    cap,
                    req,
                )
            })?,
            None => self.probe_fill_json(|handle, buf, cap, req| unsafe {
                tae_sys::TAE_AnalyzeAutoMix(handle, c_source.as_ptr(), opts_ptr, buf, cap, req)
            })?,
        };
        if cancel.is_some_and(AutoMixCancel::is_cancelled) {
            return Err(TaeError::Cancelled);
        }
        Ok(json)
    }

    /// Analyzes AutoMix transition features (`TAE_AnalyzeAutoMix` or `TAE_AnalyzeAutoMixCancellable`).
    pub fn analyze_automix(
        &self,
        source: &str,
        options_json: Option<&str>,
        cancel: Option<&AutoMixCancel>,
    ) -> TaeResult<AutoMixAnalysisResult> {
        let json = self.analyze_automix_json(source, options_json, cancel)?;
        let val: Value = serde_json::from_str(&json)?;
        if let Some(err) = val
            .get("error")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            if err.to_ascii_lowercase().contains("cancel") {
                return Err(TaeError::Cancelled);
            }
            return Err(TaeError::EngineOperation(err.to_string()));
        }
        let mut features: AutoMixFeatures = serde_json::from_value(val)?;
        if !features.available && features.error.as_deref().unwrap_or("").is_empty() {
            features.available = true;
        }
        Ok(AutoMixAnalysisResult { features })
    }

    /// Selects the optimal AutoMix transition curve (`TAE_SelectAutoMix`).
    pub fn select_automix(&self, request_json: &Value) -> TaeResult<AutoMixSelection> {
        let c_req = CString::new(serde_json::to_string(request_json)?)?;
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_SelectAutoMix(handle, c_req.as_ptr(), buf, cap, req)
        })
    }

    /// Resolves canonical source identity metadata (`TAE_IdentifyAutoMixSource`).
    pub fn identify_automix_source(
        &self,
        source: &str,
        cancel: Option<&AutoMixCancel>,
    ) -> TaeResult<AutoMixSourceIdentity> {
        let c_source = CString::new(source)?;
        let token_ptr = cancel.map_or(ptr::null_mut(), AutoMixCancel::raw);
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_IdentifyAutoMixSource(handle, c_source.as_ptr(), token_ptr, buf, cap, req)
        })
    }

    /// Binds a prepared AutoMix transition plan onto the active bridge (`TAE_BindBridgeAutoMixSelection`).
    pub fn bind_bridge_automix_selection(&self, request_json: &Value) -> TaeResult<Value> {
        let c_req = CString::new(serde_json::to_string(request_json)?)?;
        self.probe_fill_typed(|handle, buf, cap, req| unsafe {
            tae_sys::TAE_BindBridgeAutoMixSelection(handle, c_req.as_ptr(), buf, cap, req)
        })
    }

    /// Pulls floating-point PCM timeline + timeline metadata (`TAE_PullBridgePcmTimeline`).
    /// Guarantees `timeline_capacity >= 16 KiB` so serialization does not fail with `INVALID_ARGUMENT`.
    pub fn pull_bridge_pcm_timeline(
        &self,
        frames: usize,
        channels_hint: usize,
        timeline_capacity: usize,
    ) -> TaeResult<Option<PulledBridgePcm>> {
        let tl_cap = timeline_capacity.max(16 * 1024);
        let ch = channels_hint.max(2);
        let mut pcm = vec![0.0_f32; frames.max(1) * ch];
        let mut tl_buf = vec![0u8; tl_cap];
        let mut pcm_info = tae_sys::TAE_BridgePcmInfo::default();
        // SAFETY: `raw.0`, `pcm`, `pcm_info`, and `tl_buf` are valid.
        let status = unsafe {
            tae_sys::TAE_PullBridgePcmTimeline(
                self.inner.raw.0,
                pcm.as_mut_ptr(),
                frames.max(1),
                &mut pcm_info,
                tl_buf.as_mut_ptr().cast::<c_char>(),
                tl_buf.len(),
            )
        };
        if status == tae_sys::TAE_Result::TAE_RESULT_BACKEND_UNAVAILABLE {
            return Ok(None);
        }
        self.check_status(status)?;
        let actual_len = (pcm_info.frames as usize) * (pcm_info.channels.max(1) as usize);
        pcm.truncate(actual_len.min(pcm.len()));
        let timeline_json = extract_cstr_string(&tl_buf)?;
        Ok(Some(PulledBridgePcm {
            pcm_samples: pcm,
            pcm_info,
            timeline_json,
        }))
    }

    /// Renders an audio file time segment `[start_seconds, end_seconds]` directly to `output_path`
    /// (`TAE_RenderPcmSegment`).
    pub fn render_pcm_segment_to_file(
        source: &str,
        output_path: &Path,
        start_seconds: f64,
        end_seconds: f64,
        virtual_pregap_seconds: f64,
    ) -> TaeResult<()> {
        let c_source = CString::new(source)?;
        let out_str = output_path.to_str().ok_or(TaeError::InvalidArgument)?;
        let c_out = CString::new(out_str)?;
        let mut err_buf = vec![0u8; 1024];
        // SAFETY: Static C API taking valid NUL-terminated path strings and error buffer.
        let status = unsafe {
            tae_sys::TAE_RenderPcmSegment(
                c_source.as_ptr(),
                c_out.as_ptr(),
                start_seconds,
                end_seconds,
                virtual_pregap_seconds,
                err_buf.as_mut_ptr().cast::<c_char>(),
                err_buf.len(),
            )
        };
        if status != tae_sys::TAE_Result::TAE_RESULT_OK {
            let msg = extract_cstr_string(&err_buf).unwrap_or_default();
            if !msg.trim().is_empty() {
                return Err(TaeError::EngineOperation(msg));
            }
            return Err(TaeError::from_status(status));
        }
        Ok(())
    }

    fn probe_fill_typed<T: DeserializeOwned>(
        &self,
        f: impl FnMut(tae_sys::TAE_EngineHandle, *mut c_char, usize, *mut usize) -> tae_sys::TAE_Result,
    ) -> TaeResult<T> {
        let raw = self.probe_fill_json(f)?;
        serde_json::from_str(&raw).map_err(TaeError::from)
    }

    fn probe_fill_json(
        &self,
        mut f: impl FnMut(
            tae_sys::TAE_EngineHandle,
            *mut c_char,
            usize,
            *mut usize,
        ) -> tae_sys::TAE_Result,
    ) -> TaeResult<String> {
        // CRITICAL INVARIANT: Probe and fill must execute synchronously back-to-back on the
        // exact same OS thread because C++ caches the payload in `thread_local`.
        let mut req: usize = 0;
        let probe = f(self.inner.raw.0, ptr::null_mut(), 0, &mut req);
        self.check_status(probe)?;
        if req == 0 {
            return Ok(String::new());
        }
        let mut buf = vec![0u8; req];
        let mut req_after: usize = req;
        let fill = f(
            self.inner.raw.0,
            buf.as_mut_ptr().cast::<c_char>(),
            buf.len(),
            &mut req_after,
        );
        self.check_status(fill)?;
        extract_cstr_string(&buf)
    }
}

/// Output produced by [`Engine::pull_bridge_pcm_timeline`].
#[derive(Debug, Clone, PartialEq)]
pub struct PulledBridgePcm {
    pub pcm_samples: Vec<f32>,
    pub pcm_info: tae_sys::TAE_BridgePcmInfo,
    pub timeline_json: String,
}

/// Decoded interleaved PCM metadata summary.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedPcmSegment {
    pub output_path: std::path::PathBuf,
    pub start_seconds: f64,
    pub end_seconds: f64,
}

/// Cooperative cancellation token for `TAE_AnalyzeAutoMixCancellable`.
pub struct AutoMixCancel {
    raw: tae_sys::TAE_AutoMixCancel,
    cancelled: AtomicBool,
}

// SAFETY: `TAE_CancelAutoMixAnalysis` / `TAE_DestroyAutoMixCancel` operate on an atomic token.
unsafe impl Send for AutoMixCancel {}
// SAFETY: Same as `Send`.
unsafe impl Sync for AutoMixCancel {}

impl AutoMixCancel {
    /// Allocates a native cancellation handle (`TAE_CreateAutoMixCancel`). Pass `0` for no timeout.
    pub fn new(timeout_ms: u32) -> TaeResult<Self> {
        // SAFETY: `TAE_CreateAutoMixCancel` takes a `c_uint` timeout and returns null on OOM.
        let raw = unsafe { tae_sys::TAE_CreateAutoMixCancel(timeout_ms as c_uint) };
        if raw.is_null() {
            return Err(TaeError::InternalError);
        }
        Ok(Self {
            raw,
            cancelled: AtomicBool::new(false),
        })
    }

    /// Cancels the native AutoMix analysis token (`TAE_CancelAutoMixAnalysis`).
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        // SAFETY: `self.raw` stays valid until `Drop`.
        unsafe { tae_sys::TAE_CancelAutoMixAnalysis(self.raw) };
    }

    /// Returns true if [`Self::cancel`] has been invoked.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Raw handle for FFI interop.
    #[must_use]
    pub fn raw(&self) -> tae_sys::TAE_AutoMixCancel {
        self.raw
    }
}

impl Drop for AutoMixCancel {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was created by `TAE_CreateAutoMixCancel`.
            unsafe { tae_sys::TAE_DestroyAutoMixCancel(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}

/// Wire diagnostic summary returned by [`BridgeReceiver::info`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BridgeReceiverInfo {
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub channels: u32,
    #[serde(default)]
    pub wire_format: u32,
}

/// Safe RAII wrapper around `TAE_BridgeReceiverHandle`.
pub struct BridgeReceiver {
    raw: tae_sys::TAE_BridgeReceiverHandle,
}

// SAFETY: `TAE_BridgeReceiverHandle` is thread-safe inside `twilight-audio-engine`.
unsafe impl Send for BridgeReceiver {}
// SAFETY: Same as `Send`.
unsafe impl Sync for BridgeReceiver {}

impl BridgeReceiver {
    /// Opens a floating-point PCM bridge receiver (`TAE_OpenBridgeReceiver`).
    pub fn open_pcm(backend: &str, device: &str, rate: i32, channels: i32) -> TaeResult<Self> {
        let c_backend = CString::new(backend)?;
        let c_device = CString::new(device)?;
        let mut raw: tae_sys::TAE_BridgeReceiverHandle = ptr::null_mut();
        let mut err_buf = vec![0u8; 512];
        // SAFETY: Valid NUL-terminated backend/device strings and output pointers.
        let status = unsafe {
            tae_sys::TAE_OpenBridgeReceiver(
                c_backend.as_ptr(),
                c_device.as_ptr(),
                rate as c_int,
                channels as c_int,
                &mut raw,
                err_buf.as_mut_ptr().cast::<c_char>(),
                err_buf.len(),
            )
        };
        if status != tae_sys::TAE_Result::TAE_RESULT_OK || raw.is_null() {
            let msg = extract_cstr_string(&err_buf).unwrap_or_default();
            if !msg.trim().is_empty() {
                return Err(TaeError::EngineOperation(msg));
            }
            return Err(TaeError::from_status(status));
        }
        Ok(Self { raw })
    }

    /// Opens a wire-format (PCM or DSD/DoP) stream bridge receiver (`TAE_OpenBridgeStreamReceiver`).
    pub fn open_stream(
        backend: &str,
        device: &str,
        rate: i32,
        channels: i32,
        wire_format: i32,
        channel_mask: u64,
    ) -> TaeResult<Self> {
        let c_backend = CString::new(backend)?;
        let c_device = CString::new(device)?;
        let mut raw: tae_sys::TAE_BridgeReceiverHandle = ptr::null_mut();
        let mut err_buf = vec![0u8; 512];
        // SAFETY: Valid C strings and non-null out pointers.
        let status = unsafe {
            tae_sys::TAE_OpenBridgeStreamReceiver(
                c_backend.as_ptr(),
                c_device.as_ptr(),
                rate as c_int,
                channels as c_int,
                wire_format as c_int,
                channel_mask,
                &mut raw,
                err_buf.as_mut_ptr().cast::<c_char>(),
                err_buf.len(),
            )
        };
        if status != tae_sys::TAE_Result::TAE_RESULT_OK || raw.is_null() {
            let msg = extract_cstr_string(&err_buf).unwrap_or_default();
            if !msg.trim().is_empty() {
                return Err(TaeError::EngineOperation(msg));
            }
            return Err(TaeError::from_status(status));
        }
        Ok(Self { raw })
    }

    /// Starts receiver output stream (`TAE_StartBridgeReceiver`).
    pub fn start(&self) -> TaeResult<()> {
        // SAFETY: `self.raw` is valid.
        let status = unsafe { tae_sys::TAE_StartBridgeReceiver(self.raw) };
        status_to_result(status, || None)
    }

    /// Writes interleaved `f32` PCM frames (`TAE_WriteBridgePcm`).
    pub fn write_pcm(&self, samples: &[f32], frames: usize) -> TaeResult<()> {
        // SAFETY: `self.raw` and `samples` slice are valid.
        let status = unsafe { tae_sys::TAE_WriteBridgePcm(self.raw, samples.as_ptr(), frames) };
        status_to_result(status, || None)
    }

    /// Writes raw wire-encoded PCM/DSD bytes (`TAE_WriteBridgeAudio`).
    pub fn write_audio(&self, bytes: &[u8]) -> TaeResult<()> {
        // SAFETY: `self.raw` and `bytes` slice are valid.
        let status = unsafe {
            tae_sys::TAE_WriteBridgeAudio(self.raw, bytes.as_ptr().cast::<c_void>(), bytes.len())
        };
        status_to_result(status, || None)
    }

    /// Queries bridge receiver info JSON, resizing automatically when `required > capacity`
    /// (C++ returns `TAE_RESULT_OK` even on truncation).
    pub fn info_json(&self) -> TaeResult<String> {
        let mut cap = 4096_usize;
        for _ in 0..8 {
            let mut buf = vec![0u8; cap];
            let mut req: usize = 0;
            // SAFETY: `self.raw` is valid and `req` is non-null.
            let status = unsafe {
                tae_sys::TAE_GetBridgeReceiverInfo(
                    self.raw,
                    buf.as_mut_ptr().cast::<c_char>(),
                    buf.len(),
                    &mut req,
                )
            };
            status_to_result(status, || None)?;
            if req == 0 {
                return Ok(String::new());
            }
            if req <= buf.len() {
                return extract_cstr_string(&buf);
            }
            cap = req;
        }
        Err(TaeError::InternalError)
    }

    /// Queries typed [`BridgeReceiverInfo`].
    pub fn info(&self) -> TaeResult<BridgeReceiverInfo> {
        let json = self.info_json()?;
        if json.trim().is_empty() {
            return Ok(BridgeReceiverInfo::default());
        }
        Ok(serde_json::from_str(&json)?)
    }
}

impl Drop for BridgeReceiver {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was created by `TAE_OpenBridge*Receiver`.
            unsafe { tae_sys::TAE_CloseBridgeReceiver(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}

/// Returns the static engine ABI/semantic version string (`TAE_GetVersion`).
#[must_use]
pub fn native_engine_version() -> &'static str {
    // SAFETY: `TAE_GetVersion` returns a static NUL-terminated ASCII string.
    let ptr = unsafe { tae_sys::TAE_GetVersion() };
    if ptr.is_null() {
        return "";
    }
    // SAFETY: Static C string owned by the loaded DLL.
    unsafe { CStr::from_ptr(ptr) }.to_str().unwrap_or("")
}

fn extract_cstr_string(buf: &[u8]) -> TaeResult<String> {
    if let Ok(cstr) = CStr::from_bytes_until_nul(buf) {
        return Ok(cstr.to_str()?.to_string());
    }
    Ok(std::str::from_utf8(buf)?.trim_end_matches('\0').to_string())
}

/// Non-reentrant C++ -> Rust event trampoline.
///
/// # Safety
/// `user_data` must point to an [`EventHub`] kept alive until `TAE_DestroyEngine` returns.
unsafe extern "C" fn event_callback_trampoline(
    event_name: *const c_char,
    payload_json: *const c_char,
    user_data: *mut c_void,
) {
    if user_data.is_null() || event_name.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: Caller guarantees `user_data` points to live `EventHub`.
        unsafe {
            let hub = &*(user_data as *const EventHub);
            let name = CStr::from_ptr(event_name).to_string_lossy().into_owned();
            let payload = if payload_json.is_null() {
                String::new()
            } else {
                CStr::from_ptr(payload_json).to_string_lossy().into_owned()
            };
            let kind = EngineEventKind::from_name(&name);
            hub.publish(&EngineEvent {
                name,
                payload_json: payload,
                kind,
            });
        }
    });
}

unsafe extern "C" fn input_open_trampoline(
    source: *const c_char,
    user_data: *mut c_void,
) -> *mut c_void {
    if source.is_null() || user_data.is_null() {
        return ptr::null_mut();
    }
    let res = std::panic::catch_unwind(|| unsafe {
        let slot = &*(user_data as *const InputProviderSlot);
        let source_str = CStr::from_ptr(source).to_str().ok()?;
        let stream = slot.open(source_str)?;
        Some(Box::into_raw(Box::new(OpenStreamBox { inner: stream })).cast::<c_void>())
    });
    res.ok().flatten().unwrap_or(ptr::null_mut())
}

unsafe extern "C" fn input_size_trampoline(stream: *mut c_void) -> i64 {
    if stream.is_null() {
        return -1;
    }
    std::panic::catch_unwind(|| unsafe {
        let boxed = &*(stream as *const OpenStreamBox);
        boxed.inner.size()
    })
    .unwrap_or(-1)
}

unsafe extern "C" fn input_read_at_trampoline(
    stream: *mut c_void,
    position: i64,
    bytes: *mut u8,
    count: c_int,
) -> c_int {
    if stream.is_null() || position < 0 || count < 0 || (bytes.is_null() && count > 0) {
        return -1;
    }
    std::panic::catch_unwind(|| unsafe {
        let boxed = &*(stream as *const OpenStreamBox);
        let slice = if count == 0 {
            &mut []
        } else {
            std::slice::from_raw_parts_mut(bytes, count as usize)
        };
        boxed.inner.read_at(position as u64, slice) as c_int
    })
    .unwrap_or(-1)
}

unsafe extern "C" fn input_cancel_trampoline(stream: *mut c_void) {
    if stream.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(|| unsafe {
        let boxed = &*(stream as *const OpenStreamBox);
        boxed.inner.cancel();
    });
}

unsafe extern "C" fn input_close_trampoline(stream: *mut c_void) {
    if stream.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(|| unsafe {
        let _ = Box::from_raw(stream as *mut OpenStreamBox);
    });
}

unsafe extern "C" fn input_local_path_trampoline(
    stream: *mut c_void,
    buffer: *mut c_char,
    capacity: usize,
) -> c_int {
    // Contract (`twilight_audio_engine.h:127`, `TwilightAudioEngine.cpp:3495`):
    // returns `0` when unknown/unavailable/invalid because C++ checks `cb(stream, buf, cap) ? buf : ""`.
    if stream.is_null() {
        return 0;
    }
    std::panic::catch_unwind(|| unsafe {
        let boxed = &*(stream as *const OpenStreamBox);
        let Some(path) = boxed.inner.local_path() else {
            return 0;
        };
        let Some(utf8) = path.to_str() else {
            return 0;
        };
        let bytes = utf8.as_bytes();
        if bytes.is_empty() {
            return 0;
        }
        let needed = bytes.len() + 1;
        if buffer.is_null() || capacity < needed {
            return 0;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.cast::<u8>(), bytes.len());
        *buffer.add(bytes.len()) = 0;
        bytes.len().min(c_int::MAX as usize) as c_int
    })
    .unwrap_or(0)
}

unsafe extern "C" fn input_local_fd_trampoline(stream: *mut c_void) -> c_int {
    if stream.is_null() {
        return -1;
    }
    std::panic::catch_unwind(|| unsafe {
        let boxed = &*(stream as *const OpenStreamBox);
        boxed.inner.local_fd().unwrap_or(-1)
    })
    .unwrap_or(-1)
}
