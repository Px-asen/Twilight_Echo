//! Strongly-typed data contracts matching `twilight-audio-engine.dll` JSON protocols.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

fn de_f64_or_null<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(deserializer)?.unwrap_or(0.0))
}

fn de_string_or_int<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    struct Visitor;
    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = String;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("string, integer, or null")
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
        fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(v)
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
    }
    deserializer.deserialize_any(Visitor)
}

const fn default_true() -> bool {
    true
}
const fn default_one_f64() -> f64 {
    1.0
}
const fn default_buffer_ms() -> u32 {
    80
}
const fn default_dsd_pcm_rate() -> u32 {
    88_200
}
const fn default_crossfade_ms() -> u32 {
    2500
}
const fn default_crossfeed_strength() -> f64 {
    0.0
}
const fn default_limiter_ceiling_db() -> f64 {
    -0.1
}
const fn default_fft_resolution() -> usize {
    8192
}
const fn default_headroom_gain_db() -> f64 {
    -3.0
}
const fn default_loudnorm_target_lufs() -> f64 {
    -23.0
}
const fn default_loudnorm_peak_ceiling_db() -> f64 {
    -1.0
}
const fn default_crossfeed_delay_ms() -> f64 {
    0.35
}
const fn default_crossfeed_cutoff_hz() -> f64 {
    700.0
}
const fn default_limiter_attack_ms() -> f64 {
    0.2
}
const fn default_limiter_release_ms() -> f64 {
    80.0
}
const fn default_limiter_lookahead_ms() -> f64 {
    1.0
}
const fn default_eq_q() -> f64 {
    1.0
}
const fn default_dsp_version() -> u32 {
    1
}

/// Playback transport state reported by `GetPlaybackInfo` (`TwilightAudioEngine.cpp:31-41`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackState {
    #[default]
    Stopped,
    Paused,
    Playing,
    Buffering,
    Error,
}

/// Native output backend identifier used by `TAE_SetOutputBackend` / `OutputConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum OutputBackend {
    #[default]
    Auto,
    Wasapi,
    WasapiShared,
    WasapiExclusive,
    Asio,
    Coreaudio,
    CoreaudioExclusive,
    Alsa,
    Oboe,
    Audiounit,
    Pulse,
    Pipewire,
    Null,
    Other(String),
}

impl OutputBackend {
    /// Native shared route for desktop playback and secondary sound effects.
    pub const fn desktop_default() -> Self {
        if cfg!(target_os = "macos") { Self::Coreaudio }
        else if cfg!(target_os = "linux") { Self::Alsa }
        else { Self::Wasapi }
    }

    pub fn family(&self) -> &str {
        match self {
            Self::WasapiExclusive | Self::WasapiShared => "wasapi",
            Self::CoreaudioExclusive => "coreaudio",
            _ => self.as_str(),
        }
    }

    pub fn is_desktop_choice(&self) -> bool {
        matches!(self, Self::Wasapi | Self::Asio | Self::Coreaudio | Self::Alsa)
    }

    /// Parses a wire string into an [`OutputBackend`].
    #[must_use]
    pub fn from_wire(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Self::Auto,
            "wasapi" => Self::Wasapi,
            "wasapi-shared" => Self::WasapiShared,
            "wasapi-exclusive" => Self::WasapiExclusive,
            "asio" => Self::Asio,
            "coreaudio" => Self::Coreaudio,
            "coreaudio-exclusive" => Self::CoreaudioExclusive,
            "alsa" => Self::Alsa,
            "oboe" => Self::Oboe,
            "audiounit" => Self::Audiounit,
            "pulse" => Self::Pulse,
            "pipewire" => Self::Pipewire,
            "null" => Self::Null,
            other => Self::Other(other.to_string()),
        }
    }

    /// Canonical wire string understood by `twilight-audio-engine.dll`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Auto => "auto",
            Self::Wasapi => "wasapi",
            Self::WasapiShared => "wasapi-shared",
            Self::WasapiExclusive => "wasapi-exclusive",
            Self::Asio => "asio",
            Self::Coreaudio => "coreaudio",
            Self::CoreaudioExclusive => "coreaudio-exclusive",
            Self::Alsa => "alsa",
            Self::Oboe => "oboe",
            Self::Audiounit => "audiounit",
            Self::Pulse => "pulse",
            Self::Pipewire => "pipewire",
            Self::Null => "null",
            Self::Other(s) => s.as_str(),
        }
    }

    /// Returns true if this backend requires explicit ASIO device selection.
    #[must_use]
    pub fn is_asio(&self) -> bool {
        matches!(self, Self::Asio)
    }

    /// Returns true if this backend represents an exclusive hardware path.
    #[must_use]
    pub fn is_exclusive_capable(&self) -> bool {
        matches!(
            self,
            Self::WasapiExclusive | Self::Asio | Self::CoreaudioExclusive
        )
    }
}

impl std::fmt::Display for OutputBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for OutputBackend {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for OutputBackend {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_wire(&s))
    }
}

/// DSD transport handling mode (`DspChain.cpp:60-68`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DsdMode {
    #[default]
    Auto,
    Pcm,
    Dop,
    Native,
}

impl DsdMode {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Pcm => "pcm",
            Self::Dop => "dop",
            Self::Native => "native",
        }
    }
}

/// DSD target rate policy (`"pcm-fallback"`, `"exact"`, `"downrate"`, `"native"`, or rate multiple).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DsdRatePolicy {
    #[default]
    Native,
    Multiple(u32),
}

impl Serialize for DsdRatePolicy {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Native => serializer.serialize_str("native"),
            Self::Multiple(rate) => serializer.serialize_u32(*rate),
        }
    }
}

impl<'de> Deserialize<'de> for DsdRatePolicy {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = DsdRatePolicy;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("\"native\", policy string, or DSD rate factor integer")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if v.eq_ignore_ascii_case("native")
                    || v.eq_ignore_ascii_case("pcm-fallback")
                    || v.eq_ignore_ascii_case("exact")
                    || v.eq_ignore_ascii_case("downrate")
                    || v.trim().is_empty()
                {
                    Ok(DsdRatePolicy::Native)
                } else if let Ok(n) = v.trim().parse::<u32>() {
                    Ok(DsdRatePolicy::Multiple(n))
                } else {
                    Err(E::custom(format!("invalid dsdRatePolicy: {v}")))
                }
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(DsdRatePolicy::Multiple(v as u32))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                if v <= 0 {
                    Ok(DsdRatePolicy::Native)
                } else {
                    Ok(DsdRatePolicy::Multiple(v as u32))
                }
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

/// Resampling behavior mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ResampleMode {
    #[default]
    Adaptive,
    Fixed,
    Passthrough,
}

/// Resampler quality preset matching `DspChain.cpp:123-133, 269-283`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ResamplerQuality {
    #[default]
    Native,
    High,
    Ultra,
    #[serde(alias = "soxr-hq")]
    SoxrHq,
    #[serde(alias = "soxr-vhq")]
    SoxrVhq,
}

/// Resampler phase mode (`DspChain.cpp:311-331`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ResampleFilter {
    #[default]
    Linear,
    Minimum,
    LinearSmooth,
    MinimumSmooth,
}

/// Output word-length reduction / dither mode matching `DspChain.cpp:135-141, 297-309`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DitherMode {
    #[default]
    Off,
    #[serde(alias = "triangular")]
    Tpdf,
    #[serde(alias = "highpass-tpdf")]
    HighpassTpdf,
    #[serde(alias = "noise-shaped")]
    NoiseShaped,
}

/// Target sample-rate mode (`DspChain.cpp:333-353`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum TargetSampleRateMode {
    #[default]
    Device,
    Fixed,
    MaxPcm,
    PowerOf2,
}

/// ReplayGain / Loudnorm mode matching `DspChain.cpp:51-57`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReplayGainMode {
    #[default]
    Off,
    Track,
    Album,
    Loudnorm,
}

/// Track CUE subrange `[start_ms, end_ms]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CueRange {
    #[serde(default)]
    pub start_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u64>,
}

/// ReplayGain tags attached to a queue item or audio file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReplayGainTags {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_gain_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_gain_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_lufs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_lufs: Option<f64>,
}

/// Queue entry consumed by `TAE_LoadQueue` / `TAE_RebindQueue`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    /// SQLite occurrence understood by the bridge source timeline, independent of the existing id contract.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub queue_entry_id:Option<String>,

    /// Last occurrence in the logical SQLite order, independent of the two-slot native lookahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logical_queue_end: Option<bool>,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, alias = "duration", skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_range: Option<CueRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_start_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_end_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_virtual_pregap_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_track: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain: Option<ReplayGainTags>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_integrated_lufs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_true_peak_db: Option<f64>,
    #[serde(
        default,
        rename = "replayGainTrackGainDb",
        alias = "replayGainTrackDb",
        skip_serializing_if = "Option::is_none"
    )]
    pub replay_gain_track_db: Option<f64>,
    #[serde(
        default,
        rename = "replayGainAlbumGainDb",
        alias = "replayGainAlbumDb",
        skip_serializing_if = "Option::is_none"
    )]
    pub replay_gain_album_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain_track_peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain_album_peak: Option<f64>,
}

/// Queue state returned by `TAE_GetQueueState` (`TwilightAudioEngine.cpp:1655-1664`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueState {
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub size: usize,
    #[serde(default)]
    pub current_index: i32,
    #[serde(default)]
    pub upcoming_index: i32,
    #[serde(default)]
    pub play_mode: String,
}

/// Latency breakdown emitted by `writeLatencyInfoJson` (`TwilightAudioEngine.cpp:59-65`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LatencyInfo {
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub buffer_latency_ms: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub output_latency_ms: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub total_latency_ms: f64,
}

