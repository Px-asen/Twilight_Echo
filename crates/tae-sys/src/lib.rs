//! Raw C ABI bindings to `twilight-audio-engine` (`audio-engine/include/twilight_audio_engine.h`)
//! and native DSP plugins (`audio-engine/include/twilight_audio_dsp_plugin.h`).
//!
//! Uses Windows x64 `raw-dylib` linking so downstream crates can build without an `.lib` import
//! archive while resolving `twilight-audio-engine.dll` at runtime.

#![allow(non_camel_case_types)]

use core::ffi::{c_char, c_double, c_float, c_int, c_uint, c_void};

// ============================================================================
// Core Engine Opaque Handles, Wire Constants & Bridge Structs
// ============================================================================

pub type TAE_EngineHandle = *mut c_void;
pub type TAE_BridgeReceiverHandle = *mut c_void;
pub type TAE_AutoMixCancel = *mut c_void;

/// Bridge v2 wire format codes (`TAE_BridgeAudioInfo::wire_format`).
pub const TAE_BRIDGE_WIRE_FLOAT32_LE: u32 = 1;
pub const TAE_BRIDGE_WIRE_DOP_INT24_LE: u32 = 2;
pub const TAE_BRIDGE_WIRE_DSD_LSB: u32 = 3;
pub const TAE_BRIDGE_WIRE_DSD_MSB: u32 = 4;
pub const TAE_BRIDGE_WIRE_DSD_NER8: u32 = 5;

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

// ============================================================================
// Host Seekable Input & Android USB Direct Callbacks
// ============================================================================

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

// ============================================================================
// Native DSP Plugin C ABI v1 & v2 (`twilight_audio_dsp_plugin.h`)
// ============================================================================

pub const TAE_DSP_PLUGIN_ABI_VERSION: u32 = 1;
pub const TAE_DSP_PLUGIN_ABI_VERSION_V2: u32 = 2;

