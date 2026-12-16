//! Bounded framed IPC protocol between the UI supervisor (`tae::host`) and
//! the isolated child process (`twilight-audio-host.exe`).

use crate::error::{EngineErrorInfo, TaeError, TaeResult};
use crate::types::{
    AudioProcessingSettings, AutoMixSelection, AutoMixSourceIdentity, BpmAnalysisResult,
    ConvolverInfo, DiagnosticLogResponse, DspGraphConfig, DspGraphStatus, LoudnessAnalysisOptions,
    LoudnessAnalysisResult, LoudnessGroupMeasurement, OutputBackend, OutputConfig, QueueItem,
    VisualizationOptions,
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};

/// Maximum framed payload size for control messages (`1 MiB`).
pub const MAX_CONTROL_FRAME_BYTES: usize = 1024 * 1024;
/// Maximum framed payload size for visualization/metadata/diagnostic/stream frames (`8 MiB`).
pub const MAX_LARGE_FRAME_BYTES: usize = 8 * 1024 * 1024;

pub const FRAME_TAG_JSON: u8 = 1;
pub const FRAME_TAG_INPUT_READ_RESPONSE: u8 = 2;

/// Writes a 4-byte LE length-prefixed frame `[len: u32 LE][tag: u8][payload...]`.
pub fn write_tagged_frame(
    writer: &mut impl Write,
    tag: u8,
    payload: &[u8],
    max_bytes: usize,
) -> io::Result<()> {
    let total_len = payload.len().checked_add(1).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "IPC frame length overflow")
    })?;
    if total_len > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("IPC frame size {total_len} exceeds limit {max_bytes}"),
        ));
    }
    let len_u32 = u32::try_from(total_len).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "IPC frame size exceeds u32")
    })?;
    writer.write_all(&len_u32.to_le_bytes())?;
    writer.write_all(&[tag])?;
    writer.write_all(payload)?;
    writer.flush()
}