/// Detailed hardware, decode-health & DSD diagnostics emitted by `writeDiagnosticsJson`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OutputDiagnostics {
    #[serde(default)]
    pub decode_health_available: bool,
    #[serde(default)]
    pub decode_stream_token: u64,
    #[serde(default)]
    pub decode_running: bool,
    #[serde(default)]
    pub decode_eof: bool,
    #[serde(default)]
    pub decode_stop_requested: bool,
    #[serde(default)]
    pub decode_buffered_frames: u64,
    #[serde(default)]
    pub decode_produced_frames: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub decode_last_progress_age_ms: f64,
    #[serde(default)]
    pub decode_stage: String,
    #[serde(default)]
    pub live_render_state: i64,
    #[serde(default)]
    pub live_rendered_frames: u64,
    #[serde(default)]
    pub live_render_callback_count: u64,
    #[serde(default)]
    pub asio_helper_callback_count: u64,
    #[serde(default)]
    pub asio_helper_underrun_count: u64,
    #[serde(default)]
    pub asio_helper_buffer_drop_count: u64,
    #[serde(default)]
    pub session_underrun_count: u64,
    #[serde(default)]
    pub session_buffer_drop_count: u64,
    #[serde(default)]
    pub session_recovery_count: u64,
    #[serde(default)]
    pub lifetime_underrun_count: u64,
    #[serde(default)]
    pub lifetime_buffer_drop_count: u64,
    #[serde(default)]
    pub lifetime_recovery_count: u64,
    #[serde(default)]
    pub driver_restart_count: u64,
    #[serde(default)]
    pub device_lost_count: u64,
    #[serde(default)]
    pub driver_xrun_count: u64,
    #[serde(default)]
    pub dsd_idle_frame_count: u64,
    #[serde(default)]
    pub dsd_short_read_count: u64,
    #[serde(default)]
    pub dsd_transport: String,
    #[serde(default)]
    pub dsd_source_bit_order: String,
    #[serde(default)]
    pub dsd_source_packing: String,
    #[serde(default)]
    pub requested_wire_format: String,
    #[serde(default)]
    pub actual_wire_format: String,
    #[serde(default)]
    pub container_bits: u32,
    #[serde(default)]
    pub valid_bits: u32,
    #[serde(default)]
    pub block_align: u32,
    #[serde(default)]
    pub semantic_sample_rate: u32,
    #[serde(default)]
    pub transport_sample_rate: u32,
    #[serde(default)]
    pub typed_raw_path: bool,
    #[serde(default)]
    pub processing_bypassed: bool,
    #[serde(default)]
    pub native_dsd_negotiation: String,
    #[serde(default)]
    pub asio_startup_summary: String,
    #[serde(default)]
    pub wire_little_endian: bool,
    #[serde(default)]
    pub dop_runtime_evidence: String,
    #[serde(default)]
    pub quirk_registry_state: String,
    #[serde(default)]
    pub quirk_fingerprint: String,
    #[serde(default)]
    pub quirk_applied: String,
    #[serde(default)]
    pub dsd_mute_state: String,
    #[serde(default)]
    pub dsd_mute_transition: String,
    #[serde(default)]
    pub dsd_mute_pre_roll_frames: u64,
    #[serde(default)]
    pub dsd_mute_post_roll_frames: u64,
    #[serde(default)]
    pub dsd_mute_timeout_frames: u64,
    #[serde(default)]
    pub dsd_mute_fallback: String,
    #[serde(default)]
    pub first_buffer_summary: String,
    #[serde(default)]
    pub process_architecture: String,
    #[serde(default)]
    pub asio_build_enabled: bool,
    #[serde(default)]
    pub asio_environment_disabled: bool,
    #[serde(default, rename = "asioRegisteredDriverCount32")]
    pub asio_registered_driver_count_32: u32,
    #[serde(default, rename = "asioRegisteredDriverCount64")]
    pub asio_registered_driver_count_64: u32,
    #[serde(default, rename = "asioLoadableDriverCount64")]
    pub asio_loadable_driver_count_64: u32,
    #[serde(default, rename = "asioLoadableDriverCount32")]
    pub asio_loadable_driver_count_32: u32,
    #[serde(default)]
    pub asio_helper_architecture: String,
    #[serde(default)]
    pub dsd_route_override_active: bool,
    #[serde(default)]
    pub dsd_route_backend: String,
    #[serde(default)]
    pub dsd_route_device: String,
    #[serde(default)]
    pub dsd_route_fallback_reason: String,
    #[serde(default)]
    pub last_error: String,
}

/// Real-time callback timing snapshot emitted by `writeRenderPerformanceJson`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RenderPerformanceSnapshot {
    #[serde(default)]
    pub callback_count: u64,
    #[serde(default)]
    pub total_callback_nanoseconds: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub mean_callback_nanoseconds: f64,
    #[serde(default)]
    pub peak_callback_nanoseconds: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub p999_deadline_ratio_upper: f64,
    #[serde(default)]
    pub total_deadline_nanoseconds: u64,
    #[serde(default)]
    pub deadline_miss_count: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub callback_deadline_load_percent: f64,
}

/// Format conversion summary emitted inside `OutputInfo` (`TwilightAudioEngine.cpp:453-457`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConversionInfo {
    #[serde(default)]
    pub sample_format_converted: bool,
    #[serde(default)]
    pub sample_rate_converted: bool,
    #[serde(default)]
    pub channel_layout_converted: bool,
    #[serde(default)]
    pub source: String,
}

/// Full output pipeline state nested inside `PlaybackInfo` (`TwilightAudioEngine.cpp:441-537`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    #[serde(default)]
    pub exclusive: bool,
    #[serde(default)]
    pub output_released: bool,
    #[serde(default)]
    pub usb_pcm_preference_accepted: bool,
    #[serde(default)]
    pub usb_pcm_format_matched: bool,
    #[serde(default)]
    pub access_mode: String,
    #[serde(default)]
    pub supports_output_perfect: bool,
    #[serde(default)]
    pub source_exact: bool,
    #[serde(default)]
    pub output_perfect: bool,
    #[serde(default)]
    pub pcm_passthrough: bool,
    #[serde(default)]
    pub resampled: bool,
    #[serde(default)]
    pub provider_implementation: String,
    #[serde(default)]
    pub conversion_info: ConversionInfo,
    #[serde(default)]
    pub is_dsd: bool,
    #[serde(default)]
    pub dsd_mode: String,
    #[serde(default)]
    pub dsd_rate: u32,
    #[serde(default)]
    pub actual_dsd_rate: u32,
    #[serde(default)]
    pub dsd_rate_policy: String,
    #[serde(default)]
    pub dsd_conversion: String,
    #[serde(default)]
    pub dsd_conversion_reason: String,
    #[serde(default)]
    pub output_sample_rate: u32,
    #[serde(default)]
    pub output_bit_depth: u32,
    #[serde(default)]
    pub output_channels: u32,
    #[serde(default)]
    pub output_sample_format: String,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub actual_backend: String,
    #[serde(default)]
    pub device_path_kind: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub actual_device_name: String,
    #[serde(default)]
    pub actual_device_id: String,
    #[serde(default)]
    pub driver_name: String,
    #[serde(default)]
    pub actual_driver_name: String,
    #[serde(default)]
    pub driver_version: u64,
    #[serde(default)]
    pub actual_driver_version: u64,
    #[serde(default)]
    pub actual_output_format: String,
    #[serde(default)]
    pub actual_sample_rate: u32,
    #[serde(default)]
    pub actual_bit_depth: u32,
    #[serde(default)]
    pub actual_channels: u32,
    #[serde(default)]
    pub requested_sample_rate: u32,
    #[serde(default)]
    pub requested_sample_format: String,
    #[serde(default)]
    pub hardware_sample_rate: u32,
    #[serde(default)]
    pub hardware_bit_depth: u32,
    #[serde(default)]
    pub hardware_channels: u32,
    #[serde(default)]
    pub hardware_sample_format: String,
    #[serde(default)]
    pub perfect_reason_code: String,
    #[serde(default)]
    pub capability_reason: String,
    #[serde(default)]
    pub driver_dop_capable: bool,
    #[serde(default)]
    pub driver_native_dsd_capable: bool,
    #[serde(default)]
    pub driver_dop_carrier_sample_rates: Vec<u32>,
    #[serde(default)]
    pub driver_dop_carrier_formats: Vec<String>,
    #[serde(default)]
    pub driver_native_dsd_sample_rates: Vec<u32>,
    #[serde(default)]
    pub native_dsd_runtime_state: String,
    #[serde(default)]
    pub native_dsd_requested_rate: u32,
    #[serde(default)]
    pub native_dsd_actual_rate: u32,
    #[serde(default)]
    pub native_dsd_channels: u32,
    #[serde(default)]
    pub native_dsd_explicitly_capable: bool,
    #[serde(default)]
    pub native_dsd_advertised_sample_rates: Vec<u32>,
    #[serde(default)]
    pub native_dsd_runtime_reason: String,
    #[serde(default)]
    pub buffer_size_frames: u64,
    #[serde(default)]
    pub latency_frames: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub latency_ms: f64,
    #[serde(default)]
    pub latency_info: LatencyInfo,
    #[serde(default)]
    pub channel_routing_mode: String,
    #[serde(default)]
    pub perfect_reason: String,
    #[serde(default)]
    pub diagnostics: OutputDiagnostics,
    #[serde(default)]
    pub render_performance: RenderPerformanceSnapshot,
    #[serde(default)]
    pub device_recovered: bool,
    #[serde(default)]
    pub recovery_count: u64,
    #[serde(default)]
    pub native_dsp: Value,
}