pub type tae_dsp_plugin_handle = *mut c_void;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum tae_dsp_result {
    TAE_DSP_RESULT_OK = 0,
    TAE_DSP_RESULT_BYPASS = 1,
    TAE_DSP_RESULT_ERROR = 2,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum tae_dsp_sample_format {
    TAE_DSP_SAMPLE_FLOAT32_INTERLEAVED = 1,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum tae_dsp_parameter_type {
    TAE_DSP_PARAMETER_BOOL = 1,
    TAE_DSP_PARAMETER_INT = 2,
    TAE_DSP_PARAMETER_FLOAT = 3,
    TAE_DSP_PARAMETER_ENUM = 4,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct tae_dsp_audio_format {
    pub sample_rate: u32,
    pub channels: u32,
    pub sample_format: tae_dsp_sample_format,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct tae_dsp_parameter_info {
    pub id: *const c_char,
    pub name: *const c_char,
    pub r#type: tae_dsp_parameter_type,
    pub default_value: c_double,
    pub min_value: c_double,
    pub max_value: c_double,
    pub step: c_double,
    pub unit: *const c_char,
    pub enum_values_json: *const c_char,
}

pub type tae_dsp_create_fn =
    Option<unsafe extern "C" fn(out_handle: *mut tae_dsp_plugin_handle) -> tae_dsp_result>;
pub type tae_dsp_destroy_fn = Option<unsafe extern "C" fn(handle: tae_dsp_plugin_handle)>;
pub type tae_dsp_prepare_fn = Option<
    unsafe extern "C" fn(
        handle: tae_dsp_plugin_handle,
        format: *const tae_dsp_audio_format,
    ) -> tae_dsp_result,
>;
pub type tae_dsp_process_fn = Option<
    unsafe extern "C" fn(
        handle: tae_dsp_plugin_handle,
        interleaved: *mut c_float,
        frames: u32,
    ) -> tae_dsp_result,
>;
pub type tae_dsp_set_param_fn = Option<
    unsafe extern "C" fn(
        handle: tae_dsp_plugin_handle,
        id: *const c_char,
        value: c_double,
    ) -> tae_dsp_result,
>;
pub type tae_dsp_reset_fn =
    Option<unsafe extern "C" fn(handle: tae_dsp_plugin_handle) -> tae_dsp_result>;
pub type tae_dsp_flush_fn = Option<
    unsafe extern "C" fn(
        handle: tae_dsp_plugin_handle,
        interleaved: *mut c_float,
        inout_frames: *mut u32,
    ) -> tae_dsp_result,
>;

pub const TAE_DSP_CHANNEL_LAYOUT_MONO: u32 = 1 << 0;
pub const TAE_DSP_CHANNEL_LAYOUT_STEREO: u32 = 1 << 1;
pub const TAE_DSP_CHANNEL_LAYOUT_5_1: u32 = 1 << 2;
pub const TAE_DSP_CHANNEL_LAYOUT_7_1: u32 = 1 << 3;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum tae_dsp_channel_layout_mask {
    TAE_DSP_CHANNEL_LAYOUT_MONO = 1 << 0,
    TAE_DSP_CHANNEL_LAYOUT_STEREO = 1 << 1,
    TAE_DSP_CHANNEL_LAYOUT_5_1 = 1 << 2,
    TAE_DSP_CHANNEL_LAYOUT_7_1 = 1 << 3,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct tae_dsp_plugin_info {
    pub struct_size: u32,
    pub tae_plugin_abi_version: u32,
    pub id: *const c_char,
    pub name: *const c_char,
    pub version: *const c_char,
    pub parameter_count: u32,
    pub parameters: *const tae_dsp_parameter_info,
    pub create: tae_dsp_create_fn,
    pub destroy: tae_dsp_destroy_fn,
    pub prepare: tae_dsp_prepare_fn,
    pub process: tae_dsp_process_fn,
    pub set_param: tae_dsp_set_param_fn,
    pub reset: tae_dsp_reset_fn,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct tae_dsp_plugin_info_v2 {
    pub struct_size: u32,
    pub tae_plugin_abi_version: u32,
    pub id: *const c_char,
    pub name: *const c_char,
    pub version: *const c_char,
    pub parameter_count: u32,
    pub parameters: *const tae_dsp_parameter_info,
    pub create: tae_dsp_create_fn,
    pub destroy: tae_dsp_destroy_fn,
    pub prepare: tae_dsp_prepare_fn,
    pub process: tae_dsp_process_fn,
    pub set_param: tae_dsp_set_param_fn,
    pub reset: tae_dsp_reset_fn,
    pub supported_channel_layouts: u32,
    pub minimum_sample_rate: u32,
    pub maximum_sample_rate: u32,
    pub latency_frames: u32,
    pub tail_frames: u32,
    pub flush: tae_dsp_flush_fn,
}

pub type tae_plugin_get_info_fn = Option<unsafe extern "C" fn() -> *const tae_dsp_plugin_info>;

const _: () = {
    assert!(
        core::mem::size_of::<tae_dsp_plugin_info_v2>()
            > core::mem::size_of::<tae_dsp_plugin_info>()
    );
    assert!(
        core::mem::offset_of!(tae_dsp_plugin_info_v2, supported_channel_layouts)
            == core::mem::size_of::<tae_dsp_plugin_info>()
    );
};

// ============================================================================
// Exported `twilight-audio-engine.dll` Functions (`twilight_audio_engine.h`)
// ============================================================================

#[cfg_attr(
    all(target_os = "windows", target_arch = "x86_64"),
    link(name = "twilight-audio-engine", kind = "raw-dylib")
)]
#[cfg_attr(any(target_os = "linux", target_os = "macos"), link(name = "twilight-audio-engine"))]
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
    use std::ptr;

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

    #[test]
    fn creates_and_destroys_native_engine_and_cancel_token() {
        let mut engine: TAE_EngineHandle = ptr::null_mut();
        let res = unsafe { TAE_CreateEngine(&mut engine) };
        assert_eq!(res, TAE_Result::TAE_RESULT_OK);
        assert!(!engine.is_null());

        let cancel = unsafe { TAE_CreateAutoMixCancel(5000) };
        assert!(!cancel.is_null());
        unsafe {
            TAE_CancelAutoMixAnalysis(cancel);
            TAE_DestroyAutoMixCancel(cancel);
            TAE_DestroyEngine(engine);
        }
    }

    #[test]
    fn dsp_plugin_v2_abi_layout_matches_c_header() {
        assert_eq!(TAE_DSP_PLUGIN_ABI_VERSION, 1);
        assert_eq!(TAE_DSP_PLUGIN_ABI_VERSION_V2, 2);
        assert_eq!(
            core::mem::offset_of!(tae_dsp_plugin_info_v2, supported_channel_layouts),
            core::mem::size_of::<tae_dsp_plugin_info>()
        );
        assert_eq!(TAE_BRIDGE_WIRE_FLOAT32_LE, 1);
        assert_eq!(TAE_BRIDGE_WIRE_DSD_NER8, 5);
    }
}
