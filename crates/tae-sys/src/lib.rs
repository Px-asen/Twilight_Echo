//! Raw C ABI bindings to `twilight-audio-engine` (`audio-engine/include/twilight_audio_engine.h`).
//!
//! Uses Windows x64 `raw-dylib` linking so downstream crates can build without an `.lib` import
//! archive while resolving `twilight-audio-engine.dll` at runtime.

#![allow(non_camel_case_types)]

use core::ffi::{c_char, c_double, c_float, c_int, c_uint, c_void};

pub type TAE_EngineHandle = *mut c_void;
pub type TAE_BridgeReceiverHandle = *mut c_void;
pub type TAE_AutoMixCancel = *mut c_void;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TAE_BridgePcmInfo {
    pub generation: u64,
    pub sample_rate: u32,
    pub channels: u32,
    pub frames: u32,
    pub playing: c_int,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TAE_BridgeAudioInfo {
    pub pcm: TAE_BridgePcmInfo,
    pub wire_format: u32,
    pub channel_mask: u64,
    pub bytes: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TAE_Result {
    TAE_RESULT_OK = 0,
    TAE_RESULT_INVALID_ARGUMENT = 1,
    TAE_RESULT_NOT_INITIALIZED = 2,
    TAE_RESULT_BACKEND_UNAVAILABLE = 3,
    TAE_RESULT_INTERNAL_ERROR = 4,
}

pub type TAE_EventCallback = Option<
    unsafe extern "C" fn(
        event_type: *const c_char,
        payload_json: *const c_char,
        user_data: *mut c_void,
    ),
>;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TAE_InputCallbacks {
    pub open:
        Option<unsafe extern "C" fn(source: *const c_char, user_data: *mut c_void) -> *mut c_void>,
    pub size: Option<unsafe extern "C" fn(stream: *mut c_void) -> i64>,
    pub read_at: Option<
        unsafe extern "C" fn(
            stream: *mut c_void,
            position: i64,
            bytes: *mut u8,
            count: c_int,
        ) -> c_int,
    >,
    pub cancel: Option<unsafe extern "C" fn(stream: *mut c_void)>,
    pub close: Option<unsafe extern "C" fn(stream: *mut c_void)>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TAE_InputCallbacksV2 {
    pub input: TAE_InputCallbacks,
    pub local_path: Option<
        unsafe extern "C" fn(stream: *mut c_void, buffer: *mut c_char, capacity: usize) -> c_int,
    >,
    pub local_fd: Option<unsafe extern "C" fn(stream: *mut c_void) -> c_int>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TAE_UsbPcmCallbacks {
    pub acquire: Option<
        unsafe extern "C" fn(
            device: *const c_char,
            rate: c_int,
            channels: c_int,
            format: *const c_char,
            error: *mut c_char,
            error_size: usize,
            user_data: *mut c_void,
        ) -> c_int,
    >,
    pub valid: Option<unsafe extern "C" fn(user_data: *mut c_void) -> c_int>,
    pub release: Option<unsafe extern "C" fn(user_data: *mut c_void) -> c_int>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TAE_UsbDirectCallbacks {
    pub acquire: Option<
        unsafe extern "C" fn(
            device: *const c_char,
            rate: c_int,
            channels: c_int,
            format: *const c_char,
            bits: c_int,
            user_data: *mut c_void,
        ) -> *const c_char,
    >,
    pub configure: Option<
        unsafe extern "C" fn(profile: c_int, rate: c_int, user_data: *mut c_void) -> *const c_char,
    >,
    pub restore: Option<unsafe extern "C" fn(user_data: *mut c_void) -> *const c_char>,
    pub release: Option<unsafe extern "C" fn(user_data: *mut c_void)>,
}

#[cfg_attr(
    all(target_os = "windows", target_arch = "x86_64"),
    link(name = "twilight-audio-engine", kind = "raw-dylib")
)]
unsafe extern "C" {
    pub fn TAE_CreateEngine(out_engine: *mut TAE_EngineHandle) -> TAE_Result;
    pub fn TAE_DestroyEngine(engine: TAE_EngineHandle);

    pub fn TAE_PullBridgePcm(
        engine: TAE_EngineHandle,
        data: *mut c_float,
        frames: usize,
        info: *mut TAE_BridgePcmInfo,
    ) -> TAE_Result;
    pub fn TAE_PullBridgePcmTimeline(
        engine: TAE_EngineHandle,
        data: *mut c_float,
        frames: usize,
        info: *mut TAE_BridgePcmInfo,
        timeline: *mut c_char,
        timeline_capacity: usize,
    ) -> TAE_Result;
    pub fn TAE_SetBridgeQueueControl(
        engine: TAE_EngineHandle,
        owned: c_int,
        current_entry: *const c_char,
        next_entry: *const c_char,
    ) -> TAE_Result;
    pub fn TAE_CommitBridgeSourceControls(engine: TAE_EngineHandle) -> TAE_Result;
    pub fn TAE_SetBridgeAutoMixMode(engine: TAE_EngineHandle, mode: *const c_char) -> TAE_Result;
    pub fn TAE_PullBridgeAudio(
        engine: TAE_EngineHandle,
        data: *mut c_void,
        capacity: usize,
        frames: usize,
        info: *mut TAE_BridgeAudioInfo,
    ) -> TAE_Result;
    pub fn TAE_OpenBridgeStreamReceiver(
        backend: *const c_char,
        device: *const c_char,
        rate: c_int,
        channels: c_int,
        wire_format: c_int,
        channel_mask: u64,
        receiver: *mut TAE_BridgeReceiverHandle,
        error: *mut c_char,
        error_size: usize,
    ) -> TAE_Result;
    pub fn TAE_WriteBridgeAudio(
        receiver: TAE_BridgeReceiverHandle,
        data: *const c_void,
        bytes: usize,
    ) -> TAE_Result;
    pub fn TAE_OpenBridgeReceiver(
        backend: *const c_char,
        device: *const c_char,
        rate: c_int,
        channels: c_int,
        receiver: *mut TAE_BridgeReceiverHandle,
        error: *mut c_char,
        error_size: usize,
    ) -> TAE_Result;
    pub fn TAE_WriteBridgePcm(
        receiver: TAE_BridgeReceiverHandle,
        data: *const c_float,
        frames: usize,
    ) -> TAE_Result;
    pub fn TAE_StartBridgeReceiver(receiver: TAE_BridgeReceiverHandle) -> TAE_Result;
    pub fn TAE_PrepareBridgeTimedReceiver(receiver: TAE_BridgeReceiverHandle) -> TAE_Result;
    pub fn TAE_PrepareBridgeAdaptiveReceiver(receiver: TAE_BridgeReceiverHandle) -> TAE_Result;
    pub fn TAE_SetBridgeTimedCorrection(
        receiver: TAE_BridgeReceiverHandle,
        output_rate_ppm: c_double,
        expected_generation: u64,
    ) -> TAE_Result;
    pub fn TAE_ArmBridgeTimedReceiver(
        receiver: TAE_BridgeReceiverHandle,
        start_at_ms: c_double,
        expected_generation: u64,
        media_frame: u64,
    ) -> TAE_Result;
    pub fn TAE_EndBridgeTimedReceiver(receiver: TAE_BridgeReceiverHandle) -> TAE_Result;
    pub fn TAE_GetBridgeReceiverInfo(
        receiver: TAE_BridgeReceiverHandle,
        buffer: *mut c_char,
        capacity: usize,
        required: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_CloseBridgeReceiver(receiver: TAE_BridgeReceiverHandle);

    pub fn TAE_SetEventCallback(
        engine: TAE_EngineHandle,
        callback: TAE_EventCallback,
        user_data: *mut c_void,
    ) -> TAE_Result;
    pub fn TAE_SetStateEventsEnabled(engine: TAE_EngineHandle, enabled: c_int) -> TAE_Result;
    pub fn TAE_SetInputProvider(
        engine: TAE_EngineHandle,
        callbacks: *const TAE_InputCallbacks,
        user_data: *mut c_void,
    ) -> TAE_Result;
    pub fn TAE_SetInputProviderV2(
        engine: TAE_EngineHandle,
        callbacks: *const TAE_InputCallbacksV2,
        user_data: *mut c_void,
    ) -> TAE_Result;
    pub fn TAE_SetUsbPcmPolicy(
        engine: TAE_EngineHandle,
        callbacks: *const TAE_UsbPcmCallbacks,
        user_data: *mut c_void,
    ) -> TAE_Result;
    pub fn TAE_SetUsbDirectHost(
        engine: TAE_EngineHandle,
        callbacks: *const TAE_UsbDirectCallbacks,
        user_data: *mut c_void,
    ) -> TAE_Result;

    pub fn TAE_Play(
        engine: TAE_EngineHandle,
        source: *const c_char,
        start_time_seconds: c_double,
    ) -> TAE_Result;
    pub fn TAE_Load(
        engine: TAE_EngineHandle,
        source: *const c_char,
        start_time_seconds: c_double,
    ) -> TAE_Result;
    pub fn TAE_Pause(engine: TAE_EngineHandle) -> TAE_Result;
    pub fn TAE_SetPaused(engine: TAE_EngineHandle, paused: c_int) -> TAE_Result;
    pub fn TAE_SetPauseAtTrackEnd(engine: TAE_EngineHandle, enabled: c_int) -> TAE_Result;
    pub fn TAE_Stop(engine: TAE_EngineHandle) -> TAE_Result;
    pub fn TAE_Seek(engine: TAE_EngineHandle, position_seconds: c_double) -> TAE_Result;
    pub fn TAE_SetVolume(engine: TAE_EngineHandle, volume: c_double) -> TAE_Result;
    pub fn TAE_SetPlaybackRate(engine: TAE_EngineHandle, rate: c_double) -> TAE_Result;
    pub fn TAE_SetLoopRange(
        engine: TAE_EngineHandle,
        start_seconds: c_double,
        end_seconds: c_double,
    ) -> TAE_Result;
    pub fn TAE_SetOutputDevice(engine: TAE_EngineHandle, device_id: *const c_char) -> TAE_Result;
    pub fn TAE_SetOutputBackend(engine: TAE_EngineHandle, backend_id: *const c_char) -> TAE_Result;

    pub fn TAE_LoadQueue(
        engine: TAE_EngineHandle,
        queue_json: *const c_char,
        start_index: c_int,
    ) -> TAE_Result;
    pub fn TAE_RebindQueue(
        engine: TAE_EngineHandle,
        queue_json: *const c_char,
        start_index: c_int,
        mode: *const c_char,
        expected_item_json: *const c_char,
        expected_index: c_int,
        out_applied: *mut c_int,
    ) -> TAE_Result;
    pub fn TAE_AppendQueueItems(
        engine: TAE_EngineHandle,
        items_json: *const c_char,
        out_first_index: *mut c_int,
    ) -> TAE_Result;
    pub fn TAE_UpdateQueueItemSource(
        engine: TAE_EngineHandle,
        index: c_int,
        source: *const c_char,
    ) -> TAE_Result;
    pub fn TAE_GetQueueState(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_SelectQueueIndex(engine: TAE_EngineHandle, index: c_int) -> TAE_Result;
    pub fn TAE_Next(engine: TAE_EngineHandle) -> TAE_Result;
    pub fn TAE_Previous(engine: TAE_EngineHandle) -> TAE_Result;
    pub fn TAE_SetPlayMode(engine: TAE_EngineHandle, mode: *const c_char) -> TAE_Result;

    pub fn TAE_SetAutoMixMode(engine: TAE_EngineHandle, mode: *const c_char) -> TAE_Result;
    pub fn TAE_SelectAutoMix(
        engine: TAE_EngineHandle,
        request_json: *const c_char,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_BindBridgeAutoMixSelection(
        engine: TAE_EngineHandle,
        request_json: *const c_char,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_PrepareAutoMix(engine: TAE_EngineHandle, request_json: *const c_char) -> TAE_Result;
    pub fn TAE_SubmitAutoMix(engine: TAE_EngineHandle, plan_id: u64) -> TAE_Result;
    pub fn TAE_CancelAutoMix(engine: TAE_EngineHandle) -> TAE_Result;
    pub fn TAE_GetQueue(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_GetUpcomingTrack(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;

    pub fn TAE_SetDspConfig(engine: TAE_EngineHandle, dsp_config_json: *const c_char)
    -> TAE_Result;
    pub fn TAE_SetDspGraph(engine: TAE_EngineHandle, dsp_graph_json: *const c_char) -> TAE_Result;
    pub fn TAE_ApplyDspState(
        engine: TAE_EngineHandle,
        revision: u64,
        dsp_state_json: *const c_char,
    ) -> TAE_Result;
    pub fn TAE_SetOutputConfig(
        engine: TAE_EngineHandle,
        output_config_json: *const c_char,
    ) -> TAE_Result;
    pub fn TAE_GetDspConfig(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_GetDspGraphStatus(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_LoadImpulseResponse(engine: TAE_EngineHandle, path: *const c_char) -> TAE_Result;
    pub fn TAE_UnloadImpulseResponse(engine: TAE_EngineHandle) -> TAE_Result;
    pub fn TAE_GetConvolverInfo(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_SetEqBands(engine: TAE_EngineHandle, eq_json: *const c_char) -> TAE_Result;
    pub fn TAE_SetEqPreset(engine: TAE_EngineHandle, preset_json: *const c_char) -> TAE_Result;
    pub fn TAE_SetCrossfeedStrength(engine: TAE_EngineHandle, strength: c_double) -> TAE_Result;
    pub fn TAE_SetReplayGainMode(
        engine: TAE_EngineHandle,
        mode: *const c_char,
        preamp_db: c_double,
        fallback_db: c_double,
        clip: c_int,
    ) -> TAE_Result;
    pub fn TAE_SetDspPluginChain(engine: TAE_EngineHandle, chain_json: *const c_char)
    -> TAE_Result;
    pub fn TAE_GetDspPluginStatus(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_GetMetadata(
        engine: TAE_EngineHandle,
        source: *const c_char,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_EnumerateDevices(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_EnumerateBackends(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_GetEngineCapabilities(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_GetLastError(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_GetDiagnosticLog(
        engine: TAE_EngineHandle,
        since_sequence: u64,
        max_entries: usize,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
        next_sequence: *mut u64,
    ) -> TAE_Result;

    pub fn TAE_GetPlaybackInfo(
        engine: TAE_EngineHandle,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_GetSpectrumData(
        engine: TAE_EngineHandle,
        buffer: *mut c_float,
        point_count: usize,
        written_count: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_SetVisualizationDemand(engine: TAE_EngineHandle, enabled: c_int) -> TAE_Result;
    pub fn TAE_GetVisualizationData(
        engine: TAE_EngineHandle,
        options_json: *const c_char,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_AnalyzeBpm(
        engine: TAE_EngineHandle,
        source: *const c_char,
        options_json: *const c_char,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_AnalyzeLoudness(
        engine: TAE_EngineHandle,
        source: *const c_char,
        options_json: *const c_char,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_RenderPcmSegment(
        source: *const c_char,
        output_path: *const c_char,
        start_seconds: c_double,
        end_seconds: c_double,
        virtual_pregap_seconds: c_double,
        error_buffer: *mut c_char,
        error_capacity: usize,
    ) -> TAE_Result;
    pub fn TAE_AnalyzeAutoMix(
        engine: TAE_EngineHandle,
        source: *const c_char,
        options_json: *const c_char,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_CreateAutoMixCancel(timeout_ms: c_uint) -> TAE_AutoMixCancel;
    pub fn TAE_CancelAutoMixAnalysis(token: TAE_AutoMixCancel);
    pub fn TAE_DestroyAutoMixCancel(token: TAE_AutoMixCancel);
    pub fn TAE_AnalyzeAutoMixCancellable(
        engine: TAE_EngineHandle,
        source: *const c_char,
        options_json: *const c_char,
        token: TAE_AutoMixCancel,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_IdentifyAutoMixSource(
        engine: TAE_EngineHandle,
        source: *const c_char,
        token: TAE_AutoMixCancel,
        buffer: *mut c_char,
        buffer_size: usize,
        required_size: *mut usize,
    ) -> TAE_Result;
    pub fn TAE_GetAnalysisExecutionCount(analysis_kind: *const c_char) -> u64;
    pub fn TAE_GetVersion() -> *const c_char;
    pub fn TAE_SetDiagnosticContext(context_json: *const c_char);
    pub fn TAE_SetDebugCapture(session_id: *const c_char, directory: *const c_char);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn loads_tae_get_version_from_native_dll() {
        let ptr = unsafe { TAE_GetVersion() };
        assert!(!ptr.is_null(), "TAE_GetVersion() returned null pointer");
        let version = unsafe { CStr::from_ptr(ptr) }
            .to_str()
            .expect("TAE_GetVersion() returned invalid UTF-8");
        assert!(
            !version.is_empty(),
            "TAE_GetVersion() returned empty string"
        );
        println!("twilight-audio-engine version: {version}");
    }
}