/// Gapless/natural transition boundary counters emitted in `PlaybackInfo`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NaturalBoundaries {
    #[serde(default)]
    pub track_serial: u64,
    #[serde(default)]
    pub queue_serial: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub track_time_ms: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub queue_time_ms: f64,
}

/// Complete playback snapshot returned by `TAE_GetPlaybackInfo` (`TwilightAudioEngine.cpp:405-610`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackInfo {
    #[serde(default)]
    pub state: PlaybackState,
    #[serde(default)]
    pub buffering: bool,
    /// Current playback position in seconds.
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub position: f64,
    /// Total stream duration in seconds.
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub duration: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub volume: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub playback_rate: f64,
    #[serde(default)]
    pub requested_config_revision: u64,
    #[serde(default)]
    pub applied_config_revision: u64,
    #[serde(default)]
    pub queue_index: i32,
    #[serde(default)]
    pub queue_revision: u64,
    #[serde(default)]
    pub natural_boundaries: NaturalBoundaries,
    #[serde(default)]
    pub upcoming_queue_index: i32,
    #[serde(default)]
    pub play_mode: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub codec: String,
    #[serde(default)]
    pub bitrate: u64,
    #[serde(default)]
    pub source_sample_rate: u32,
    #[serde(default)]
    pub source_channels: u32,
    #[serde(default)]
    pub source_channel_mask: String,
    #[serde(default)]
    pub source_bit_depth: u32,
    #[serde(default)]
    pub decoded_sample_rate: u32,
    #[serde(default)]
    pub decoded_bit_depth: u32,
    #[serde(default)]
    pub decoded_channels: u32,
    #[serde(default)]
    pub decoded_channel_mask: String,
    #[serde(default)]
    pub output_channel_mask: String,
    #[serde(default)]
    pub decoded_sample_format: String,
    #[serde(default)]
    pub output_backend: String,
    #[serde(default)]
    pub output_device: String,
    #[serde(default)]
    pub output_info: OutputInfo,
    #[serde(default)]
    pub actual_backend: String,
    #[serde(default)]
    pub driver_name: String,
    #[serde(default)]
    pub driver_version: u64,
    #[serde(default)]
    pub actual_output_format: String,
    #[serde(default)]
    pub actual_sample_rate: u32,
    #[serde(default)]
    pub actual_bit_depth: u32,
    #[serde(default)]
    pub actual_channels: u32,
    #[serde(default)]
    pub buffer_size_frames: u64,
    #[serde(default)]
    pub latency_frames: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub latency_ms: f64,
    #[serde(default)]
    pub latency_info: LatencyInfo,
    #[serde(default)]
    pub channel_routing_mode: String,
    #[serde(default)]
    pub diagnostics: OutputDiagnostics,
    #[serde(default)]
    pub render_performance: RenderPerformanceSnapshot,
    #[serde(default)]
    pub device_recovered: bool,
    #[serde(default)]
    pub recovery_count: u64,
    #[serde(default)]
    pub output_sample_rate: u32,
    #[serde(default)]
    pub output_bit_depth: u32,
    #[serde(default)]
    pub channel_count: u32,
    #[serde(default)]
    pub supports_output_perfect: bool,
    #[serde(default)]
    pub source_exact: bool,
    #[serde(default)]
    pub output_perfect: bool,
    #[serde(default)]
    pub pcm_passthrough: bool,
    #[serde(default)]
    pub dsp_active: bool,
    #[serde(default)]
    pub replay_gain_active: bool,
    #[serde(default)]
    pub loudnorm_active: bool,
    #[serde(default)]
    pub eq_active: bool,
    #[serde(default)]
    pub convolver_active: bool,
    #[serde(default)]
    pub crossfeed_active: bool,
    #[serde(default)]
    pub crossfade_active: bool,
    #[serde(default)]
    pub fft_active: bool,
    #[serde(default)]
    pub ir_resampled: bool,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub replay_gain_db: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub crossfeed_strength: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub crossfade_seconds: f64,
    #[serde(default)]
    pub crossfade_mix_active: bool,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub crossfade_effective_seconds: f64,
    #[serde(default)]
    pub crossfade_curve: String,
    #[serde(default)]
    pub crossfade_blocked_reason: String,
    #[serde(default)]
    pub auto_mix_mode: String,
    #[serde(default)]
    pub auto_mix_state: String,
    #[serde(default)]
    pub auto_mix_reason: String,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub auto_mix_duration_seconds: f64,
    #[serde(default)]
    pub auto_mix_stem_enhanced: bool,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub auto_mix_decode_ms: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub auto_mix_prepare_ms: f64,
    #[serde(default)]
    pub auto_mix_strategy: String,
    #[serde(default, deserialize_with = "de_string_or_int")]
    pub auto_mix_plan_id: String,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub auto_mix_output_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub auto_mix_next_source_seconds: f64,
    #[serde(default)]
    pub convolver_latency_frames: u64,
    #[serde(default)]
    pub partition_size: u64,
    #[serde(default)]
    pub channel_mapping_mode: String,
    #[serde(default)]
    pub perfect_reason_code: String,
    #[serde(default)]
    pub perfect_reason: String,
    #[serde(default)]
    pub is_dsd: bool,
    #[serde(default)]
    pub dsd_mode: String,
    #[serde(default)]
    pub dsd_rate: u32,
    #[serde(default)]
    pub actual_dsd_rate: u32,
    #[serde(default)]
    pub dsd_rate_policy: String,
    #[serde(default)]
    pub dsd_conversion: String,
    #[serde(default)]
    pub dsd_conversion_reason: String,
    #[serde(default)]
    pub gapless_active: bool,
    #[serde(default)]
    pub preload_ready: bool,
    #[serde(default)]
    pub gapless_blocked_reason: String,
    #[serde(default)]
    pub stream_title: String,
    #[serde(default)]
    pub upcoming_track: Option<QueueItem>,
}

impl PlaybackInfo {
    /// Current playback position in milliseconds.
    #[must_use]
    pub fn position_ms(&self) -> f64 {
        self.position * 1000.0
    }

    /// Total track duration in milliseconds.
    #[must_use]
    pub fn duration_ms(&self) -> f64 {
        self.duration * 1000.0
    }
}

/// Output device descriptor returned by `TAE_EnumerateDevices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceOption {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub platform_stable_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub last_known_label: String,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub provider_family: String,
    #[serde(default)]
    pub default_role: String,
    #[serde(default)]
    pub path_kind: String,
    #[serde(default)]
    pub driver_name: String,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub supports_exclusive: bool,
    #[serde(default)]
    pub supports_hog_mode: bool,
    #[serde(default)]
    pub supports_direct_hw: bool,
    // Absent is unreported, not a negative probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_dop: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_native_dsd: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dop_support_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_dsd_support_state: Option<String>,
    #[serde(default)]
    pub dop_carrier_sample_rates: Vec<u32>,
    #[serde(default)]
    pub dop_carrier_formats: Vec<String>,
    #[serde(default)]
    pub native_dsd_sample_rates: Vec<u32>,
    #[serde(default)]
    pub native_dsd_sample_formats: Vec<String>,
    #[serde(default)]
    pub supported_dsd_rates: Vec<u32>,
    #[serde(default)]
    pub capability_reason: String,
    #[serde(default)]
    pub capability_probed: bool,
    #[serde(default)]
    #[serde(alias = "channels")]
    pub channel_count: u32,
    #[serde(default)]
    pub bit_depths: Vec<u32>,
    #[serde(default)]
    pub sample_rates: Vec<u32>,
    #[serde(default, alias = "driverArchitecture")]
    pub arch: String,
}

const KNOWN_DSD_PROXY_MARKERS: [&str; 3] = ["foo_dsd_asio", "asio_proxy", "dsd_transcoder"];

/// Structural ASIO check matching `src/shared/audioDeviceRouting.ts`.
#[must_use]
pub fn device_option_is_asio(option: &AudioDeviceOption) -> bool {
    option.backend.eq_ignore_ascii_case("asio")
        || option.path_kind.eq_ignore_ascii_case("asio")
        || option.id.to_ascii_lowercase().starts_with("asio:")
}

pub fn alsa_direct(id: &str) -> bool {
    id.strip_prefix("alsa:").unwrap_or(id).starts_with("hw:")
}

/// Narrows `EnumerateDevices` output to devices openable by `output`.
#[must_use]
pub fn device_options_for_output(
    output: &OutputBackend,
    options: &[AudioDeviceOption],
) -> Vec<AudioDeviceOption> {
    if output.is_asio() {
        options
            .iter()
            .filter(|o| device_option_is_asio(o))
            .cloned()
            .collect()
    } else {
        options
            .iter()
            .filter(|o| !device_option_is_asio(o) && (o.backend.is_empty()
                || *output == OutputBackend::Auto
                || OutputBackend::from_wire(&o.backend).family() == output.family()))
            .cloned()
            .collect()
    }
}

/// Heuristic UI-only label helper identifying proxy ASIO drivers (never used for routing!).
#[must_use]
pub fn looks_like_dsd_proxy_driver(identity: &str) -> bool {
    if identity.is_empty() {
        return false;
    }
    let mut normalized = String::with_capacity(identity.len());
    let mut last_underscore = false;
    for ch in identity.chars() {
        if ch == '-' || ch.is_whitespace() {
            if !last_underscore {
                normalized.push('_');
                last_underscore = true;
            }
        } else {
            last_underscore = ch == '_';
            for lower in ch.to_lowercase() {
                normalized.push(lower);
            }
        }
    }
    KNOWN_DSD_PROXY_MARKERS
        .iter()
        .any(|marker| normalized.contains(marker))
}