/// Reads a bounded 4-byte LE length-prefixed frame `(tag, payload)`.
pub fn read_tagged_frame(reader: &mut impl Read, max_bytes: usize) -> io::Result<(u8, Vec<u8>)> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let total_len = u32::from_le_bytes(len_buf) as usize;
    if total_len == 0 || total_len > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid IPC frame length {total_len} (max {max_bytes})"),
        ));
    }
    let mut buf = vec![0u8; total_len];
    reader.read_exact(&mut buf)?;
    let tag = buf[0];
    let payload = buf[1..].to_vec();
    Ok((tag, payload))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParentToChild {
    Request { id: u64, method: HostMethod },
    InputResponse { id: u64, result: InputRpcResult },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChildToParent {
    Ready {
        pid: u32,
        engine_version: String,
    },
    FatalStartup {
        error: String,
    },
    Response {
        id: u64,
        result: Result<HostValue, HostErrorPayload>,
        #[serde(default)]
        analysis_deltas: BTreeMap<String, u64>,
    },
    Event {
        name: String,
        payload_json: String,
    },
    InputRequest {
        id: u64,
        op: InputRpcOp,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostMethod {
    Ping,
    CapabilitiesJson,
    EnumerateBackendsJson,
    EnumerateDevicesJson,
    SetOutputBackend {
        backend: OutputBackend,
    },
    SetOutputDevice {
        device_id: String,
    },
    SetOutputConfig {
        config: OutputConfig,
    },
    LoadQueue {
        items: Vec<QueueItem>,
        start_index: i32,
    },
    RebindQueue {
        items: Vec<QueueItem>,
        start_index: i32,
        mode: String,
        expected_item: Option<QueueItem>,
        expected_index: i32,
    },
    AppendQueueItems {
        items: Vec<QueueItem>,
    },
    UpdateQueueItemSource {
        index: i32,
        source: String,
    },
    QueueStateJson,
    QueueJson,
    UpcomingTrackJson,
    SelectQueueIndex {
        index: i32,
    },
    Play {
        source: String,
        start_time_seconds: f64,
    },
    Load {
        source: String,
        start_time_seconds: f64,
    },
    Pause,
    SetPaused {
        paused: bool,
    },
    SetPauseAtTrackEnd {
        enabled: bool,
    },
    Stop,
    Next,
    Previous,
    Seek {
        position_seconds: f64,
    },
    SetVolume {
        volume: f64,
    },
    SetPlaybackRate {
        rate: f64,
    },
    SetLoopRange {
        start_seconds: f64,
        end_seconds: f64,
    },
    SetPlayMode {
        mode: String,
    },
    PlaybackInfoJson,
    SetDspConfig {
        processing: AudioProcessingSettings,
    },
    DspConfig,
    SetDspGraph {
        graph: DspGraphConfig,
    },
    ApplyDspState {
        revision: u64,
        processing: AudioProcessingSettings,
        graph: DspGraphConfig,
        graph_update_mode: String,
        scene_id: Option<String>,
    },
    DspGraphStatusJson,
    WaitDspRevision {
        target_revision: u64,
        timeout_ms: u64,
    },
    LoadImpulseResponse {
        ir_path: String,
    },
    UnloadImpulseResponse,
    ConvolverInfo,
    SetVisualizationDemand {
        active: bool,
    },
    VisualizationDataJson {
        options: VisualizationOptions,
    },
    SpectrumData {
        bins: usize,
    },
    MetadataJson {
        source: String,
    },
    DiagnosticLog {
        since_sequence: u64,
        max_entries: usize,
    },
    AnalyzeBpm {
        source: String,
        options_json: Option<String>,
    },
    AnalyzeLoudness {
        source: String,
        options: LoudnessAnalysisOptions,
    },
    AnalyzeLoudnessGroup {
        options: LoudnessAnalysisOptions,
    },
    SetAutoMixMode {
        mode: String,
    },
    AnalyzeAutoMixJson {
        source: String,
        options_json: Option<String>,
        cancel_id: Option<u64>,
    },
    SelectAutoMix {
        request_json: Value,
    },
    IdentifyAutoMixSource {
        source: String,
        cancel_id: Option<u64>,
    },
    BindBridgeAutoMixSelection {
        request_json: Value,
    },
    PrepareAutoMix {
        request_json: Value,
    },
    SubmitAutoMix {
        plan_id: u64,
    },
    CancelNativeAutoMix,
    CancelAutoMix {
        cancel_id: u64,
    },
    PullBridgePcmTimeline {
        frames: usize,
        channels_hint: usize,
        timeline_capacity: usize,
    },
    PullBridgeAudio {
        frames: usize,
    },
    SetBridgeQueueControl {
        owned: bool,
        current_entry: String,
        next_entry: Option<String>,
    },
    CommitBridgeSourceControls,
    SetBridgeAutoMixMode {
        mode: String,
    },
    RenderPcmSegment {
        source: String,
        output_path: String,
        start_seconds: f64,
        end_seconds: f64,
        virtual_pregap_seconds: f64,
    },
    SetStateEventsEnabled {
        enabled: bool,
    },
    SetInputProviderEnabled {
        enabled: bool,
    },
    SetDiagnosticContext {
        context: Value,
    },
    SetDebugCapture {
        session_id: String,
        directory: String,
    },
    LastErrorInfo,
    AnalysisExecutionCount {
        kind: String,
    },
}

impl HostMethod {
    #[must_use]
    pub fn is_slow(&self) -> bool {
        matches!(
            self,
            Self::CapabilitiesJson
                | Self::EnumerateBackendsJson
                | Self::EnumerateDevicesJson
                | Self::SetOutputBackend { .. }
                | Self::SetOutputDevice { .. }
                | Self::SetOutputConfig { .. }
                | Self::LoadQueue { .. }
                | Self::RebindQueue { .. }
                | Self::AppendQueueItems { .. }
                | Self::UpdateQueueItemSource { .. }
                | Self::SelectQueueIndex { .. }
                | Self::Play { .. }
                | Self::Load { .. }
                | Self::Next
                | Self::Previous
                | Self::SetPlayMode { .. }
                | Self::SetDspConfig { .. }
                | Self::SetDspGraph { .. }
                | Self::ApplyDspState { .. }
                | Self::WaitDspRevision { .. }
                | Self::LoadImpulseResponse { .. }
                | Self::UnloadImpulseResponse
                | Self::MetadataJson { .. }
                | Self::AnalyzeBpm { .. }
                | Self::AnalyzeLoudness { .. }
                | Self::AnalyzeLoudnessGroup { .. }
                | Self::SetAutoMixMode { .. }
                | Self::AnalyzeAutoMixJson { .. }
                | Self::SelectAutoMix { .. }
                | Self::IdentifyAutoMixSource { .. }
                | Self::BindBridgeAutoMixSelection { .. }
                | Self::PrepareAutoMix { .. }
                | Self::PullBridgePcmTimeline { .. }
                | Self::PullBridgeAudio { .. }
                | Self::SetBridgeQueueControl { .. }
                | Self::CommitBridgeSourceControls
                | Self::SetBridgeAutoMixMode { .. }
                | Self::RenderPcmSegment { .. }
                | Self::SetInputProviderEnabled { .. }
                | Self::SetDiagnosticContext { .. }
                | Self::SetDebugCapture { .. }
        )
    }

    /// Methods whose host execution may open or renegotiate the output stream. A slow USB DAC or
    /// driver can keep `IAudioClient::Initialize` busy for tens of seconds while the host itself
    /// stays healthy.
    #[must_use]
    pub fn may_open_output(&self) -> bool {
        matches!(
            self,
            Self::SetOutputBackend { .. }
                | Self::SetOutputDevice { .. }
                | Self::SetOutputConfig { .. }
                | Self::LoadQueue { .. }
                | Self::RebindQueue { .. }
                | Self::SelectQueueIndex { .. }
                | Self::Play { .. }
                | Self::Load { .. }
                | Self::Next
                | Self::Previous
                | Self::SetDspConfig { .. }
                | Self::SetDspGraph { .. }
                | Self::ApplyDspState { .. }
        )
    }

    #[must_use]
    pub fn max_request_frame_bytes(&self) -> usize {
        match self {
            Self::LoadQueue { .. }
            | Self::RebindQueue { .. }
            | Self::AppendQueueItems { .. }
            | Self::ApplyDspState { .. }
            | Self::SetDspGraph { .. }
            | Self::SelectAutoMix { .. }
            | Self::PrepareAutoMix { .. }
            | Self::BindBridgeAutoMixSelection { .. } => MAX_LARGE_FRAME_BYTES,
            _ => MAX_CONTROL_FRAME_BYTES,
        }
    }

    #[must_use]
    pub fn allows_large_response(&self) -> bool {
        matches!(
            self,
            Self::VisualizationDataJson { .. }
                | Self::SpectrumData { .. }
                | Self::MetadataJson { .. }
                | Self::DiagnosticLog { .. }
                | Self::QueueJson
                | Self::QueueStateJson
                | Self::UpcomingTrackJson
                | Self::PlaybackInfoJson
                | Self::EnumerateDevicesJson
                | Self::CapabilitiesJson
                | Self::PullBridgePcmTimeline { .. }
                | Self::PullBridgeAudio { .. }
                | Self::AnalyzeAutoMixJson { .. }
                | Self::AnalyzeLoudnessGroup { .. }
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgePcmInfoWire {
    pub generation: u64,
    pub sample_rate: u32,
    pub channels: u32,
    pub frames: u32,
    pub playing: i32,
}

impl From<tae_sys::TAE_BridgePcmInfo> for BridgePcmInfoWire {
    fn from(v: tae_sys::TAE_BridgePcmInfo) -> Self {
        Self {
            generation: v.generation,
            sample_rate: v.sample_rate,
            channels: v.channels,
            frames: v.frames,
            playing: v.playing,
        }
    }
}

impl From<BridgePcmInfoWire> for tae_sys::TAE_BridgePcmInfo {
    fn from(v: BridgePcmInfoWire) -> Self {
        Self {
            generation: v.generation,
            sample_rate: v.sample_rate,
            channels: v.channels,
            frames: v.frames,
            playing: v.playing,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PulledBridgePcmWire {
    pub pcm_bytes_b64: String,
    pub pcm_info: BridgePcmInfoWire,
    pub timeline_json: String,
}

impl PulledBridgePcmWire {
    pub fn from_samples(
        samples: &[f32],
        pcm_info: tae_sys::TAE_BridgePcmInfo,
        timeline_json: String,
    ) -> Self {
        let mut raw = Vec::with_capacity(samples.len() * 4);
        for &s in samples {
            raw.extend_from_slice(&s.to_le_bytes());
        }
        Self {
            pcm_bytes_b64: base64::engine::general_purpose::STANDARD.encode(raw),
            pcm_info: pcm_info.into(),
            timeline_json,
        }
    }

    pub fn into_samples(self) -> TaeResult<(Vec<f32>, tae_sys::TAE_BridgePcmInfo, String)> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&self.pcm_bytes_b64)
            .map_err(|e| TaeError::EngineOperation(format!("invalid bridge PCM base64: {e}")))?;
        let mut samples = Vec::with_capacity(raw.len() / 4);
        for chunk in raw.chunks_exact(4) {
            samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        Ok((samples, self.pcm_info.into(), self.timeline_json))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PulledBridgeAudioWire {
    pub bytes_b64: String,
    pub pcm: BridgePcmInfoWire,
    pub wire_format: u32,
    pub channel_mask: u64,
    pub bytes_len: u32,
}

impl PulledBridgeAudioWire {
    pub fn from_bytes(bytes: &[u8], info: tae_sys::TAE_BridgeAudioInfo) -> Self {
        Self {
            bytes_b64: base64::engine::general_purpose::STANDARD.encode(bytes),
            pcm: info.pcm.into(),
            wire_format: info.wire_format,
            channel_mask: info.channel_mask,
            bytes_len: info.bytes,
        }
    }

    pub fn into_bytes(self) -> TaeResult<(Vec<u8>, tae_sys::TAE_BridgeAudioInfo)> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&self.bytes_b64)
            .map_err(|e| TaeError::EngineOperation(format!("invalid bridge audio base64: {e}")))?;
        let info = tae_sys::TAE_BridgeAudioInfo {
            pcm: self.pcm.into(),
            wire_format: self.wire_format,
            channel_mask: self.channel_mask,
            bytes: self.bytes_len,
        };
        Ok((bytes, info))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostValue {
    Unit,
    Bool(bool),
    I32(i32),
    U64(u64),
    String(String),
    F32Vec(Vec<f32>),
    AudioProcessingSettings(AudioProcessingSettings),
    DspGraphStatus(DspGraphStatus),
    ConvolverInfo(ConvolverInfo),
    DiagnosticLog(DiagnosticLogResponse),
    Bpm(BpmAnalysisResult),
    Loudness(LoudnessAnalysisResult),
    LoudnessGroup(LoudnessGroupMeasurement),
    AutoMixSelection(AutoMixSelection),
    AutoMixSourceIdentity(AutoMixSourceIdentity),
    Value(Value),
    LastErrorInfo(Option<EngineErrorInfo>),
    PulledBridgePcm(Option<PulledBridgePcmWire>),
    PulledBridgeAudio(PulledBridgeAudioWire),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostErrorPayload {
    pub kind: String,
    pub message: String,
    #[serde(default)]
    pub status: Option<i32>,
    #[serde(default)]
    pub info: Option<EngineErrorInfo>,
}

impl HostErrorPayload {
    #[must_use]
    pub fn from_tae_error(err: &TaeError) -> Self {
        let kind = match err {
            TaeError::InvalidArgument => "InvalidArgument",
            TaeError::NotInitialized => "NotInitialized",
            TaeError::BackendUnavailable => "BackendUnavailable",
            TaeError::InternalError => "InternalError",
            TaeError::UnknownStatus(_) => "UnknownStatus",
            TaeError::Native { .. } => "Native",
            TaeError::NullPointer => "NullPointer",
            TaeError::DeviceNotFound(_) => "DeviceNotFound",
            TaeError::BackendNotReady(_) => "BackendNotReady",
            TaeError::Cancelled => "Cancelled",
            _ => "EngineOperation",
        }
        .to_string();
        match err {
            TaeError::Native {
                status,
                info,
                detail,
            } => Self {
                kind,
                message: detail.clone(),
                status: Some(*status),
                info: info.as_deref().cloned(),
            },
            TaeError::UnknownStatus(code) => Self {
                kind,
                message: err.to_string(),
                status: Some(*code),
                info: None,
            },
            _ => Self {
                kind,
                message: err.to_string(),
                status: None,
                info: None,
            },
        }
    }

    #[must_use]
    pub fn into_tae_error(self) -> TaeError {
        match self.kind.as_str() {
            "InvalidArgument" => TaeError::InvalidArgument,
            "NotInitialized" => TaeError::NotInitialized,
            "BackendUnavailable" => TaeError::BackendUnavailable,
            "InternalError" => TaeError::InternalError,
            "UnknownStatus" => TaeError::UnknownStatus(self.status.unwrap_or(-1)),
            "Native" => TaeError::Native {
                status: self.status.unwrap_or(4),
                info: self.info.map(Box::new),
                detail: self.message,
            },
            "NullPointer" => TaeError::NullPointer,
            "DeviceNotFound" => TaeError::DeviceNotFound(self.message),
            "BackendNotReady" => TaeError::BackendNotReady(self.message),
            "Cancelled" => TaeError::Cancelled,
            _ => TaeError::EngineOperation(self.message),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputRpcOp {
    Open {
        source: String,
    },
    Size {
        stream_id: u64,
    },
    ReadAt {
        stream_id: u64,
        offset: u64,
        count: usize,
    },
    Cancel {
        stream_id: u64,
    },
    Close {
        stream_id: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputRpcResult {
    Opened {
        stream_id: Option<u64>,
        local_path: Option<String>,
    },
    Size(i64),
    Unit,
}

pub fn encode_input_read_response(id: u64, code: i32, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + bytes.len());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&code.to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

pub fn decode_input_read_response(payload: &[u8]) -> io::Result<(u64, i32, &[u8])> {
    if payload.len() < 12 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "truncated binary InputReadResponse frame",
        ));
    }
    let id = u64::from_le_bytes(payload[0..8].try_into().unwrap());
    let code = i32::from_le_bytes(payload[8..12].try_into().unwrap());
    Ok((id, code, &payload[12..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automix_large_payload_methods_use_large_frame_cap_and_slow_lane() {
        let select = HostMethod::SelectAutoMix {
            request_json: serde_json::json!({}),
        };
        let prepare = HostMethod::PrepareAutoMix {
            request_json: serde_json::json!({}),
        };
        let bind = HostMethod::BindBridgeAutoMixSelection {
            request_json: serde_json::json!({}),
        };

        assert_eq!(select.max_request_frame_bytes(), MAX_LARGE_FRAME_BYTES);
        assert_eq!(prepare.max_request_frame_bytes(), MAX_LARGE_FRAME_BYTES);
        assert_eq!(bind.max_request_frame_bytes(), MAX_LARGE_FRAME_BYTES);
        assert!(select.is_slow());
        assert!(prepare.is_slow());
        assert!(bind.is_slow());
    }
}