/// Returns true if an [`AudioDeviceOption`] resembles a proxy ASIO driver (UI hint only).
#[must_use]
pub fn is_dsd_proxy_device(device: &AudioDeviceOption) -> bool {
    let joined = [
        device.id.as_str(),
        device.label.as_str(),
        device.name.as_str(),
        device.driver_name.as_str(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    looks_like_dsd_proxy_driver(&joined)
}

/// Filters out proxy DSD ASIO driver candidates while preserving order (UI helper only).
#[must_use]
pub fn filter_dsd_proxy_devices(devices: &[AudioDeviceOption]) -> Vec<AudioDeviceOption> {
    devices
        .iter()
        .filter(|d| is_dsd_proxy_device(d))
        .cloned()
        .collect()
}

/// Backend entry returned by `TAE_EnumerateBackends` (`TwilightAudioEngine.cpp:2378-2412`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendCapability {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub supports_exclusive: bool,
    #[serde(default)]
    pub optional: bool,
    #[serde(default = "default_true")]
    pub available: bool,
}

impl Default for BackendCapability {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            supports_exclusive: false,
            optional: false,
            available: true,
        }
    }
}

/// Detailed backend entry inside `EngineCapabilities::backend_capabilities` (`TwilightAudioEngine.cpp:168-190`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DetailedBackendCapability {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub compiled: bool,
    #[serde(default)]
    pub runtime_available: bool,
    #[serde(default)]
    pub supports_exclusive: bool,
    #[serde(default)]
    pub supports_output_perfect: bool,
    #[serde(default)]
    pub access_mode: String,
    #[serde(default)]
    pub device_path_kind: String,
    #[serde(default)]
    pub unavailable_reason: String,
    #[serde(default)]
    pub optional: bool,
}

/// Nested `dsd` capabilities block inside [`EngineCapabilities`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DsdCapabilities {
    #[serde(default)]
    pub native: bool,
    #[serde(default)]
    pub dop: bool,
    #[serde(default)]
    pub sacd_iso: bool,
    #[serde(default)]
    pub sacd_iso_dst: bool,
    #[serde(default)]
    pub sacd_iso_dst_mode: String,
    #[serde(default)]
    pub sacd_iso_dst_reason_code: String,
    #[serde(default)]
    pub sacd_iso_dst_reason: String,
    #[serde(default)]
    pub mode: String,
}

/// Nested `features` capabilities block inside [`EngineCapabilities`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EngineFeatures {
    #[serde(default)]
    pub ffmpeg: bool,
    #[serde(default)]
    pub wasapi: bool,
    #[serde(default)]
    pub asio: bool,
    #[serde(default)]
    pub asio_helper_protocol_version: u32,
    #[serde(default)]
    pub coreaudio: bool,
    #[serde(default)]
    pub alsa: bool,
    #[serde(default)]
    pub native_dsd: bool,
    #[serde(default)]
    pub dop: bool,
    #[serde(default)]
    pub sacd_iso: bool,
    #[serde(default)]
    pub sacd_iso_dst: bool,
    #[serde(default)]
    pub sacd_iso_dst_dsd_provider: bool,
    #[serde(default)]
    pub audio_plugin_system: bool,
    #[serde(default)]
    pub native_dsp: bool,
    #[serde(default)]
    pub ebur128: bool,
    #[serde(default)]
    pub loudness_analysis: bool,
}

/// Engine capability summary returned by `TAE_GetEngineCapabilities` (`TwilightAudioEngine.cpp:2444-2520`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EngineCapabilities {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub default_backend: String,
    #[serde(default)]
    pub pcm_passthrough: bool,
    #[serde(default)]
    pub output_perfect_requires_pcm_passthrough: bool,
    #[serde(default)]
    pub html_audio_fallback_default: bool,
    #[serde(default)]
    pub dsd_modes: Vec<String>,
    #[serde(default)]
    pub sacd_program_modes: Vec<String>,
    #[serde(default)]
    pub device_path_kinds: Vec<String>,
    #[serde(default)]
    pub dsd: DsdCapabilities,
    #[serde(default)]
    pub features: EngineFeatures,
    #[serde(default)]
    pub backends: Vec<BackendCapability>,
    #[serde(default)]
    pub backend_capabilities: Vec<DetailedBackendCapability>,
    #[serde(default)]
    pub plugins: Value,
    #[serde(default)]
    pub output: Value,
    #[serde(default)]
    pub queue_hot_update: Value,
    #[serde(default)]
    pub queue_rebind: Value,
}

/// The C ABI reads these spellings literally; buffer size is in frames, not ms.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelRouting {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "stereo")]
    Stereo,
    #[serde(rename = "stereo-to-5.1")]
    Stereo51,
    #[serde(rename = "stereo-to-7.1")]
    Stereo71,
    #[serde(rename = "mono-to-stereo")]
    MonoStereo,
    #[serde(rename = "mono-to-multichannel")]
    MonoMulti,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PcmToDsd {
    #[default]
    Off,
    Dsd64,
    Dsd128,
    Dsd256,
    Dsd512,
}

/// Output pipeline configuration passed to `TAE_SetOutputConfig`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputConfig {
    #[serde(default)]
    pub preferred_buffer_size: u32,
    #[serde(default)]
    pub routing_mode: ChannelRouting,
    #[serde(default)]
    pub pcm_to_dsd_mode: PcmToDsd,
    /// Keep the selected DAC's continuity, ASIO, upmix and USB parameters across partial edits.
    #[serde(default, flatten)]
    pub device_parameters: BTreeMap<String, Value>,
    #[serde(default)]
    pub output: OutputBackend,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub exclusive: bool,
    #[serde(default = "default_buffer_ms")]
    pub buffer_ms: u32,
    #[serde(default)]
    pub asio_channels: Vec<u32>,
    #[serde(default = "default_true")]
    pub follow_default_device: bool,
    #[serde(default)]
    pub resample_mode: ResampleMode,
    #[serde(default)]
    pub target_sample_rate: u32,
    #[serde(default)]
    pub resampler_quality: ResamplerQuality,
    #[serde(default)]
    pub resample_filter: ResampleFilter,
    #[serde(default)]
    pub dither: DitherMode,
    #[serde(default)]
    pub dop_mode: bool,
    #[serde(default)]
    pub dsd_mode: DsdMode,
    #[serde(default)]
    pub dsd_rate_policy: DsdRatePolicy,
    #[serde(default)]
    pub dsd_route_enabled: bool,
    #[serde(default)]
    pub dsd_route_backend: String,
    #[serde(default)]
    pub dsd_route_device_id: String,
    #[serde(default = "default_dsd_pcm_rate")]
    pub dsd_pcm_rate: u32,
    #[serde(default)]
    pub dsd_pcm_gain_db: f64,
    #[serde(default)]
    pub dsd_gain_db: f64,
    #[serde(default = "default_true")]
    pub gapless_transition: bool,
    #[serde(default)]
    pub fade_ms: u32,
    #[serde(default)]
    pub crossfade_enabled: bool,
    #[serde(default = "default_crossfade_ms")]
    pub crossfade_ms: u32,
    #[serde(default)]
    pub smart_transition_enabled: bool,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            preferred_buffer_size: 0,
            routing_mode: ChannelRouting::Auto,
            pcm_to_dsd_mode: PcmToDsd::Off,
            device_parameters: BTreeMap::new(),
            output: OutputBackend::Auto,
            device_id: String::new(),
            exclusive: false,
            buffer_ms: default_buffer_ms(),
            asio_channels: Vec::new(),
            follow_default_device: true,
            resample_mode: ResampleMode::Adaptive,
            target_sample_rate: 0,
            resampler_quality: ResamplerQuality::High,
            resample_filter: ResampleFilter::Linear,
            dither: DitherMode::Off,
            dop_mode: false,
            dsd_mode: DsdMode::Auto,
            dsd_rate_policy: DsdRatePolicy::Native,
            dsd_route_enabled: false,
            dsd_route_backend: String::new(),
            dsd_route_device_id: String::new(),
            dsd_pcm_rate: default_dsd_pcm_rate(),
            dsd_pcm_gain_db: 0.0,
            dsd_gain_db: 0.0,
            gapless_transition: true,
            fade_ms: 0,
            crossfade_enabled: false,
            crossfade_ms: default_crossfade_ms(),
            smart_transition_enabled: false,
        }
    }
}

/// Parametric EQ band entry matching `DspChain.cpp:143-162` (`frequency`, `gain`, `q`, `filterType`, `enabled`, `channelMask`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqBand {
    pub frequency: f64,
    #[serde(default, alias = "gainDb")]
    pub gain: f64,
    #[serde(default = "default_eq_q")]
    pub q: f64,
    #[serde(default = "default_band_type")]
    pub filter_type: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_mask: Option<u32>,
}

fn default_band_type() -> String {
    "peak".to_string()
}

/// Independent DSD compatibility route, using the original nested `processing.dsdRoute` contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DsdRouteSettings {
    pub enabled: bool,
    pub backend: String,
    pub device: String,
    pub apply_to_pcm_to_dsd: bool,
    pub strict_passthrough: bool,
}
impl Default for DsdRouteSettings {
    fn default() -> Self {
        Self { enabled:false, backend:String::new(), device:String::new(), apply_to_pcm_to_dsd:true, strict_passthrough:false }
    }
}
impl DsdRouteSettings {
    pub fn normalize(&mut self) {
        self.backend=self.backend.trim().to_owned();
        self.device=self.device.trim().to_owned();
    }
    pub fn targets_distinct_route(&self)->bool {
        self.enabled && (!self.backend.is_empty() || !self.device.is_empty())
    }
}

/// Classic processing settings matching `DspChain::parseConfigJson`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioProcessingSettings {
    #[serde(default = "default_true")]
    pub dsp_enabled: bool,
    /// When true, `DspOrchestrator` enforces `dspEnabled = false` while keeping `fftEnabled`.
    #[serde(default)]
    pub direct_mode: bool,
    #[serde(default = "default_true")]
    pub clip_guard: bool,
    #[serde(default = "default_true")]
    pub fft_enabled: bool,
    #[serde(default = "default_fft_resolution")]
    pub fft_resolution: usize,
    #[serde(default = "default_true")]
    pub gapless: bool,
    #[serde(default)]
    pub dsd_output_mode: DsdMode,
    #[serde(default)]
    pub dsd_route: DsdRouteSettings,
    #[serde(default = "default_dsd_rate_policy_str")]
    pub dsd_rate_policy: String,
    #[serde(default = "default_sacd_program_mode")]
    pub sacd_program_mode: String,
    #[serde(default)]
    pub volume_normalization: ReplayGainMode,
    #[serde(default)]
    pub replay_gain_preamp: f64,
    #[serde(default)]
    pub replay_gain_fallback: f64,
    #[serde(default = "default_true")]
    pub replay_gain_clip: bool,
    #[serde(default = "default_loudnorm_target_lufs")]
    pub loudnorm_target_lufs: f64,
    #[serde(default = "default_loudnorm_peak_ceiling_db")]
    pub loudnorm_true_peak_ceiling_db: f64,
    #[serde(default)]
    pub eq_enabled: bool,
    #[serde(default = "default_eq_mode")]
    pub eq_mode: String,
    #[serde(default)]
    pub eq_preamp: f64,
    #[serde(default)]
    pub eq_bands: Vec<EqBand>,
    #[serde(default)]
    pub convolver_enabled: bool,
    #[serde(default)]
    pub convolver_ir_path: String,
    #[serde(default = "default_one_f64")]
    pub convolver_wet: f64,
    #[serde(default)]
    pub convolver_dry: f64,
    #[serde(default)]
    pub convolver_gain_db: f64,
    #[serde(default)]
    pub convolver_polarity_inverted: bool,
    #[serde(default)]
    pub convolver_delay_ms: f64,
    #[serde(default = "default_crossfeed_algorithm")]
    pub crossfeed_algorithm: String,
    #[serde(default)]
    pub crossfeed_enabled: bool,
    #[serde(default = "default_crossfeed_strength")]
    pub crossfeed_strength: f64,
    #[serde(default = "default_crossfeed_delay_ms")]
    pub crossfeed_delay_ms: f64,
    #[serde(default = "default_crossfeed_cutoff_hz")]
    pub crossfeed_cutoff_hz: f64,
    #[serde(default)]
    pub true_peak_limiter_enabled: bool,
    #[serde(default = "default_limiter_ceiling_db")]
    pub true_peak_ceiling_db: f64,
    #[serde(default = "default_limiter_attack_ms")]
    pub true_peak_attack_ms: f64,
    #[serde(default = "default_limiter_release_ms")]
    pub true_peak_release_ms: f64,
    #[serde(default = "default_limiter_lookahead_ms")]
    pub true_peak_lookahead_ms: f64,
    #[serde(default)]
    pub headroom_enabled: bool,
    #[serde(default = "default_headroom_gain_db")]
    pub headroom_gain_db: f64,
    #[serde(default)]
    pub output_target_sample_rate: i32,
    #[serde(default)]
    pub target_sample_rate_mode: TargetSampleRateMode,
    #[serde(default)]
    pub resampler_quality: ResamplerQuality,
    #[serde(default)]
    pub resampler_phase: ResampleFilter,
    #[serde(default)]
    pub dither: DitherMode,
    #[serde(default = "default_true")]
    pub output_safety_clamp: bool,
    #[serde(default)]
    pub crossfade_seconds: f64,
    #[serde(default = "default_crossfade_curve")]
    pub crossfade_curve: String,
    #[serde(default = "default_crossfade_content")]
    pub crossfade_content: String,
}

fn default_dsd_rate_policy_str() -> String {
    "pcm-fallback".to_string()
}
fn default_sacd_program_mode() -> String {
    "auto".to_string()
}
fn default_eq_mode() -> String {
    "graphic".to_string()
}
fn default_crossfeed_algorithm() -> String {
    "custom".to_string()
}
fn default_crossfade_curve() -> String {
    "linear".to_string()
}
fn default_crossfade_content() -> String {
    "conservative".to_string()
}

impl Default for AudioProcessingSettings {
    fn default() -> Self {
        Self {
            dsp_enabled: true,
            direct_mode: false,
            clip_guard: true,
            fft_enabled: true,
            fft_resolution: default_fft_resolution(),
            gapless: true,
            dsd_output_mode: DsdMode::Auto,
            dsd_route: DsdRouteSettings::default(),
            dsd_rate_policy: default_dsd_rate_policy_str(),
            sacd_program_mode: default_sacd_program_mode(),
            volume_normalization: ReplayGainMode::Off,
            replay_gain_preamp: 0.0,
            replay_gain_fallback: 0.0,
            replay_gain_clip: true,
            loudnorm_target_lufs: default_loudnorm_target_lufs(),
            loudnorm_true_peak_ceiling_db: default_loudnorm_peak_ceiling_db(),
            eq_enabled: false,
            eq_mode: default_eq_mode(),
            eq_preamp: 0.0,
            eq_bands: Vec::new(),
            convolver_enabled: false,
            convolver_ir_path: String::new(),
            convolver_wet: 1.0,
            convolver_dry: 0.0,
            convolver_gain_db: 0.0,
            convolver_polarity_inverted: false,
            convolver_delay_ms: 0.0,
            crossfeed_algorithm: default_crossfeed_algorithm(),
            crossfeed_enabled: false,
            crossfeed_strength: default_crossfeed_strength(),
            crossfeed_delay_ms: default_crossfeed_delay_ms(),
            crossfeed_cutoff_hz: default_crossfeed_cutoff_hz(),
            true_peak_limiter_enabled: false,
            true_peak_ceiling_db: default_limiter_ceiling_db(),
            true_peak_attack_ms: default_limiter_attack_ms(),
            true_peak_release_ms: default_limiter_release_ms(),
            true_peak_lookahead_ms: default_limiter_lookahead_ms(),
            headroom_enabled: false,
            headroom_gain_db: default_headroom_gain_db(),
            output_target_sample_rate: 0,
            target_sample_rate_mode: TargetSampleRateMode::Device,
            resampler_quality: ResamplerQuality::Native,
            resampler_phase: ResampleFilter::Linear,
            dither: DitherMode::Off,
            output_safety_clamp: true,
            crossfade_seconds: 0.0,
            crossfade_curve: default_crossfade_curve(),
            crossfade_content: default_crossfade_content(),
        }
    }
}

/// Audio file metadata probed by `TAE_GetMetadata`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NativeAudioMetadata {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub album_artist: String,
    #[serde(default)]
    pub composer: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub year: String,
    #[serde(default, deserialize_with = "de_string_or_int")]
    pub track_number: String,
    #[serde(default, deserialize_with = "de_string_or_int")]
    pub disc_number: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub duration: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub duration_ms: f64,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub bit_depth: u32,
    #[serde(default, alias = "channelCount")]
    pub channels: u32,
    #[serde(default)]
    pub channel_layout: String,
    #[serde(default, alias = "bitrateKbps")]
    pub bitrate: u64,
    #[serde(default)]
    pub codec: String,
    #[serde(default, alias = "container")]
    pub format: String,
    #[serde(default)]
    pub playable: bool,
    #[serde(default)]
    pub reason_code: String,
    #[serde(default)]
    pub is_dsd: bool,
    #[serde(default)]
    pub dsd_mode: String,
    #[serde(default)]
    pub dsd_rate: Option<u32>,
    #[serde(default)]
    pub lyrics: String,
    #[serde(default)]
    pub replay_gain: Option<ReplayGainTags>,
    #[serde(default)]
    pub replay_gain_track_gain: Option<f64>,
    #[serde(default)]
    pub replay_gain_album_gain: Option<f64>,
    #[serde(default)]
    pub r128_track_gain: Option<f64>,
    #[serde(default)]
    pub r128_album_gain: Option<f64>,
    #[serde(default)]
    pub output_modes: Vec<String>,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub cover_mime: String,
    #[serde(default)]
    pub cover_data_base64: String,
}

impl NativeAudioMetadata {
    /// Duration in milliseconds (`duration_ms` if populated, otherwise `duration * 1000.0`).
    #[must_use]
    pub fn effective_duration_ms(&self) -> f64 {
        if self.duration_ms > 0.0 {
            self.duration_ms
        } else {
            self.duration * 1000.0
        }
    }
}

/// Convolver impulse response inspection summary matching `convolverInfoToJson` (`TwilightAudioEngine.cpp:641-667`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConvolverInfo {
    #[serde(default)]
    pub loaded: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub bypassed: bool,
    #[serde(default)]
    pub ir_resampled: bool,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub channels: u32,
    #[serde(default)]
    pub length_frames: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub length_ms: f64,
    #[serde(default)]
    pub partition_size: u64,
    #[serde(default)]
    pub latency_frames: u64,
    #[serde(default)]
    pub tail_frames: u64,
    #[serde(default)]
    pub memory_bytes: u64,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub overrun_count: u64,
    #[serde(default)]
    pub bypass_count: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub last_process_ms: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub max_process_ms: f64,
    #[serde(default)]
    pub channel_mapping_mode: String,
    #[serde(default)]
    pub warning: String,
    #[serde(default)]
    pub last_error: String,
}

/// Parameters matching `parseVisualizationQueryJson` (`TwilightAudioEngine.cpp:746-764`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualizationOptions {
    #[serde(default = "default_vis_spectrum_points")]
    pub spectrum_points: u32,
    #[serde(default = "default_vis_waveform_points")]
    pub waveform_points: u32,
    #[serde(default = "default_vis_spectrogram_frames")]
    pub spectrogram_frames: u32,
    #[serde(default = "default_vis_oscilloscope_points")]
    pub oscilloscope_points: u32,
    #[serde(default)]
    pub visualizer_bar_count: u32,
    #[serde(default = "default_vis_bar_mode")]
    pub visualizer_bar_mode: String,
}

const fn default_vis_spectrum_points() -> u32 {
    64
}
const fn default_vis_waveform_points() -> u32 {
    128
}
const fn default_vis_spectrogram_frames() -> u32 {
    48
}
const fn default_vis_oscilloscope_points() -> u32 {
    1024
}
fn default_vis_bar_mode() -> String {
    "interpolated".to_string()
}

impl Default for VisualizationOptions {
    fn default() -> Self {
        Self {
            spectrum_points: default_vis_spectrum_points(),
            waveform_points: default_vis_waveform_points(),
            spectrogram_frames: default_vis_spectrogram_frames(),
            oscilloscope_points: default_vis_oscilloscope_points(),
            visualizer_bar_count: 0,
            visualizer_bar_mode: default_vis_bar_mode(),
        }
    }
}

/// Visualization frame snapshot matching `readVisualizationJson` (`FftSpectrumAnalyzer.cpp:570-635`)
/// & `inactiveVisualizationJson` (`TwilightAudioEngine.cpp:766-791`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VisualizationData {
    #[serde(default)]
    pub spectrum: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visualizer_bar_mode: Option<String>,
    #[serde(default)]
    pub visualizer_bars: Vec<f64>,
    #[serde(default)]
    pub waveform: Vec<f64>,
    #[serde(default)]
    pub oscilloscope: Vec<f64>,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub peak_db: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub rms_db: f64,
    #[serde(default)]
    pub lufs_momentary: Option<f64>,
    #[serde(default)]
    pub spectrogram: Vec<Vec<f64>>,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub tap_status: String,
    #[serde(default)]
    pub reason: String,
}

/// Diagnostic log entry emitted by `TAE_GetDiagnosticLog`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticLogEntry {
    #[serde(default)]
    pub sequence: u64,
    #[serde(default)]
    pub timestamp: String,
    #[serde(default)]
    pub level: String,
    #[serde(default, rename = "event", alias = "category")]
    pub category: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub details: Value,
}

/// Paginated response returned by `TAE_GetDiagnosticLog`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticLogResponse {
    #[serde(default)]
    pub entries: Vec<DiagnosticLogEntry>,
    #[serde(default)]
    pub next_sequence: u64,
}

/// Result returned by `TAE_AnalyzeBpm`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BpmAnalysisResult {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub analyzed_at: String,
    #[serde(default)]
    pub algorithm_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variable_tempo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm_range: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tempo_map: Vec<BpmTempoSegment>,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub bpm: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub confidence: f64,
    #[serde(default)]
    pub beat_grid_seconds: Vec<f64>,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub downbeat_seconds: f64,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub error: String,
}

/// Segment boundaries are milliseconds in the original recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BpmTempoSegment {
    pub start_ms: f64,
    pub end_ms: f64,
    pub bpm: f64,
    pub confidence: f64,
}
impl BpmAnalysisResult {
    /// Portable Core's analysis document. Keep the original time, tempo map and
    /// confidence rather than stamping playback time or serializing FFI defaults.
    pub fn recording_analysis(&self) -> Option<serde_json::Value> {
        if self.source != "analyzed"
            || self.analyzed_at.is_empty()
            || self.algorithm_version == 0
            || !self.bpm.is_finite()
            || self.bpm <= 0.
            || !self.confidence.is_finite()
        {
            return None;
        }
        let mut v = serde_json::json!({"bpm":self.bpm,"confidence":self.confidence,"source":self.source,
            "analyzedAt":self.analyzed_at,"algorithmVersion":self.algorithm_version});
        if let Some(variable) = self.variable_tempo {
            v["variableTempo"] = variable.into();
        }
        if let Some(range) = self.bpm_range {
            v["bpmRange"] = serde_json::json!(range);
        }
        if !self.tempo_map.is_empty() {
            v["tempoMap"] = serde_json::json!(self.tempo_map);
        }
        Some(v)
    }
}

pub const LIBRARY_LOUDNESS_ALGORITHM_VERSION: u32 = 3;
pub const MAX_LOUDNESS_BATCH_TRACKS: usize = 10_000;
pub const MAX_LOUDNESS_ALBUM_TRACKS: usize = 256;
pub const REPLAYGAIN2_REFERENCE_LUFS: f64 = -18.0;
pub const R128_REFERENCE_LUFS: f64 = -23.0;

/// Single track segment inside a batch `TAE_AnalyzeLoudness` request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessSegment {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_seconds: Option<f64>,
}

/// Options accepted by `TAE_AnalyzeLoudness`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessAnalysisOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_analysis_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<Vec<LoudnessSegment>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processed_graph: Option<DspGraphConfig>,
}

/// Single EBU R128 loudness measurement returned by `TAE_AnalyzeLoudness`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessAnalysisResult {
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub integrated_lufs: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub true_peak_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness_range_lu: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise_start_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise_end_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform_peaks: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analyzed_frames: Option<u64>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub analyzed_at: String,
    #[serde(default)]
    pub algorithm_version: u32,
    #[serde(default)]
    pub processing_version: u32,
    #[serde(default)]
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl LoudnessAnalysisResult {
    /// Returns true if the measurement conforms to the active library loudness contract.
    #[must_use]
    pub fn is_valid_measurement(&self) -> bool {
        self.available
            && self.source == "analyzed"
            && self.algorithm_version == LIBRARY_LOUDNESS_ALGORITHM_VERSION
            && self.integrated_lufs.is_finite()
            && self.true_peak_db.is_finite()
            && !self.analyzed_at.trim().is_empty()
    }
}

/// ReplayGain 2.0 / R128 derived gain tags computed from a [`LoudnessAnalysisResult`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessGainValues {
    pub replay_gain2_db: f64,
    pub r128_db: f64,
    pub r128_q78: i64,
    pub peak_linear: f64,
}

/// Computes standard ReplayGain 2.0 & EBU R128 gain values matching `src/shared/libraryLoudness.ts`.
#[must_use]
pub fn loudness_gain_values(measurement: &LoudnessAnalysisResult) -> LoudnessGainValues {
    let replay_gain2_db = REPLAYGAIN2_REFERENCE_LUFS - measurement.integrated_lufs;
    let r128_db = R128_REFERENCE_LUFS - measurement.integrated_lufs;
    LoudnessGainValues {
        replay_gain2_db,
        r128_db,
        r128_q78: (r128_db * 256.0).round() as i64,
        peak_linear: 10.0_f64.powf(measurement.true_peak_db / 20.0),
    }
}

/// Batch album loudness result returned by `TAE_AnalyzeLoudness` when `segments` is present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessGroupMeasurement {
    #[serde(default)]
    pub tracks: Vec<LoudnessAnalysisResult>,
    #[serde(default)]
    pub album: Option<LoudnessAnalysisResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Input track for [`LibraryLoudnessManager`](crate::analysis::LibraryLoudnessManager).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessInputTrack {
    pub id: String,
    pub file_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_range: Option<CueRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_track: Option<String>,
}

/// Batch group mode (`track` requires 1 track, `album` accepts 1..=256 tracks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoudnessGroupMode {
    Track,
    Album,
}

/// Input track or album group for batch library loudness analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessInputGroup {
    pub id: String,
    pub title: String,
    pub mode: LoudnessGroupMode,
    pub tracks: Vec<LoudnessInputTrack>,
}

/// All 17 built-in and plugin DSP node types matching `DspChain.cpp:261-267`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DspNodeType {
    ChannelMatrix,
    ChannelStrip,
    BassManagement,
    Equalizer,
    #[serde(rename = "dynamicEqualizer", alias = "dynamicEq")]
    DynamicEq,
    MultibandCompressor,
    Convolver,
    Crossfeed,
    StereoField,
    LoudnessContour,
    ReplayGain,
    Compressor,
    Gate,
    #[serde(rename = "truePeakLimiter", alias = "limiter")]
    Limiter,
    #[serde(rename = "meter", alias = "loudnessMeter")]
    LoudnessMeter,
    NativePlugin,
    Vst3Plugin,
}

impl DspNodeType {
    /// Returns true if multiple instances of this node type are permitted in a serial DSP chain.
    #[must_use]
    pub fn allows_multiple(&self) -> bool {
        matches!(self, Self::NativePlugin | Self::Vst3Plugin)
    }

    /// Exact camelCase wire string matched by `DspChain::configureGraphJson` (`DspChain.cpp:257-665`).
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ChannelMatrix => "channelMatrix",
            Self::ChannelStrip => "channelStrip",
            Self::BassManagement => "bassManagement",
            Self::Equalizer => "equalizer",
            Self::DynamicEq => "dynamicEqualizer",
            Self::MultibandCompressor => "multibandCompressor",
            Self::Convolver => "convolver",
            Self::Crossfeed => "crossfeed",
            Self::StereoField => "stereoField",
            Self::LoudnessContour => "loudnessContour",
            Self::ReplayGain => "replayGain",
            Self::Compressor => "compressor",
            Self::Gate => "gate",
            Self::Limiter => "truePeakLimiter",
            Self::LoudnessMeter => "meter",
            Self::NativePlugin => "nativePlugin",
            Self::Vst3Plugin => "vst3Plugin",
        }
    }
}

/// Output-stage target sample rate (`"device"` or explicit integer Hz).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TargetSampleRate {
    #[default]
    Device,
    Hz(u32),
}

impl Serialize for TargetSampleRate {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Device => serializer.serialize_str("device"),
            Self::Hz(hz) => serializer.serialize_u32(*hz),
        }
    }
}

impl<'de> Deserialize<'de> for TargetSampleRate {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = TargetSampleRate;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("\"device\" or positive sample rate integer")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if v.eq_ignore_ascii_case("device") || v.trim().is_empty() {
                    Ok(TargetSampleRate::Device)
                } else if let Ok(hz) = v.trim().parse::<u32>() {
                    if hz == 0 {
                        Ok(TargetSampleRate::Device)
                    } else {
                        Ok(TargetSampleRate::Hz(hz))
                    }
                } else {
                    Err(E::custom(format!("invalid targetSampleRate: {v}")))
                }
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                if v == 0 {
                    Ok(TargetSampleRate::Device)
                } else {
                    Ok(TargetSampleRate::Hz(v as u32))
                }
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                if v <= 0 {
                    Ok(TargetSampleRate::Device)
                } else {
                    Ok(TargetSampleRate::Hz(v as u32))
                }
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

/// Output stage specification matching `DspChain.cpp:509-527`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputStageConfig {
    #[serde(default)]
    pub target_sample_rate: TargetSampleRate,
    #[serde(default)]
    pub target_sample_rate_mode: TargetSampleRateMode,
    #[serde(default)]
    pub resampler_quality: ResamplerQuality,
    #[serde(default, alias = "resampleFilter")]
    pub resampler_phase: ResampleFilter,
    #[serde(default)]
    pub dither: DitherMode,
    #[serde(default)]
    pub headroom_enabled: bool,
    #[serde(default = "default_headroom_gain_db")]
    pub headroom_gain_db: f64,
    #[serde(default = "default_true")]
    pub safety_clamp: bool,
    #[serde(default = "default_true")]
    pub bypass_when_dsd: bool,
}

impl Default for OutputStageConfig {
    fn default() -> Self {
        Self {
            target_sample_rate: TargetSampleRate::Device,
            target_sample_rate_mode: TargetSampleRateMode::Device,
            resampler_quality: ResamplerQuality::Native,
            resampler_phase: ResampleFilter::Linear,
            dither: DitherMode::Off,
            headroom_enabled: false,
            headroom_gain_db: default_headroom_gain_db(),
            safety_clamp: true,
            bypass_when_dsd: true,
        }
    }
}

/// Runtime output stage status emitted by `DspChain::graphStatusJson` (`DspChain.cpp:1104-1121`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OutputStageStatus {
    /// Live decoder observations; absence must not turn a requested SRC into a verified one.
    #[serde(default)]
    pub effective_resampler: Option<String>,
    #[serde(default)]
    pub effective_resampler_quality: Option<String>,
    #[serde(default)]
    pub effective_resampler_fallback: bool,
    #[serde(default)]
    pub resampled: Option<bool>,
    #[serde(default)]
    pub target_sample_rate: Option<u32>,
    #[serde(default)]
    pub actual_sample_rate: Option<u32>,
    #[serde(default)]
    pub target_sample_rate_mode: String,
    #[serde(default)]
    pub resampler_quality: String,
    #[serde(default)]
    pub resampler_phase: String,
    #[serde(default)]
    pub resampler_engine: String,
    #[serde(default)]
    pub resampler_fallback: bool,
    #[serde(default)]
    pub dither: String,
    #[serde(default)]
    pub headroom_enabled: bool,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub headroom_gain_db: f64,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub reason: String,
}

/// Single DSP processing node inside [`DspGraphConfig`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspNode {
    /// Keep unedited source metadata (plugin references, scene rules, platform settings).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: DspNodeType,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub bypassed: bool,
    #[serde(default)]
    pub params: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Unified DSP Graph contract sent to `TAE_ApplyDspState` (`DspChain.cpp:457-466`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DspGraphConfig {
    #[serde(default = "default_dsp_version")]
    pub version: u32,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub bypass_all: bool,
    #[serde(default)]
    pub nodes: Vec<DspNode>,
    #[serde(default)]
    pub output_stage: OutputStageConfig,
    /// `DspChain.cpp:460`: `json_utils::fieldBool(root, "auditionTransition")`.
    #[serde(default)]
    pub audition_transition: bool,
}

/// Envelope passed to `TAE_ApplyDspState(engine, revision, json)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyDspStatePayload {
    pub revision: u64,
    #[serde(default = "default_graph_update_mode")]
    pub graph_update_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
    pub processing: AudioProcessingSettings,
    pub graph: DspGraphConfig,
}

fn default_graph_update_mode() -> String {
    "replace".to_string()
}

/// Per-node runtime status matching `DspChain::graphStatusJson` (`DspChain.cpp:1063-1079`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DspNodeStatus {
    #[serde(default)]
    pub id: String,
    #[serde(default, rename = "type")]
    pub node_type: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub bypassed: bool,
    #[serde(default)]
    pub bypass_reason: String,
    #[serde(default)]
    pub latency_frames: u64,
    #[serde(default)]
    pub tail_frames: u64,
    #[serde(default)]
    pub process_calls: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub last_process_ms: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub max_process_ms: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub average_process_ms: f64,
    #[serde(default)]
    pub overrun_count: u64,
    #[serde(default)]
    pub clip_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lfe_channel_index: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_layout_source: Option<String>,
}

/// Output measurements. A missing window or silent signal is not a zero reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DspMeterSnapshot {
    pub momentary_lufs: Option<f64>,
    pub short_term_lufs: Option<f64>,
    pub integrated_lufs: Option<f64>,
    pub loudness_range_lu: Option<f64>,
    pub true_peak_db: Option<f64>,
    pub correlation: Option<f64>,
    pub clip_count: Option<u64>,
    #[serde(default)]
    pub updated_at: u64,
}

/// Live DSP graph execution & revision ACK state matching `DspChain::graphStatusJson` (`DspChain.cpp:1032-1122`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DspGraphStatus {
    #[serde(default)]
    pub apply_state: Option<String>,
    #[serde(default)]
    pub apply_error: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub active_scene_id: Option<String>,
    #[serde(default)]
    pub total_latency_frames: u64,
    #[serde(default)]
    pub latency_sample_rate: u32,
    #[serde(default)]
    pub total_tail_frames: u64,
    #[serde(default)]
    pub compile_state: String,
    #[serde(default)]
    pub nodes: Vec<DspNodeStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average_process_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meter: Option<DspMeterSnapshot>,
    #[serde(default)]
    pub output_stage: OutputStageStatus,
}

/// AutoMix transition mode (`"off" | "natural" | "dj"`, with legacy aliases).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AutoMixMode {
    #[default]
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "natural", alias = "smart-transition")]
    SmartTransition,
    #[serde(rename = "dj", alias = "ai-dj", alias = "ai-d-j")]
    AiDJ,
}

impl AutoMixMode {
    /// Canonical wire string expected by `AudioPipeline::setAutoMixMode` and Electron.
    #[must_use]
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::SmartTransition => "natural",
            Self::AiDJ => "dj",
        }
    }

    /// Parses a wire string (including legacy `"smart-transition"` / `"ai-dj"` aliases).
    #[must_use]
    pub fn from_wire_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "natural" | "smart-transition" => Self::SmartTransition,
            "dj" | "ai-dj" | "ai-d-j" => Self::AiDJ,
            _ => Self::Off,
        }
    }
}

/// Window coverage metadata inside [`AutoMixFeatures`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixWindowCoverage {
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub start_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub end_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub duration_seconds: f64,
    #[serde(default)]
    pub complete: bool,
}

/// Voice-activity segment inside [`AutoMixFeatures`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixVoiceSegment {
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub start_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub end_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub probability: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub music: f64,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

/// AutoMix feature vector extracted by `TAE_AnalyzeAutoMix` or `TwilightAutoMixWindowCache`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixFeatures {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub algorithm: String,
    #[serde(default)]
    pub model_version: String,
    #[serde(default)]
    pub source_identity: String,
    #[serde(default)]
    pub coverage: AutoMixWindowCoverage,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub bpm: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub tempo_confidence: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub rms_db: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub peak: f64,
    #[serde(default)]
    pub key: i32,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub key_confidence: f64,
    #[serde(default)]
    pub beats: Vec<f64>,
    #[serde(default)]
    pub downbeats: Vec<f64>,
    #[serde(default)]
    pub voice: Vec<AutoMixVoiceSegment>,
    #[serde(default)]
    pub frame_db: Vec<f64>,
    #[serde(default)]
    pub frame_peak: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frame_onset: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frame_low_db: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,

    // Legacy compatibility fields for existing Rust callers.
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub bpm_confidence: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub camelot_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub musical_key: String,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub energy: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub integrated_lufs: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub true_peak_db: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub duration_seconds: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub cue_in_seconds: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub cue_out_seconds: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub intro_end_seconds: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub outro_start_seconds: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vocal_activity: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub energy_curve: Vec<f64>,
    #[serde(default, skip_serializing_if = "is_zero_f64", deserialize_with = "de_f64_or_null")]
    pub spectral_centroid_hz: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Wrapper returned by `Engine::analyze_automix`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixAnalysisResult {
    pub features: AutoMixFeatures,
}

/// Exported stem material input descriptor returned by `TAE_SelectAutoMix`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixStemInputDescriptor {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub source_identity: String,
    #[serde(default)]
    pub origin: u64,
    #[serde(default)]
    pub frames: u64,
}

/// Plan decision returned by `TAE_SelectAutoMix` / `AutoMixBridgeState`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixSelection {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub selection_id: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub current_start_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub current_end_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub next_start_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub next_end_seconds: f64,
    #[serde(default)]
    pub output_frames: u64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub current_rate: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub next_rate: f64,
    #[serde(default)]
    pub mode: String,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub next_gain: f64,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub channels: u32,
    #[serde(default)]
    pub strategy: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stem_directory: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<AutoMixStemInputDescriptor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_plan: Option<Value>,

    // Legacy compatibility fields for existing Rust callers.
    #[serde(default, deserialize_with = "de_string_or_int")]
    pub plan_id: String,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub transition_duration_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub current_exit_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub next_entry_seconds: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub current_tempo_ratio: f64,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub next_tempo_ratio: f64,
    #[serde(default)]
    pub use_stem_enhancement: bool,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub confidence: f64,
    #[serde(default)]
    pub compatible: bool,
    #[serde(default)]
    pub curves: BTreeMap<String, Value>,
}

impl AutoMixSelection {
    /// Populates legacy compatibility aliases from canonical `TAE_SelectAutoMix` fields.
    pub fn sync_compat_fields(&mut self) {
        if self.plan_id.is_empty() && self.selection_id > 0 {
            self.plan_id = self.selection_id.to_string();
        }
        if self.current_exit_seconds == 0.0 && self.current_start_seconds > 0.0 {
            self.current_exit_seconds = self.current_start_seconds;
        }
        if self.next_entry_seconds == 0.0 && self.next_start_seconds > 0.0 {
            self.next_entry_seconds = self.next_start_seconds;
        }
        if self.transition_duration_seconds == 0.0
            && self.current_end_seconds > self.current_start_seconds
        {
            self.transition_duration_seconds = self.current_end_seconds - self.current_start_seconds;
        }
        if self.current_tempo_ratio == 0.0 && self.current_rate > 0.0 {
            self.current_tempo_ratio = self.current_rate;
        }
        if self.next_tempo_ratio == 0.0 && self.next_rate > 0.0 {
            self.next_tempo_ratio = self.next_rate;
        }
        if self.ok {
            self.compatible = true;
            if !self.inputs.is_empty() && self.stem_directory.is_some() {
                self.use_stem_enhancement = true;
            }
        }
    }
}

/// Source identity probe returned by `TAE_IdentifyAutoMixSource`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixSourceIdentity {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub source_identity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub track_key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default, deserialize_with = "de_f64_or_null")]
    pub duration_ms: f64,
    #[serde(default)]
    pub file_size: u64,
    #[serde(default)]
    pub available: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_item_replay_gain_uses_native_names_and_reads_legacy_names() {
        let legacy = serde_json::json!({
            "replayGainTrackDb": -7.0,
            "replayGainAlbumDb": -9.0,
        });
        let item: QueueItem = serde_json::from_value(legacy).unwrap();
        assert_eq!(item.replay_gain_track_db, Some(-7.0));
        assert_eq!(item.replay_gain_album_db, Some(-9.0));

        let native = serde_json::to_value(&item).unwrap();
        assert_eq!(native["replayGainTrackGainDb"], -7.0);
        assert_eq!(native["replayGainAlbumGainDb"], -9.0);
        assert_eq!(serde_json::from_value::<QueueItem>(native).unwrap(), item);
    }

    #[test]
    fn crossfeed_starts_at_zero_and_preserves_explicit_existing_values() {
        assert_eq!(AudioProcessingSettings::default().crossfeed_strength, 0.);
        let missing:AudioProcessingSettings=serde_json::from_value(serde_json::json!({"crossfeedEnabled":true})).unwrap();
        let explicit:AudioProcessingSettings=serde_json::from_value(serde_json::json!({"crossfeedStrength":0.3})).unwrap();
        assert_eq!(missing.crossfeed_strength,0.);
        assert_eq!(explicit.crossfeed_strength,0.3);
    }

    #[test]
    fn target_sample_rate_serializes_device_or_number() {
        assert_eq!(
            serde_json::to_string(&TargetSampleRate::Device).unwrap(),
            "\"device\""
        );
        assert_eq!(
            serde_json::to_string(&TargetSampleRate::Hz(96_000)).unwrap(),
            "96000"
        );
        assert_eq!(
            serde_json::from_str::<TargetSampleRate>("\"device\"").unwrap(),
            TargetSampleRate::Device
        );
        assert_eq!(
            serde_json::from_str::<TargetSampleRate>("192000").unwrap(),
            TargetSampleRate::Hz(192_000)
        );
    }

    #[test]
    fn dsd_rate_policy_serializes_native_or_factor() {
        assert_eq!(
            serde_json::to_string(&DsdRatePolicy::Native).unwrap(),
            "\"native\""
        );
        assert_eq!(
            serde_json::to_string(&DsdRatePolicy::Multiple(128)).unwrap(),
            "128"
        );
        assert_eq!(
            serde_json::from_str::<DsdRatePolicy>("256").unwrap(),
            DsdRatePolicy::Multiple(256)
        );
        assert_eq!(
            serde_json::from_str::<DsdRatePolicy>("\"pcm-fallback\"").unwrap(),
            DsdRatePolicy::Native
        );
    }

    #[test]
    fn device_options_filtering_matches_ts_routing_contract() {
        let wasapi = AudioDeviceOption {
            id: "wasapi:default".into(),
            backend: "wasapi".into(),
            ..Default::default()
        };
        let asio = AudioDeviceOption {
            id: "asio:FiiO ASIO Driver".into(),
            backend: "asio".into(),
            path_kind: "asio".into(),
            ..Default::default()
        };
        let list = [wasapi.clone(), asio.clone()];

        assert_eq!(
            device_options_for_output(&OutputBackend::Asio, &list),
            vec![asio]
        );
        assert_eq!(
            device_options_for_output(&OutputBackend::Wasapi, &list),
            vec![wasapi]
        );
        assert!(looks_like_dsd_proxy_driver("foo_dsd_asio"));
        assert!(looks_like_dsd_proxy_driver("DSD-Transcoder x64"));
        assert!(!looks_like_dsd_proxy_driver("FiiO ASIO Driver"));
    }

    #[test]
    fn dither_mode_and_dsp_node_names_match_cpp_parser() {
        assert_eq!(
            serde_json::to_string(&DitherMode::Tpdf).unwrap(),
            "\"tpdf\""
        );
        assert_eq!(
            serde_json::to_string(&DitherMode::HighpassTpdf).unwrap(),
            "\"highpassTpdf\""
        );
        assert_eq!(
            serde_json::to_string(&DitherMode::NoiseShaped).unwrap(),
            "\"noiseShaped\""
        );
        assert_eq!(DspNodeType::DynamicEq.as_str(), "dynamicEqualizer");
        assert_eq!(DspNodeType::Limiter.as_str(), "truePeakLimiter");
        assert_eq!(DspNodeType::LoudnessMeter.as_str(), "meter");
    }

    #[test]
    fn loudness_gain_values_match_reference_lufs() {
        let m = LoudnessAnalysisResult {
            integrated_lufs: -14.0,
            true_peak_db: -6.0,
            source: "analyzed".into(),
            analyzed_at: "2026-11-18T00:00:00Z".into(),
            algorithm_version: LIBRARY_LOUDNESS_ALGORITHM_VERSION,
            available: true,
            ..Default::default()
        };
        assert!(m.is_valid_measurement());
        let gains = loudness_gain_values(&m);
        assert!((gains.replay_gain2_db - (-4.0)).abs() < 1e-9);
        assert!((gains.r128_db - (-9.0)).abs() < 1e-9);
        assert_eq!(gains.r128_q78, -2304);
        assert!((gains.peak_linear - 10.0_f64.powf(-0.3)).abs() < 1e-9);
    }

    #[test]
    fn automix_mode_serializes_canonical_wire_and_accepts_legacy_aliases() {
        assert_eq!(serde_json::to_string(&AutoMixMode::Off).unwrap(), "\"off\"");
        assert_eq!(
            serde_json::to_string(&AutoMixMode::SmartTransition).unwrap(),
            "\"natural\""
        );
        assert_eq!(
            serde_json::to_string(&AutoMixMode::AiDJ).unwrap(),
            "\"dj\""
        );
        assert_eq!(
            serde_json::from_str::<AutoMixMode>("\"natural\"").unwrap(),
            AutoMixMode::SmartTransition
        );
        assert_eq!(
            serde_json::from_str::<AutoMixMode>("\"smart-transition\"").unwrap(),
            AutoMixMode::SmartTransition
        );
        assert_eq!(
            serde_json::from_str::<AutoMixMode>("\"dj\"").unwrap(),
            AutoMixMode::AiDJ
        );
        assert_eq!(
            serde_json::from_str::<AutoMixMode>("\"ai-dj\"").unwrap(),
            AutoMixMode::AiDJ
        );
        assert_eq!(AutoMixMode::Off.as_wire(), "off");
        assert_eq!(AutoMixMode::SmartTransition.as_wire(), "natural");
        assert_eq!(AutoMixMode::AiDJ.as_wire(), "dj");
        assert_eq!(AutoMixMode::from_wire_str("smart-transition"), AutoMixMode::SmartTransition);
        assert_eq!(AutoMixMode::from_wire_str("ai-dj"), AutoMixMode::AiDJ);
    }
}
