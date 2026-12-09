//! Encrypted `twilight-bridge://` wire protocol, TLS sender/receiver, pull-credit flow control,
//! and safe adapters to `tae::Engine` / `tae_sys` Bridge timed/stream C FFI.
//!
//! Wire control and audio framing match `src/main/audio/bridgeRuntime.ts`,
//! `src/main/audio/bridgeWire.ts`, and `audio-engine/output/bridge/BridgeReceiver.cpp`
//! for cross-process & Electron interoperability.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_double, c_float, c_int, c_void};
use std::net::SocketAddr;
use std::pin::Pin;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use bytes::{BufMut, Bytes, BytesMut};
use parking_lot::{Mutex, RwLock};
use rustls_pki_types::ServerName;
use serde::{Deserialize, Serialize};
use tae::{BridgeReceiverInfo, Engine, PulledBridgePcm, TaeError};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use url::Url;

use crate::clock::{BridgeClockSample, BridgeOutputClock};
use crate::error::{BridgeError, BridgeResult};
use crate::tls::{
    RemoteTlsIdentity, bytes_to_lower_hex, constant_time_eq_str, pinned_client_config,
};

/// Minimum valid Bridge audio sample rate (Hz).
pub const BRIDGE_MIN_SAMPLE_RATE: u32 = 44_100;
/// Maximum standard v1 PCM sample rate (Hz).
pub const BRIDGE_MAX_PCM_SAMPLE_RATE: u32 = 192_000;
/// Maximum v2 float32 PCM sample rate (Hz).
pub const BRIDGE_MAX_STREAM_SAMPLE_RATE: u32 = 768_000;
/// Maximum DoP24 wire sample rate (Hz, DoP512).
pub const BRIDGE_MAX_DOP_SAMPLE_RATE: u32 = 1_536_000;
/// Maximum Native DSD wire sample rate (Hz, DSD512).
pub const BRIDGE_MAX_DSD_SAMPLE_RATE: u32 = 24_576_000;
/// Maximum channel count supported by Bridge audio packets.
pub const BRIDGE_MAX_CHANNELS: u32 = 8;
/// Maximum frames requested in a single `pull` offer.
pub const BRIDGE_MAX_PULL_FRAMES: u32 = 2048;
/// Maximum body size inside one Bridge wire packet (`2048 * 8 * 4 + 40 = 65_576`).
pub const BRIDGE_PACKET_LIMIT: usize = 2048 * 8 * 4 + 40;
/// v1/v2 audio header bytes (`kind=1` = 28, `kind=2` = 40).
pub const BRIDGE_HEADER_V1_BYTES: usize = 28;
pub const BRIDGE_HEADER_V2_BYTES: usize = 40;
/// Maximum per-connection sender write backpressure cap (`128 KiB`).
pub const BRIDGE_MAX_WRITE_BUFFER_BYTES: usize = 128 * 1024;
/// Maximum per-connection inbound receiver queue cap (`256 KiB`).
pub const BRIDGE_MAX_INBOUND_BUFFER_BYTES: usize = 256 * 1024;
/// Connection idle liveness timeout (`3000 ms`).
pub const BRIDGE_LIVENESS_TIMEOUT_MS: u64 = 3_000;
/// Receiver pull/credit polling cadence (`10 ms`).
pub const BRIDGE_CREDIT_POLL_INTERVAL_MS: u64 = 10;
/// Authentication token size in raw bytes (encoded as 48 lowercase hex chars).
pub const BRIDGE_TOKEN_BYTES: usize = 24;
/// Maximum valid speaker bitmask (`0x3ffff`, 18 standard WAVE channels).
pub const BRIDGE_MAX_CHANNEL_MASK: u64 = 0x3_ffff;

const VALID_DOP_RATES: &[u32] = &[
    176_400, 192_000, 352_800, 384_000, 705_600, 768_000, 1_411_200, 1_536_000,
];
const VALID_DSD_RATES: &[u32] = &[
    2_822_400, 3_072_000, 5_644_800, 6_144_000, 11_289_600, 12_288_000, 22_579_200, 24_576_000,
];

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// Process-monotonic timestamp in fractional milliseconds.
#[must_use]
pub fn monotonic_ms() -> f64 {
    let start = PROCESS_START.get_or_init(Instant::now);
    start.elapsed().as_secs_f64() * 1_000.0
}

/// Generates a fresh 48-character lowercase hex Bridge pairing token (24 random bytes).
pub fn generate_bridge_token() -> BridgeResult<String> {
    let mut bytes = [0u8; BRIDGE_TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| BridgeError::Tls(format!("entropy failure: {e}")))?;
    Ok(bytes_to_lower_hex(&bytes))
}

/// Validates a 48-char hexadecimal Bridge token.
pub fn validate_bridge_token(token: &str) -> BridgeResult<()> {
    if token.len() != BRIDGE_TOKEN_BYTES * 2 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BridgeError::InvalidArgument(
            "bridge token must be 48 hex characters".into(),
        ));
    }
    Ok(())
}

/// Formats the canonical native capture device string passed to `TAE_SetOutputDevice` (`audioBridge.ts:10-11`).
///
/// - Standard v1 (`float32-le`, stereo, `<= 192 kHz`, `channelMask in {0, 3}`): `"{sampleRate}/2"`
/// - Extended formats (PCM >192 kHz, >2ch, DoP24, Native DSD, custom mask): `"{sampleRate}/{channels}/{wireCode}/{channelMask}"`
#[must_use]
pub fn bridge_capture_device(format: &BridgeAudioFormat) -> String {
    if format.requires_v2_header() {
        format!(
            "{}/{}/{}/{}",
            format.sample_rate,
            format.channels,
            format.wire_format.wire_code(),
            format.channel_mask
        )
    } else {
        format!("{}/2", format.sample_rate)
    }
}

/// Bridge v2 audio wire encodings mapped directly to `tae_sys::TAE_BRIDGE_WIRE_*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BridgeWireFormat {
    #[serde(rename = "float32-le")]
    #[default]
    Float32Le = 1,
    #[serde(rename = "dop-int24-le")]
    DopInt24Le = 2,
    #[serde(rename = "dsd-int8-lsb1")]
    DsdInt8Lsb1 = 3,
    #[serde(rename = "dsd-int8-msb1")]
    DsdInt8Msb1 = 4,
    #[serde(rename = "dsd-int8-ner8")]
    DsdInt8Ner8 = 5,
}

impl BridgeWireFormat {
    /// Converts to the native C ABI wire code (`1..=5`).
    #[must_use]
    pub const fn wire_code(self) -> u32 {
        match self {
            Self::Float32Le => tae_sys::TAE_BRIDGE_WIRE_FLOAT32_LE,
            Self::DopInt24Le => tae_sys::TAE_BRIDGE_WIRE_DOP_INT24_LE,
            Self::DsdInt8Lsb1 => tae_sys::TAE_BRIDGE_WIRE_DSD_LSB,
            Self::DsdInt8Msb1 => tae_sys::TAE_BRIDGE_WIRE_DSD_MSB,
            Self::DsdInt8Ner8 => tae_sys::TAE_BRIDGE_WIRE_DSD_NER8,
        }
    }

    /// Parses a native C ABI wire code (`1..=5`).
    pub fn from_wire_code(code: u32) -> BridgeResult<Self> {
        match code {
            tae_sys::TAE_BRIDGE_WIRE_FLOAT32_LE => Ok(Self::Float32Le),
            tae_sys::TAE_BRIDGE_WIRE_DOP_INT24_LE => Ok(Self::DopInt24Le),
            tae_sys::TAE_BRIDGE_WIRE_DSD_LSB => Ok(Self::DsdInt8Lsb1),
            tae_sys::TAE_BRIDGE_WIRE_DSD_MSB => Ok(Self::DsdInt8Msb1),
            tae_sys::TAE_BRIDGE_WIRE_DSD_NER8 => Ok(Self::DsdInt8Ner8),
            _ => Err(BridgeError::Protocol(format!(
                "unknown bridge wire code {code}"
            ))),
        }
    }

    /// Returns bytes per sample slot per channel (`Float32Le = 4`, `DopInt24Le = 3`, Native DSD = `1`),
    /// matching `bridgeSampleBytes` (`audioBridge.ts:7`) and `BridgeReceiver.cpp:113`.
    #[must_use]
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Self::Float32Le => 4,
            Self::DopInt24Le => 3,
            Self::DsdInt8Lsb1 | Self::DsdInt8Msb1 | Self::DsdInt8Ner8 => 1,
        }
    }

    /// Returns wire protocol string name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Float32Le => "float32-le",
            Self::DopInt24Le => "dop-int24-le",
            Self::DsdInt8Lsb1 => "dsd-int8-lsb1",
            Self::DsdInt8Msb1 => "dsd-int8-msb1",
            Self::DsdInt8Ner8 => "dsd-int8-ner8",
        }
    }
}

/// Validated audio format metadata for Bridge v1/v2 connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeAudioFormat {
    pub sample_rate: u32,
    pub channels: u32,
    pub wire_format: BridgeWireFormat,
    pub channel_mask: u64,
}

impl BridgeAudioFormat {
    /// Validates and constructs a Bridge audio format descriptor with per-encoding rate validation:
    /// - `float32-le`: `44_100 ..= 768_000` Hz
    /// - `dop-int24-le`: DoP64..DoP512 (`176_400 ..= 1_536_000` Hz)
    /// - `dsd-int8-*`: DSD64..DSD512 (`2_822_400 ..= 24_576_000` Hz)
    pub fn new(
        sample_rate: u32,
        channels: u32,
        wire_format: BridgeWireFormat,
        channel_mask: u64,
    ) -> BridgeResult<Self> {
        if channels == 0 || channels > BRIDGE_MAX_CHANNELS {
            return Err(BridgeError::InvalidArgument(format!(
                "channels must be 1..={BRIDGE_MAX_CHANNELS}, got {channels}"
            )));
        }
        let valid_rate = match wire_format {
            BridgeWireFormat::Float32Le => {
                (BRIDGE_MIN_SAMPLE_RATE..=BRIDGE_MAX_STREAM_SAMPLE_RATE).contains(&sample_rate)
            }
            BridgeWireFormat::DopInt24Le => VALID_DOP_RATES.contains(&sample_rate),
            BridgeWireFormat::DsdInt8Lsb1
            | BridgeWireFormat::DsdInt8Msb1
            | BridgeWireFormat::DsdInt8Ner8 => VALID_DSD_RATES.contains(&sample_rate),
        };
        if !valid_rate {
            return Err(BridgeError::InvalidArgument(format!(
                "invalid sample_rate {sample_rate} for wire format {}",
                wire_format.as_str()
            )));
        }
        if channel_mask > BRIDGE_MAX_CHANNEL_MASK
            || (channel_mask != 0 && channel_mask.count_ones() != channels)
        {
            return Err(BridgeError::InvalidArgument(format!(
                "invalid channel_mask {channel_mask:#x} for {channels} channels"
            )));
        }
        Ok(Self {
            sample_rate,
            channels,
            wire_format,
            channel_mask,
        })
    }

    /// True if format requires `kind = 2` (`typed-audio-v2` 40B header).
    #[must_use]
    pub const fn requires_v2_header(&self) -> bool {
        !matches!(self.wire_format, BridgeWireFormat::Float32Le)
            || self.channels != 2
            || self.sample_rate > BRIDGE_MAX_PCM_SAMPLE_RATE
            || (self.channel_mask != 0 && self.channel_mask != 3)
    }

    /// Frame size in bytes across all channels.
    #[must_use]
    pub const fn bytes_per_frame(&self) -> usize {
        self.channels as usize * self.wire_format.bytes_per_sample()
    }
}

/// Timed start state emitted by `TAE_GetBridgeReceiverInfo` (`BridgeReceiver.cpp:403-409`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BridgeTimedStartFacts {
    #[serde(default)]
    pub supported: bool,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub ended: bool,
    #[serde(default)]
    pub target_at_ms: f64,
    #[serde(default)]
    pub media_frame: u64,
    #[serde(default)]
    pub device_start_frame: Option<u64>,
    #[serde(default)]
    pub device_start_at_ms: Option<f64>,
    #[serde(default)]
    pub presented_media_frames: Option<f64>,
}

/// Adaptive resampler counters emitted by `TAE_GetBridgeReceiverInfo` (`BridgeReceiver.cpp:417-420`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BridgeAdaptiveFacts {
    #[serde(default)]
    pub requested_ppm: f64,
    #[serde(default)]
    pub effective_ppm: f64,
    #[serde(default)]
    pub input_frames: u64,
    #[serde(default)]
    pub pending_input_frames: u64,
    #[serde(default)]
    pub resampler_delay_frames: u64,
    #[serde(default)]
    pub source_consumed_frames: u64,
    #[serde(default)]
    pub input_credit_frames: u64,
}

/// Full receiver telemetry JSON emitted by `BridgeReceiver.cpp:382-422` & `audioBridge.ts:readBridgeReceiverFacts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BridgeReceiverFacts {
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub channels: u32,
    #[serde(default)]
    pub wire_format: BridgeWireFormat,
    #[serde(default)]
    pub channel_mask: u64,
    #[serde(default)]
    pub actual_channel_mask: Option<u64>,
    #[serde(default)]
    pub buffered_frames: u64,
    #[serde(default)]
    pub capacity_frames: u64,
    #[serde(default)]
    pub prebuffer_frames: u64,
    #[serde(default)]
    pub consumed_frames: u64,
    #[serde(default)]
    pub underruns: u64,
    #[serde(default)]
    pub started: bool,
    #[serde(default)]
    pub failed: bool,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub actual_sample_rate: u32,
    #[serde(default)]
    pub actual_bit_depth: u32,
    #[serde(default)]
    pub actual_channels: u32,
    #[serde(default)]
    pub actual_output_format: String,
    #[serde(default)]
    pub exclusive: bool,
    #[serde(default)]
    pub clock: Option<BridgeOutputClock>,
    #[serde(default)]
    pub timed_start: Option<BridgeTimedStartFacts>,
    #[serde(default)]
    pub adaptive_supported: bool,
    #[serde(default)]
    pub adaptive: Option<BridgeAdaptiveFacts>,
}

/// Parsed `twilight-bridge://<host>:<port>?token=<48-hex>&fp=<64-hex>` target URI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeUri {
    pub host: String,
    pub port: u16,
    pub token: String,
    pub fingerprint: String,
}

impl BridgeUri {
    /// Formats into a canonical `twilight-bridge://` URI (bracketing IPv6 hosts).
    #[must_use]
    pub fn to_uri_string(&self) -> String {
        let host_part = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!(
            "twilight-bridge://{host_part}:{}?token={}&fp={}",
            self.port,
            self.token.to_ascii_lowercase(),
            self.fingerprint.to_ascii_lowercase()
        )
    }

    /// Parses and strictly validates a `twilight-bridge://` endpoint URI.
    pub fn parse(raw: &str) -> BridgeResult<Self> {
        let parsed = Url::parse(raw.trim())
            .map_err(|e| BridgeError::InvalidArgument(format!("invalid bridge uri: {e}")))?;
        if parsed.scheme() != "twilight-bridge" {
            return Err(BridgeError::InvalidArgument(
                "bridge uri scheme must be twilight-bridge".into(),
            ));
        }
        let raw_host = parsed
            .host_str()
            .ok_or_else(|| BridgeError::InvalidArgument("missing bridge host".into()))?;
        let host = raw_host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        if host.is_empty() {
            return Err(BridgeError::InvalidArgument("empty bridge host".into()));
        }
        let port = parsed
            .port()
            .filter(|&p| p > 0)
            .ok_or_else(|| BridgeError::InvalidArgument("missing bridge port".into()))?;

        let mut token: Option<String> = None;
        let mut fingerprint: Option<String> = None;
        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "token" => token = Some(v.into_owned()),
                "fp" => fingerprint = Some(v.into_owned()),
                _ => {}
            }
        }
        let token = token.ok_or_else(|| BridgeError::InvalidArgument("missing token".into()))?;
        validate_bridge_token(&token)?;
        let fingerprint =
            fingerprint.ok_or_else(|| BridgeError::InvalidArgument("missing fp".into()))?;
        crate::tls::decode_sha256_hex(&fingerprint)?;

        Ok(Self {
            host,
            port,
            token: token.to_ascii_lowercase(),
            fingerprint: fingerprint.to_ascii_lowercase(),
        })
    }
}

/// Bridge wire packet discriminant (`kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BridgePacketKind {
    Control = 0,
    PcmV1 = 1,
    AudioV2 = 2,
}

impl BridgePacketKind {
    pub fn from_byte(b: u8) -> BridgeResult<Self> {
        match b {
            0 => Ok(Self::Control),
            1 => Ok(Self::PcmV1),
            2 => Ok(Self::AudioV2),
            _ => Err(BridgeError::Protocol(format!(
                "unknown bridge packet kind {b}"
            ))),
        }
    }
}

/// Typed JSON control message exchanged inside `kind = 0` Bridge frames,
/// matching `src/main/audio/bridgeRuntime.ts:344-624` verbatim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum BridgeControlMessage {
    Hello {
        version: u32,
        token: String,
        #[serde(default)]
        capabilities: Vec<String>,
    },
    Ready {
        version: u32,
        name: String,
        facts: BridgeReceiverFacts,
        #[serde(default)]
        capabilities: Vec<String>,
    },
    Pull {
        credit: u32,
        frames: u32,
        facts: BridgeReceiverFacts,
    },
    Idle {
        credit: u32,
        #[serde(default)]
        eof: bool,
    },
    Flush {
        epoch: u32,
    },
    ClockProbe {
        seq: u64,
        epoch: u32,
    },
    ClockPong {
        seq: u64,
        epoch: u32,
        #[serde(rename = "remoteReceiveMs")]
        remote_receive_ms: f64,
        #[serde(rename = "remoteSendMs")]
        remote_send_ms: f64,
        #[serde(rename = "nativeReadBeforeMs")]
        native_read_before_ms: f64,
        #[serde(rename = "nativeReadAfterMs")]
        native_read_after_ms: f64,
        #[serde(default)]
        clock: Option<BridgeOutputClock>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facts: Option<BridgeReceiverFacts>,
    },
    TimedPrepare {
        #[serde(rename = "requestId")]
        request_id: u64,
        epoch: u32,
        #[serde(default)]
        adaptive: bool,
    },
    TimedRate {
        #[serde(rename = "requestId")]
        request_id: u64,
        epoch: u32,
        ppm: f64,
        #[serde(rename = "streamGeneration")]
        stream_generation: u64,
        #[serde(rename = "clockEpoch")]
        clock_epoch: u64,
    },
    TimedArm {
        #[serde(rename = "requestId")]
        request_id: u64,
        epoch: u32,
        #[serde(rename = "startAtReceiverMs")]
        start_at_receiver_ms: f64,
        #[serde(rename = "mediaFrame")]
        media_frame: u64,
        #[serde(rename = "streamGeneration")]
        stream_generation: u64,
        #[serde(rename = "clockEpoch")]
        clock_epoch: u64,
    },
    TimedCancel {
        #[serde(rename = "requestId")]
        request_id: u64,
        epoch: u32,
    },
    TimedResult {
        #[serde(rename = "requestId")]
        request_id: u64,
        epoch: u32,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facts: Option<BridgeReceiverFacts>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Error {
        code: String,
        message: String,
    },
    Bye,
}

/// Decoded audio frame (`kind = 1` or `kind = 2`).
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeAudioPacket {
    pub epoch: u32,
    pub generation: f64,
    pub sample_rate: u32,
    pub channels: u32,
    pub frames: u32,
    pub credit: u32,
    pub wire_format: BridgeWireFormat,
    pub channel_mask: u64,
    pub is_v2: bool,
    pub payload: Bytes,
}

impl BridgeAudioPacket {
    /// Serializes the packet body (28B or 40B BE header + audio bytes).
    pub fn encode_body(&self) -> BridgeResult<Vec<u8>> {
        let header_len = if self.is_v2 || self.requires_v2() {
            BRIDGE_HEADER_V2_BYTES
        } else {
            BRIDGE_HEADER_V1_BYTES
        };
        let total = header_len
            .checked_add(self.payload.len())
            .ok_or_else(|| BridgeError::Protocol("packet length overflow".into()))?;
        if total > BRIDGE_PACKET_LIMIT {
            return Err(BridgeError::Protocol(format!(
                "bridge audio packet exceeds limit: {total} > {BRIDGE_PACKET_LIMIT}"
            )));
        }

        let mut buf = Vec::with_capacity(total);
        buf.put_u32(self.epoch);
        buf.put_f64(self.generation);
        buf.put_u32(self.sample_rate);
        buf.put_u32(self.channels);
        buf.put_u32(self.frames);
        buf.put_u32(self.credit);
        if header_len == BRIDGE_HEADER_V2_BYTES {
            buf.put_u32(self.wire_format.wire_code());
            buf.put_f64(self.channel_mask as f64);
        }
        buf.extend_from_slice(&self.payload);
        Ok(buf)
    }

    /// Decodes a packet body for either `kind = 1` (v1) or `kind = 2` (v2).
    pub fn decode_body(kind: BridgePacketKind, body: &[u8]) -> BridgeResult<Self> {
        let is_v2 = match kind {
            BridgePacketKind::PcmV1 => false,
            BridgePacketKind::AudioV2 => true,
            BridgePacketKind::Control => {
                return Err(BridgeError::Protocol(
                    "expected audio packet, got control".into(),
                ));
            }
        };
        let header_len = if is_v2 {
            BRIDGE_HEADER_V2_BYTES
        } else {
            BRIDGE_HEADER_V1_BYTES
        };
        if body.len() < header_len || body.len() > BRIDGE_PACKET_LIMIT {
            return Err(BridgeError::Protocol(format!(
                "invalid audio body length {} for header {}",
                body.len(),
                header_len
            )));
        }

        let epoch = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
        let generation = f64::from_be_bytes([
            body[4], body[5], body[6], body[7], body[8], body[9], body[10], body[11],
        ]);
        let sample_rate = u32::from_be_bytes([body[12], body[13], body[14], body[15]]);
        let channels = u32::from_be_bytes([body[16], body[17], body[18], body[19]]);
        let frames = u32::from_be_bytes([body[20], body[21], body[22], body[23]]);
        let credit = u32::from_be_bytes([body[24], body[25], body[26], body[27]]);

        let (wire_format, channel_mask) = if is_v2 {
            let wire_code = u32::from_be_bytes([body[28], body[29], body[30], body[31]]);
            let mask_f64 = f64::from_be_bytes([
                body[32], body[33], body[34], body[35], body[36], body[37], body[38], body[39],
            ]);
            if !mask_f64.is_finite() || mask_f64 < 0.0 || mask_f64 > BRIDGE_MAX_CHANNEL_MASK as f64
            {
                return Err(BridgeError::Protocol("invalid v2 channel mask".into()));
            }
            (
                BridgeWireFormat::from_wire_code(wire_code)?,
                mask_f64 as u64,
            )
        } else {
            (BridgeWireFormat::Float32Le, 0)
        };

        let format = BridgeAudioFormat::new(sample_rate, channels, wire_format, channel_mask)?;
        let expected_payload = (frames as usize)
            .checked_mul(format.bytes_per_frame())
            .ok_or_else(|| BridgeError::Protocol("frame byte size overflow".into()))?;
        let payload_slice = &body[header_len..];
        if payload_slice.len() != expected_payload {
            return Err(BridgeError::Protocol(format!(
                "audio payload mismatch: got {} bytes, expected {} ({} frames * {} B)",
                payload_slice.len(),
                expected_payload,
                frames,
                format.bytes_per_frame()
            )));
        }

        Ok(Self {
            epoch,
            generation,
            sample_rate,
            channels,
            frames,
            credit,
            wire_format,
            channel_mask,
            is_v2,
            payload: Bytes::copy_from_slice(payload_slice),
        })
    }

    const fn requires_v2(&self) -> bool {
        !matches!(self.wire_format, BridgeWireFormat::Float32Le)
            || self.channels != 2
            || self.sample_rate > BRIDGE_MAX_PCM_SAMPLE_RATE
            || (self.channel_mask != 0 && self.channel_mask != 3)
    }
}

/// Decoded wire packet.
#[derive(Debug, Clone, PartialEq)]
pub enum BridgePacket {
    Control(BridgeControlMessage),
    Audio(BridgeAudioPacket),
}

/// Encodes `[u32_be(1 + body.len())][u8 kind][body]` into a contiguous frame buffer.
pub fn encode_bridge_frame(packet: &BridgePacket) -> BridgeResult<Vec<u8>> {
    let (kind, body) = match packet {
        BridgePacket::Control(ctrl) => {
            let json = serde_json::to_vec(ctrl)?;
            (BridgePacketKind::Control, json)
        }
        BridgePacket::Audio(audio) => {
            let kind = if audio.is_v2 || audio.requires_v2() {
                BridgePacketKind::AudioV2
            } else {
                BridgePacketKind::PcmV1
            };
            (kind, audio.encode_body()?)
        }
    };
    if body.len() > BRIDGE_PACKET_LIMIT {
        return Err(BridgeError::Protocol(format!(
            "packet body {} exceeds limit {BRIDGE_PACKET_LIMIT}",
            body.len()
        )));
    }
    let frame_len = (1 + body.len()) as u32;
    let mut out = Vec::with_capacity(4 + 1 + body.len());
    out.extend_from_slice(&frame_len.to_be_bytes());
    out.push(kind as u8);
    out.extend_from_slice(&body);
    Ok(out)
}

/// Reads a single `[u32_be(len)][kind][body]` packet asynchronously with strict size bounds.
pub async fn read_bridge_frame<R: AsyncRead + Unpin>(reader: &mut R) -> BridgeResult<BridgePacket> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let total_len = u32::from_be_bytes(len_buf) as usize;
    if total_len == 0 || total_len > BRIDGE_PACKET_LIMIT + 1 {
        return Err(BridgeError::Protocol(format!(
            "invalid bridge packet length {total_len}"
        )));
    }
    let mut frame = BytesMut::zeroed(total_len);
    reader.read_exact(&mut frame).await?;
    let kind = BridgePacketKind::from_byte(frame[0])?;
    let body = &frame[1..];
    match kind {
        BridgePacketKind::Control => {
            let msg: BridgeControlMessage = serde_json::from_slice(body)?;
            Ok(BridgePacket::Control(msg))
        }
        BridgePacketKind::PcmV1 | BridgePacketKind::AudioV2 => Ok(BridgePacket::Audio(
            BridgeAudioPacket::decode_body(kind, body)?,
        )),
    }
}

/// Writes one framed packet and flushes the stream.
pub async fn write_bridge_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    packet: &BridgePacket,
) -> BridgeResult<()> {
    let bytes = encode_bridge_frame(packet)?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Thin Safe Native FFI Bridge Receiver & Pull Helpers (`tae_sys` + `tae::Engine`)
// ---------------------------------------------------------------------------

/// RAII wrapper around `tae_sys::TAE_BridgeReceiverHandle` supporting both v1/v2 stream open
/// and timed/adaptive multi-room C API calls (`TAE_PrepareBridgeTimedReceiver`, etc.).
pub struct NativeBridgeReceiver {
    raw: tae_sys::TAE_BridgeReceiverHandle,
}

// SAFETY: Internal receiver state and audio thread synchronization are mutex-protected inside `twilight-audio-engine`.
unsafe impl Send for NativeBridgeReceiver {}
// SAFETY: Shared read/write synchronization is enforced inside `twilight-audio-engine`.
unsafe impl Sync for NativeBridgeReceiver {}

impl NativeBridgeReceiver {
    /// Opens a standard `float32-le` PCM bridge receiver (`TAE_OpenBridgeReceiver`).
    pub fn open_pcm(backend: &str, device: &str, rate: i32, channels: i32) -> BridgeResult<Self> {
        let c_backend = CString::new(backend)
            .map_err(|_| BridgeError::InvalidArgument("nul in backend".into()))?;
        let c_device = CString::new(device)
            .map_err(|_| BridgeError::InvalidArgument("nul in device".into()))?;
        let mut raw: tae_sys::TAE_BridgeReceiverHandle = ptr::null_mut();
        let mut err = vec![0u8; 512];
        // SAFETY: Valid NUL-terminated C strings and initialized out pointers.
        let status = unsafe {
            tae_sys::TAE_OpenBridgeReceiver(
                c_backend.as_ptr(),
                c_device.as_ptr(),
                rate as c_int,
                channels as c_int,
                &mut raw,
                err.as_mut_ptr().cast::<c_char>(),
                err.len(),
            )
        };
        check_native_receiver_open(status, raw, &err)?;
        Ok(Self { raw })
    }

    /// Opens a typed PCM/DoP/DSD bridge receiver (`TAE_OpenBridgeStreamReceiver`).
    pub fn open_stream(
        backend: &str,
        device: &str,
        format: BridgeAudioFormat,
    ) -> BridgeResult<Self> {
        let c_backend = CString::new(backend)
            .map_err(|_| BridgeError::InvalidArgument("nul in backend".into()))?;
        let c_device = CString::new(device)
            .map_err(|_| BridgeError::InvalidArgument("nul in device".into()))?;
        let mut raw: tae_sys::TAE_BridgeReceiverHandle = ptr::null_mut();
        let mut err = vec![0u8; 512];
        // SAFETY: Valid NUL-terminated C strings and out pointers.
        let status = unsafe {
            tae_sys::TAE_OpenBridgeStreamReceiver(
                c_backend.as_ptr(),
                c_device.as_ptr(),
                format.sample_rate as c_int,
                format.channels as c_int,
                format.wire_format.wire_code() as c_int,
                format.channel_mask,
                &mut raw,
                err.as_mut_ptr().cast::<c_char>(),
                err.len(),
            )
        };
        check_native_receiver_open(status, raw, &err)?;
        Ok(Self { raw })
    }

    /// Starts playback on the underlying receiver stream (`TAE_StartBridgeReceiver`).
    pub fn start(&self) -> BridgeResult<()> {
        // SAFETY: `self.raw` is a live native receiver handle.
        tae_status_result(unsafe { tae_sys::TAE_StartBridgeReceiver(self.raw) })
    }

    /// Pushes interleaved float32 PCM samples (`TAE_WriteBridgePcm`).
    pub fn write_pcm(&self, samples: &[f32], frames: usize) -> BridgeResult<()> {
        // SAFETY: `self.raw` is live and `samples` slice outlives the call.
        tae_status_result(unsafe {
            tae_sys::TAE_WriteBridgePcm(self.raw, samples.as_ptr().cast::<c_float>(), frames)
        })
    }

    /// Pushes raw wire-encoded PCM/DoP/DSD bytes (`TAE_WriteBridgeAudio`).
    pub fn write_audio(&self, payload: &[u8]) -> BridgeResult<()> {
        // SAFETY: `self.raw` is live and `payload` slice outlives the call.
        tae_status_result(unsafe {
            tae_sys::TAE_WriteBridgeAudio(
                self.raw,
                payload.as_ptr().cast::<c_void>(),
                payload.len(),
            )
        })
    }

    /// Prepares timed presentation alignment (`TAE_PrepareBridgeTimedReceiver`).
    pub fn prepare_timed(&self) -> BridgeResult<()> {
        // SAFETY: `self.raw` is live.
        tae_status_result(unsafe { tae_sys::TAE_PrepareBridgeTimedReceiver(self.raw) })
    }

    /// Prepares adaptive fractional resampler + timed presentation (`TAE_PrepareBridgeAdaptiveReceiver`).
    pub fn prepare_adaptive(&self) -> BridgeResult<()> {
        // SAFETY: `self.raw` is live.
        tae_status_result(unsafe { tae_sys::TAE_PrepareBridgeAdaptiveReceiver(self.raw) })
    }

    /// Sets adaptive playback drift correction in PPM (`TAE_SetBridgeTimedCorrection`).
    pub fn set_timed_correction(
        &self,
        output_rate_ppm: f64,
        expected_generation: u64,
    ) -> BridgeResult<()> {
        // SAFETY: `self.raw` is live.
        tae_status_result(unsafe {
            tae_sys::TAE_SetBridgeTimedCorrection(
                self.raw,
                output_rate_ppm as c_double,
                expected_generation,
            )
        })
    }

    /// Arms playback start against receiver device clock (`TAE_ArmBridgeTimedReceiver`).
    pub fn arm_timed(
        &self,
        start_at_ms: f64,
        expected_generation: u64,
        media_frame: u64,
    ) -> BridgeResult<()> {
        // SAFETY: `self.raw` is live.
        tae_status_result(unsafe {
            tae_sys::TAE_ArmBridgeTimedReceiver(
                self.raw,
                start_at_ms as c_double,
                expected_generation,
                media_frame,
            )
        })
    }

    /// Ends timed alignment cleanly (`TAE_EndBridgeTimedReceiver`).
    pub fn end_timed(&self) -> BridgeResult<()> {
        // SAFETY: `self.raw` is live.
        tae_status_result(unsafe { tae_sys::TAE_EndBridgeTimedReceiver(self.raw) })
    }

    /// Queries full receiver diagnostics/credit JSON (`TAE_GetBridgeReceiverInfo`).
    pub fn info_json(&self) -> BridgeResult<String> {
        let mut cap = 4096_usize;
        for _ in 0..8 {
            let mut buf = vec![0u8; cap];
            let mut req: usize = 0;
            // SAFETY: `self.raw` is live and pointers are valid.
            let status = unsafe {
                tae_sys::TAE_GetBridgeReceiverInfo(
                    self.raw,
                    buf.as_mut_ptr().cast::<c_char>(),
                    buf.len(),
                    &mut req,
                )
            };
            tae_status_result(status)?;
            if req == 0 {
                return Ok(String::new());
            }
            if req <= buf.len() {
                return extract_c_string(&buf);
            }
            cap = req;
        }
        Err(BridgeError::Engine(TaeError::InternalError))
    }

    /// Parses full [`BridgeReceiverFacts`] JSON matching `BridgeReceiver.cpp:382-422`.
    pub fn facts(&self) -> BridgeResult<BridgeReceiverFacts> {
        let json = self.info_json()?;
        if json.trim().is_empty() {
            return Ok(BridgeReceiverFacts::default());
        }
        Ok(serde_json::from_str(&json)?)
    }

    /// Parses basic [`BridgeReceiverInfo`] from `info_json`.
    pub fn info(&self) -> BridgeResult<BridgeReceiverInfo> {
        let json = self.info_json()?;
        if json.trim().is_empty() {
            return Ok(BridgeReceiverInfo::default());
        }
        Ok(serde_json::from_str(&json)?)
    }
}

impl Drop for NativeBridgeReceiver {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: Created via `TAE_OpenBridge*Receiver` and owned exclusively.
            unsafe { tae_sys::TAE_CloseBridgeReceiver(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}

fn check_native_receiver_open(
    status: tae_sys::TAE_Result,
    raw: tae_sys::TAE_BridgeReceiverHandle,
    err: &[u8],
) -> BridgeResult<()> {
    if status != tae_sys::TAE_Result::TAE_RESULT_OK || raw.is_null() {
        let msg = extract_c_string(err).unwrap_or_default();
        if !msg.trim().is_empty() {
            return Err(BridgeError::Engine(TaeError::EngineOperation(msg)));
        }
        return Err(tae_status_result(status).unwrap_err());
    }
    Ok(())
}

fn tae_status_result(status: tae_sys::TAE_Result) -> BridgeResult<()> {
    match status {
        tae_sys::TAE_Result::TAE_RESULT_OK => Ok(()),
        tae_sys::TAE_Result::TAE_RESULT_INVALID_ARGUMENT => {
            Err(BridgeError::Engine(TaeError::InvalidArgument))
        }
        tae_sys::TAE_Result::TAE_RESULT_NOT_INITIALIZED => {
            Err(BridgeError::Engine(TaeError::NotInitialized))
        }
        tae_sys::TAE_Result::TAE_RESULT_BACKEND_UNAVAILABLE => {
            Err(BridgeError::Engine(TaeError::BackendUnavailable))
        }
        tae_sys::TAE_Result::TAE_RESULT_INTERNAL_ERROR => {
            Err(BridgeError::Engine(TaeError::InternalError))
        }
    }
}

fn extract_c_string(buf: &[u8]) -> BridgeResult<String> {
    if let Ok(cstr) = CStr::from_bytes_until_nul(buf) {
        return Ok(cstr
            .to_str()
            .map_err(|e| BridgeError::Protocol(format!("invalid UTF-8 from native engine: {e}")))?
            .to_string());
    }
    Ok(std::str::from_utf8(buf)
        .map_err(|e| BridgeError::Protocol(format!("invalid UTF-8 from native engine: {e}")))?
        .trim_end_matches('\0')
        .to_string())
}

/// Decoded typed Bridge audio pulled from `tae::Engine` (`TAE_PullBridgeAudio`).
#[derive(Debug, Clone)]
pub struct PulledBridgeAudio {
    pub bytes: Vec<u8>,
    pub info: tae_sys::TAE_BridgeAudioInfo,
}

/// Safe adapter methods wrapping raw Bridge pull/control FFI functions on `tae::Engine`.
pub struct BridgeEngineHost;

impl BridgeEngineHost {
    /// Pulls v1 float32 PCM frames plus per-source timeline JSON using `tae::Engine::pull_bridge_pcm_timeline`.
    pub fn pull_pcm_timeline(
        engine: &Engine,
        frames: usize,
        channels: usize,
        timeline_capacity: usize,
    ) -> BridgeResult<Option<PulledBridgePcm>> {
        Ok(engine.pull_bridge_pcm_timeline(frames, channels, timeline_capacity)?)
    }

    /// Pulls v2 typed audio bytes (`PCM`, `DoP`, or `Native DSD`) from `TAE_PullBridgeAudio`.
    pub fn pull_audio(
        engine: &Engine,
        capacity_bytes: usize,
        frames: usize,
    ) -> BridgeResult<PulledBridgeAudio> {
        let mut buf = vec![0u8; capacity_bytes.max(1)];
        let mut info = tae_sys::TAE_BridgeAudioInfo::default();
        // SAFETY: `engine.raw_handle()` is live and out buffers remain valid for the duration of the call.
        let status = engine.with_raw_handle(|handle|unsafe {
            tae_sys::TAE_PullBridgeAudio(
                handle,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len(),
                frames,
                &mut info,
            )
        });
        tae_status_result(status)?;
        let actual_len = (info.bytes as usize).min(buf.len());
        buf.truncate(actual_len);
        Ok(PulledBridgeAudio { bytes: buf, info })
    }

    /// Transfers or releases queue ownership to Bridge source controls (`TAE_SetBridgeQueueControl`).
    pub fn set_queue_control(
        engine: &Engine,
        owned: bool,
        current_entry: &str,
        next_entry: Option<&str>,
    ) -> BridgeResult<()> {
        let c_curr = CString::new(current_entry)
            .map_err(|_| BridgeError::InvalidArgument("nul in current_entry".into()))?;
        let c_next = next_entry
            .map(CString::new)
            .transpose()
            .map_err(|_| BridgeError::InvalidArgument("nul in next_entry".into()))?;
        let next_ptr = c_next.as_ref().map_or(ptr::null(), |c| c.as_ptr());
        // SAFETY: Engine handle is live and string pointers are valid NUL-terminated C strings.
        tae_status_result(engine.with_raw_handle(|handle|unsafe {
            tae_sys::TAE_SetBridgeQueueControl(
                handle,
                c_int::from(owned),
                c_curr.as_ptr(),
                next_ptr,
            )
        }))
    }

    /// Commits pending Bridge source timeline transitions (`TAE_CommitBridgeSourceControls`).
    pub fn commit_source_controls(engine: &Engine) -> BridgeResult<()> {
        // SAFETY: Engine handle is live.
        tae_status_result(engine.with_raw_handle(|handle|unsafe { tae_sys::TAE_CommitBridgeSourceControls(handle) }))
    }

    /// Sets collective AutoMix mode on the native Bridge source (`TAE_SetBridgeAutoMixMode`).
    pub fn set_auto_mix_mode(engine: &Engine, mode: &str) -> BridgeResult<()> {
        let c_mode =
            CString::new(mode).map_err(|_| BridgeError::InvalidArgument("nul in mode".into()))?;
        // SAFETY: Engine handle is live and string is valid NUL-terminated.
        tae_status_result(engine.with_raw_handle(|handle|unsafe {
            tae_sys::TAE_SetBridgeAutoMixMode(handle, c_mode.as_ptr())
        }))
    }
}

// ---------------------------------------------------------------------------
// Async TLS BridgeReceiverServer & BridgeSender (Electron `bridgeRuntime.ts` wire protocol)
// ---------------------------------------------------------------------------

/// Receiver backend sink driven by [`BridgeReceiverServer`].
pub trait BridgeReceiverSink: Send + Sync {
    /// Called only after TLS pairing authentication. Hardware sinks claim and inspect their actual device.
    fn begin_session(&self)->BridgeResult<BridgeReceiverFacts>{Ok(self.facts())}
    fn end_session(&self){}
    /// Opens or re-opens output stream for `format` (`kind=1` or `kind=2`).
    fn open_stream(&self, format: BridgeAudioFormat) -> BridgeResult<BridgeReceiverFacts>;
    /// Starts the output device stream if not yet running.
    fn start(&self) -> BridgeResult<()>;
    /// Delivers decoded audio frames into the output ring buffer and returns updated facts.
    fn write_audio(&self, packet: &BridgeAudioPacket) -> BridgeResult<BridgeReceiverFacts>;
    /// Returns full structured receiver telemetry (`BridgeReceiverFacts`).
    fn facts(&self) -> BridgeReceiverFacts;
    /// Prepares timed or adaptive playback mode and returns updated facts.
    fn prepare_timed(&self, adaptive: bool) -> BridgeResult<BridgeReceiverFacts>;
    /// Applies adaptive rate correction in PPM (`expected_generation` fence).
    fn set_timed_correction(
        &self,
        ppm: f64,
        expected_generation: u64,
    ) -> BridgeResult<BridgeReceiverFacts>;
    /// Arms playback start against receiver monotonic clock.
    fn arm_timed(
        &self,
        start_at_receiver_ms: f64,
        expected_generation: u64,
        media_frame: u64,
    ) -> BridgeResult<BridgeReceiverFacts>;
    /// Cancels timed mode and resets stream cleanly.
    fn cancel_timed(&self) -> BridgeResult<BridgeReceiverFacts>;
    /// Disables timed alignment cleanly at EOF (`EndBridgeTimedReceiver`).
    fn end_timed(&self) -> BridgeResult<()>;
    /// Flushes receiver ring buffer and closes stream.
    fn flush(&self);
}

/// Sink implementation backed by `NativeBridgeReceiver` (`twilight-audio-engine.dll`).
pub struct NativeReceiverSink {
    backend: String,
    session_owned:AtomicBool,
    observed_caps:Mutex<(bool,bool)>,
    device: String,
    default_format: BridgeAudioFormat,
    state: Mutex<Option<(BridgeAudioFormat, NativeBridgeReceiver)>>,
    capacity_frames: u32,
}

impl NativeReceiverSink {
    /// Creates a sink targeting `backend` (e.g. `"wasapi"`) and `device`.
    #[must_use]
    pub fn new(
        backend: impl Into<String>,
        device: impl Into<String>,
        default_format: BridgeAudioFormat,
        capacity_frames: u32,
    ) -> Self {
        Self {
            session_owned:AtomicBool::new(false),
            observed_caps:Mutex::new((false,false)),
            backend: backend.into(),
            device: device.into(),
            default_format,
            state: Mutex::new(None),
            capacity_frames: capacity_frames.max(4096),
        }
    }

    fn stopped_facts(&self) -> BridgeReceiverFacts {
        let (timed,adaptive)=*self.observed_caps.lock();
        BridgeReceiverFacts {
            sample_rate: self.default_format.sample_rate,
            channels: self.default_format.channels,
            wire_format: self.default_format.wire_format,
            channel_mask: self.default_format.channel_mask,
            adaptive_supported:adaptive,
            timed_start:timed.then(||BridgeTimedStartFacts{supported:true,state:"disabled".into(),..Default::default()}),
            capacity_frames: u64::from(self.capacity_frames),
            backend: self.backend.clone(),
            device_name: self.device.clone(),
            ..BridgeReceiverFacts::default()
        }
    }
}

impl BridgeReceiverSink for NativeReceiverSink {
    fn begin_session(&self)->BridgeResult<BridgeReceiverFacts>{
        if self.session_owned.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_err(){return Err(BridgeError::Protocol("此接收端已由另一条连接使用".into()));}
        match self.open_stream(self.default_format){Ok(f)=>Ok(f),Err(e)=>{self.session_owned.store(false,Ordering::Release);Err(e)}}
    }
    fn end_session(&self){self.flush();self.session_owned.store(false,Ordering::Release);}
    fn open_stream(&self, format: BridgeAudioFormat) -> BridgeResult<BridgeReceiverFacts> {
        let mut guard = self.state.lock();
        let needs_reopen = guard.as_ref().is_none_or(|(cur, _)| *cur != format);
        if needs_reopen {
            let rx = if format.requires_v2_header() {
                NativeBridgeReceiver::open_stream(&self.backend, &self.device, format)?
            } else {
                NativeBridgeReceiver::open_pcm(
                    &self.backend,
                    &self.device,
                    format.sample_rate as i32,
                    format.channels as i32,
                )?
            };
            let facts = rx.facts()?;
            *self.observed_caps.lock()=(facts.timed_start.as_ref().is_some_and(|t|t.supported),facts.adaptive_supported);
            *guard = Some((format, rx));
            return Ok(facts);
        }
        Ok(guard
            .as_ref()
            .and_then(|(_, rx)| rx.facts().ok())
            .unwrap_or_else(|| self.stopped_facts()))
    }

    fn start(&self) -> BridgeResult<()> {
        let guard = self.state.lock();
        if let Some((_, rx)) = guard.as_ref() {
            rx.start()?;
        }
        Ok(())
    }

    fn write_audio(&self, packet: &BridgeAudioPacket) -> BridgeResult<BridgeReceiverFacts> {
        let format = BridgeAudioFormat::new(
            packet.sample_rate,
            packet.channels,
            packet.wire_format,
            packet.channel_mask,
        )?;
        let mut guard = self.state.lock();
        let reopen = guard.as_ref().is_none_or(|(cur, _)| *cur != format);
        if reopen {
            drop(guard);
            self.open_stream(format)?;
            guard = self.state.lock();
        }
        let Some((_, rx)) = guard.as_ref() else {
            return Err(BridgeError::Protocol("receiver not initialized".into()));
        };
        if matches!(packet.wire_format, BridgeWireFormat::Float32Le) && !packet.is_v2 {
            let floats: Vec<f32> = packet
                .payload
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            rx.write_pcm(&floats, packet.frames as usize)?;
        } else {
            rx.write_audio(&packet.payload)?;
        }
        rx.facts()
    }

    fn facts(&self) -> BridgeReceiverFacts {
        let guard = self.state.lock();
        guard
            .as_ref()
            .and_then(|(_, rx)| rx.facts().ok())
            .unwrap_or_else(|| self.stopped_facts())
    }

    fn prepare_timed(&self, adaptive: bool) -> BridgeResult<BridgeReceiverFacts> {
        self.flush();
        self.open_stream(self.default_format)?;
        let guard = self.state.lock();
        let rx = &guard
            .as_ref()
            .ok_or_else(|| BridgeError::Protocol("no open receiver stream".into()))?
            .1;
        if adaptive {
            rx.prepare_adaptive()?;
        } else {
            rx.prepare_timed()?;
        }
        rx.facts()
    }

    fn set_timed_correction(
        &self,
        ppm: f64,
        expected_generation: u64,
    ) -> BridgeResult<BridgeReceiverFacts> {
        let guard = self.state.lock();
        let rx = &guard
            .as_ref()
            .ok_or_else(|| BridgeError::Protocol("no open receiver stream".into()))?
            .1;
        rx.set_timed_correction(ppm, expected_generation)?;
        rx.facts()
    }

    fn arm_timed(
        &self,
        start_at_receiver_ms: f64,
        expected_generation: u64,
        media_frame: u64,
    ) -> BridgeResult<BridgeReceiverFacts> {
        let guard = self.state.lock();
        let rx = &guard
            .as_ref()
            .ok_or_else(|| BridgeError::Protocol("no open receiver stream".into()))?
            .1;
        rx.arm_timed(start_at_receiver_ms, expected_generation, media_frame)?;
        rx.facts()
    }

    fn cancel_timed(&self) -> BridgeResult<BridgeReceiverFacts> {
        self.flush();
        Ok(self.stopped_facts())
    }

    fn end_timed(&self) -> BridgeResult<()> {
        let guard = self.state.lock();
        let rx = &guard
            .as_ref()
            .ok_or_else(|| BridgeError::Protocol("no open receiver stream".into()))?
            .1;
        rx.end_timed()
    }

    fn flush(&self) {
        *self.state.lock() = None;
    }
}

/// Encrypted TLS Bridge receiver server listening on TCP and validating client tokens in constant time.
pub struct BridgeReceiverServer {
    local_addr: SocketAddr,
    token: String,
    fingerprint: String,
    shutdown: Arc<AtomicBool>,
    task: Option<JoinHandle<()>>,
}

impl BridgeReceiverServer {
    /// Binds a TLS listener, advertises via generated or persistent identity, and serves one sink.
    pub async fn start(
        bind_addr: SocketAddr,
        identity: RemoteTlsIdentity,
        peer_name: impl Into<String>,
        token: impl Into<String>,
        sink: Arc<dyn BridgeReceiverSink>,
    ) -> BridgeResult<Self> {
        let token = token.into().to_ascii_lowercase();
        validate_bridge_token(&token)?;
        let fingerprint = identity.fingerprint.clone();
        let server_cfg = identity.server_config()?;
        let acceptor = TlsAcceptor::from(server_cfg);
        let listener = TcpListener::bind(bind_addr).await?;
        let local_addr = listener.local_addr()?;
        let peer_name = peer_name.into();
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_bg = Arc::clone(&shutdown);
        let expected_token = token.clone();

        let task = tokio::spawn(async move {
            while !shutdown_bg.load(Ordering::Acquire) {
                let accept_res =
                    tokio::time::timeout(Duration::from_millis(250), listener.accept()).await;
                let Ok(Ok((stream, _peer))) = accept_res else {
                    continue;
                };
                let _ = stream.set_nodelay(true);
                let acceptor_c = acceptor.clone();
                let tok_c = expected_token.clone();
                let name_c = peer_name.clone();
                let sink_c = Arc::clone(&sink);
                let stop_c = Arc::clone(&shutdown_bg);
                tokio::spawn(async move {
                    if let Err(err) =
                        serve_bridge_connection(stream, acceptor_c, tok_c, name_c, sink_c, stop_c)
                            .await
                    {
                        tracing::debug!(error = %err, "bridge receiver connection closed");
                    }
                });
            }
        });

        Ok(Self {
            local_addr,
            token,
            fingerprint,
            shutdown,
            task: Some(task),
        })
    }

    /// Returns bound local socket address.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Builds the `twilight-bridge://` URI clients must connect with (replacing `0.0.0.0` with `host`).
    #[must_use]
    pub fn uri_for_host(&self, advertised_host: &str) -> BridgeUri {
        BridgeUri {
            host: advertised_host.to_string(),
            port: self.local_addr.port(),
            token: self.token.clone(),
            fingerprint: self.fingerprint.clone(),
        }
    }

    /// Stops accepting new connections and signals active sessions to terminate.
    pub async fn shutdown(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.task.take() {
            let _ = handle.await;
        }
    }
}

impl Drop for BridgeReceiverServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.task.take() {
            handle.abort();
        }
    }
}

fn compute_pull_offer(facts: &BridgeReceiverFacts) -> u32 {
    let cap = facts.capacity_frames.max(4096);
    let rate = u64::from(facts.sample_rate.max(44_100));
    let target = cap.min((rate / 10).max(facts.prebuffer_frames));
    let mut offered = target
        .saturating_sub(facts.buffered_frames)
        .min(u64::from(BRIDGE_MAX_PULL_FRAMES));
    if let Some(adaptive) = &facts.adaptive {
        offered = offered.min(adaptive.input_credit_frames);
    }
    offered as u32
}

async fn serve_bridge_connection(
    stream: TcpStream,
    acceptor: TlsAcceptor,
    expected_token: String,
    peer_name: String,
    sink: Arc<dyn BridgeReceiverSink>,
    shutdown: Arc<AtomicBool>,
) -> BridgeResult<()> {
    let tls_stream = tokio::time::timeout(
        Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS),
        acceptor.accept(stream),
    )
    .await
    .map_err(|_| BridgeError::Timeout("TLS accept timed out".into()))?
    .map_err(|e| BridgeError::Tls(format!("TLS handshake error: {e}")))?;

    let (mut reader, mut writer) = tokio::io::split(tls_stream);

    // Must authenticate with `hello` (version=1) carrying matching 48-hex token in constant time.
    let first = tokio::time::timeout(
        Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS),
        read_bridge_frame(&mut reader),
    )
    .await
    .map_err(|_| BridgeError::Timeout("bridge hello timed out".into()))??;

    let BridgePacket::Control(BridgeControlMessage::Hello { version, token, capabilities:offered }) = first else {
        return Err(BridgeError::Unauthorized(
            "expected bridge hello frame".into(),
        ));
    };

    if version != 1 || !constant_time_eq_str(&token.to_ascii_lowercase(), &expected_token) {
        let _ = write_bridge_frame(
            &mut writer,
            &BridgePacket::Control(BridgeControlMessage::Error {
                code: "unauthorized".into(),
                message: "invalid bridge token or version".into(),
            }),
        )
        .await;
        return Err(BridgeError::Unauthorized("invalid bridge token".into()));
    }

    let initial_facts=match sink.begin_session(){Ok(f)=>f,Err(e)=>{
        let _=write_bridge_frame(&mut writer,&BridgePacket::Control(BridgeControlMessage::Error{code:"unavailable".into(),message:e.to_string()})).await;return Err(e);
    }};
    struct SessionLease<'a>(&'a dyn BridgeReceiverSink);
    impl Drop for SessionLease<'_>{fn drop(&mut self){self.0.end_session();}}
    let _lease=SessionLease(sink.as_ref());
    let extended=BridgeAudioFormat::new(initial_facts.sample_rate,initial_facts.channels,initial_facts.wire_format,initial_facts.channel_mask)?.requires_v2_header();
    let supports=|name:&str|offered.iter().any(|s|s==name);
    if extended&&!supports("typed-audio-v2"){return Err(BridgeError::Protocol("该输出格式需要扩展音频协议".into()));}
    let mut capabilities=Vec::new();
    if supports("typed-audio-v2"){capabilities.push("typed-audio-v2".to_owned());}
    if !extended&&supports("clock-v1"){
        capabilities.push("clock-v1".into());
        if supports("timed-start-v1")&&initial_facts.timed_start.as_ref().is_some_and(|t|t.supported){
            capabilities.push("timed-start-v1".into());
            if supports("adaptive-pcm-v1")&&initial_facts.adaptive_supported{capabilities.push("adaptive-pcm-v1".into());}
        }
    }
    write_bridge_frame(
        &mut writer,
        &BridgePacket::Control(BridgeControlMessage::Ready {
            version: 1,
            name: peer_name,
            facts: initial_facts.clone(),
            capabilities,
        }),
    )
    .await?;

    let (out_tx, mut out_rx) = mpsc::channel::<BridgePacket>(64);
    let writer_task = tokio::spawn(async move {
        while let Some(pkt) = out_rx.recv().await {
            if write_bridge_frame(&mut writer, &pkt).await.is_err() {
                break;
            }
        }
        let _ = writer.shutdown().await;
    });

    struct AbortOnExit(tokio::task::AbortHandle);
    impl Drop for AbortOnExit { fn drop(&mut self){self.0.abort();} }
    let _writer_guard=AbortOnExit(writer_task.abort_handle());

    let credit_seq = Arc::new(AtomicU32::new(0));
    let waiting_pull = Arc::new(AtomicBool::new(false));
    let inbound_queued_bytes = Arc::new(AtomicU64::new(0));

    let issue_pull = {
        let sink_p = Arc::clone(&sink);
        let credit_p = Arc::clone(&credit_seq);
        let waiting_p = Arc::clone(&waiting_pull);
        let tx_p = out_tx.clone();
        move || {
            if waiting_p.load(Ordering::Acquire) {
                return;
            }
            let facts = sink_p.facts();
            let frames = compute_pull_offer(&facts);
            if frames == 0 {
                return;
            }
            let next_credit = credit_p.fetch_add(1, Ordering::AcqRel) + 1;
            waiting_p.store(true, Ordering::Release);
            let _ = tx_p.try_send(BridgePacket::Control(BridgeControlMessage::Pull {
                credit: next_credit,
                frames,
                facts,
            }));
        }
    };

    // Issue immediate initial pull grant after `ready`, matching `bridgeRuntime.ts:362`.
    issue_pull();

    // 10 ms credit-pull timer matching `bridgeRuntime.ts:329-338`.
    let pull_task = {
        let stop_pull = Arc::clone(&shutdown);
        let waiting_p = Arc::clone(&waiting_pull);
        let credit_p = Arc::clone(&credit_seq);
        let sink_p = Arc::clone(&sink);
        let tx_p = out_tx.clone();
        tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(Duration::from_millis(BRIDGE_CREDIT_POLL_INTERVAL_MS));
            while !stop_pull.load(Ordering::Acquire) {
                interval.tick().await;
                if !waiting_p.load(Ordering::Acquire) {
                    let facts = sink_p.facts();
                    let frames = compute_pull_offer(&facts);
                    if frames > 0 {
                        let next_credit = credit_p.fetch_add(1, Ordering::AcqRel) + 1;
                        waiting_p.store(true, Ordering::Release);
                        let _ = tx_p.try_send(BridgePacket::Control(BridgeControlMessage::Pull {
                            credit: next_credit,
                            frames,
                            facts,
                        }));
                    }
                }
            }
        })
    };

    let _pull_guard=AbortOnExit(pull_task.abort_handle());
    let mut res = Ok(());
    while !shutdown.load(Ordering::Acquire) {
        let pkt = match tokio::time::timeout(
            Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS),
            read_bridge_frame(&mut reader),
        )
        .await
        {
            Ok(Ok(pkt)) => pkt,
            Ok(Err(e)) => {
                res = Err(e);
                break;
            }
            Err(_) => {
                res = Err(BridgeError::Timeout(
                    "bridge receiver liveness timeout".into(),
                ));
                break;
            }
        };
        let remote_receive_ms = monotonic_ms();

        match pkt {
            BridgePacket::Audio(audio) => {
                let current_credit = credit_seq.load(Ordering::Acquire);
                if audio.credit != current_credit {
                    continue; // Stale or revoked pull token, per `bridgeRuntime.ts:465`.
                }
                let sz = audio.payload.len() as u64;
                let prev = inbound_queued_bytes.fetch_add(sz, Ordering::AcqRel);
                if prev + sz > BRIDGE_MAX_INBOUND_BUFFER_BYTES as u64 {
                    inbound_queued_bytes.fetch_sub(sz, Ordering::AcqRel);
                    res = Err(BridgeError::Protocol(
                        "bridge inbound buffer cap (256 KiB) exceeded".into(),
                    ));
                    break;
                }
                let _facts = sink.write_audio(&audio)?;
                inbound_queued_bytes.fetch_sub(sz, Ordering::AcqRel);
                waiting_pull.store(false, Ordering::Release);
                issue_pull();
            }
            BridgePacket::Control(ctrl) => match ctrl {
                BridgeControlMessage::Idle { credit, eof } => {
                    if credit == credit_seq.load(Ordering::Acquire) {
                        if eof {
                            let _ = sink.end_timed();
                        } else {
                            let _ = sink.start();
                        }
                        waiting_pull.store(false, Ordering::Release);
                    }
                }
                BridgeControlMessage::Flush { .. } => {
                    sink.flush();
                    waiting_pull.store(false, Ordering::Release);
                    credit_seq.fetch_add(1, Ordering::AcqRel);
                    issue_pull();
                }
                BridgeControlMessage::ClockProbe { seq, epoch } => {
                    let native_read_before_ms = monotonic_ms();
                    let facts = sink.facts();
                    let native_read_after_ms = monotonic_ms();
                    let remote_send_ms = monotonic_ms();
                    let _ = out_tx
                        .send(BridgePacket::Control(BridgeControlMessage::ClockPong {
                            seq,
                            epoch,
                            remote_receive_ms,
                            remote_send_ms,
                            native_read_before_ms,
                            native_read_after_ms,
                            clock: facts.clock.clone(),
                            facts: Some(facts),
                        }))
                        .await;
                }
                BridgeControlMessage::TimedPrepare {
                    request_id,
                    epoch,
                    adaptive,
                } => {
                    waiting_pull.store(false, Ordering::Release);
                    credit_seq.fetch_add(1, Ordering::AcqRel);
                    let reply = match sink.prepare_timed(adaptive) {
                        Ok(facts) => BridgeControlMessage::TimedResult {
                            request_id,
                            epoch,
                            ok: true,
                            facts: Some(facts),
                            error: None,
                        },
                        Err(e) => BridgeControlMessage::TimedResult {
                            request_id,
                            epoch,
                            ok: false,
                            facts: Some(sink.facts()),
                            error: Some(e.to_string()),
                        },
                    };
                    let _ = out_tx.send(BridgePacket::Control(reply)).await;
                }
                BridgeControlMessage::TimedRate {
                    request_id,
                    epoch,
                    ppm,
                    stream_generation,
                    ..
                } => {
                    let reply = match sink.set_timed_correction(ppm, stream_generation) {
                        Ok(facts) => BridgeControlMessage::TimedResult {
                            request_id,
                            epoch,
                            ok: true,
                            facts: Some(facts),
                            error: None,
                        },
                        Err(e) => BridgeControlMessage::TimedResult {
                            request_id,
                            epoch,
                            ok: false,
                            facts: Some(sink.facts()),
                            error: Some(e.to_string()),
                        },
                    };
                    let _ = out_tx.send(BridgePacket::Control(reply)).await;
                }
                BridgeControlMessage::TimedArm {
                    request_id,
                    epoch,
                    start_at_receiver_ms,
                    media_frame,
                    stream_generation,
                    ..
                } => {
                    let reply = match sink.arm_timed(
                        start_at_receiver_ms,
                        stream_generation,
                        media_frame,
                    ) {
                        Ok(facts) => BridgeControlMessage::TimedResult {
                            request_id,
                            epoch,
                            ok: true,
                            facts: Some(facts),
                            error: None,
                        },
                        Err(e) => BridgeControlMessage::TimedResult {
                            request_id,
                            epoch,
                            ok: false,
                            facts: Some(sink.facts()),
                            error: Some(e.to_string()),
                        },
                    };
                    let _ = out_tx.send(BridgePacket::Control(reply)).await;
                }
                BridgeControlMessage::TimedCancel { request_id, epoch } => {
                    waiting_pull.store(false, Ordering::Release);
                    credit_seq.fetch_add(1, Ordering::AcqRel);
                    let (ok,facts,error)=match sink.cancel_timed(){
                        Ok(f)=>(true,Some(f),None),Err(e)=>(false,Some(sink.facts()),Some(e.to_string()))
                    };
                    let _=out_tx.send(BridgePacket::Control(BridgeControlMessage::TimedResult{request_id,epoch,ok,facts,error})).await;
                }
                BridgeControlMessage::Bye => break,
                _ => {}
            },
        }
    }

    drop(issue_pull);
    pull_task.abort();
    let _=pull_task.await;
    drop(out_tx);
    let _ = writer_task.await;
    res
}

#[derive(Debug, Clone, Copy)]
struct PullGrant {
    credit: u32,
    frames: u32,
}

/// Encrypted TLS Bridge client connecting to a [`BridgeUri`] endpoint with strict cert pinning.
pub struct BridgeSender {
    peer_name: String,
    active_pull: Arc<Mutex<Option<PullGrant>>>,
    pull_notify: Arc<Notify>,
    in_flight_bytes: Arc<AtomicU64>,
    latest_facts: Arc<RwLock<BridgeReceiverFacts>>,
    capabilities: Vec<String>,
    pending_pongs: Arc<Mutex<HashMap<u64, oneshot::Sender<BridgeClockSample>>>>,
    pending_timed: Arc<Mutex<HashMap<u64, oneshot::Sender<BridgeResult<BridgeReceiverFacts>>>>>,
    out_tx: mpsc::Sender<OutFrame>,
    closed: Arc<AtomicBool>,
    next_seq: AtomicU64,
    epoch: AtomicU32,
    tasks: Vec<JoinHandle<()>>,
}

struct OutFrame {
    bytes: Vec<u8>,
    payload_bytes: u64,
}

impl BridgeSender {
    /// Connects via TLSv1.2+ with strict SHA-256 fingerprint verification and completes `hello` -> `ready`.
    pub async fn connect(uri: &BridgeUri, _client_name: impl Into<String>) -> BridgeResult<Self> {
        let client_cfg = pinned_client_config(&uri.fingerprint)?;
        let connector = TlsConnector::from(client_cfg);
        let addr_str = if uri.host.contains(':') {
            format!("[{}]:{}", uri.host, uri.port)
        } else {
            format!("{}:{}", uri.host, uri.port)
        };
        let tcp = tokio::time::timeout(
            Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS),
            TcpStream::connect(&addr_str),
        )
        .await
        .map_err(|_| BridgeError::Timeout(format!("bridge connect timeout to {addr_str}")))??;
        let _ = tcp.set_nodelay(true);

        let server_name = ServerName::try_from("localhost")
            .map_err(|e| BridgeError::Tls(format!("invalid SNI fallback: {e}")))?;
        let mut tls = tokio::time::timeout(
            Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS),
            connector.connect(server_name, tcp),
        )
        .await
        .map_err(|_| BridgeError::Timeout("bridge TLS handshake timed out".into()))?
        .map_err(|e| BridgeError::Tls(format!("bridge TLS pinning/handshake error: {e}")))?;

        write_bridge_frame(
            &mut tls,
            &BridgePacket::Control(BridgeControlMessage::Hello {
                version: 1,
                token: uri.token.clone(),
                capabilities: vec![
                    "clock-v1".into(),
                    "timed-start-v1".into(),
                    "adaptive-pcm-v1".into(),
                    "typed-audio-v2".into(),
                ],
            }),
        )
        .await?;

        let ready = tokio::time::timeout(
            Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS),
            read_bridge_frame(&mut tls),
        )
        .await
        .map_err(|_| BridgeError::Timeout("bridge ready timed out".into()))??;

        let (peer_name, initial_facts, capabilities) = match ready {
            BridgePacket::Control(BridgeControlMessage::Ready {
                version: 1,
                name,
                facts,
                capabilities,
            }) => (name, facts, capabilities),
            BridgePacket::Control(BridgeControlMessage::Error { code, message }) => {
                return Err(BridgeError::Unauthorized(format!("{code}: {message}")));
            }
            _ => {
                return Err(BridgeError::Protocol(
                    "expected bridge ready packet after hello".into(),
                ));
            }
        };

        let (mut reader, mut writer) = tokio::io::split(tls);
        let active_pull = Arc::new(Mutex::new(None::<PullGrant>));
        let pull_notify = Arc::new(Notify::new());
        let in_flight_bytes = Arc::new(AtomicU64::new(0));
        let latest_facts = Arc::new(RwLock::new(initial_facts));
        let pending_pongs: Arc<Mutex<HashMap<u64, oneshot::Sender<BridgeClockSample>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending_timed = Arc::new(Mutex::new(HashMap::<
            u64,
            oneshot::Sender<BridgeResult<BridgeReceiverFacts>>,
        >::new()));
        let closed = Arc::new(AtomicBool::new(false));
        let (out_tx, mut out_rx) = mpsc::channel::<OutFrame>(128);

        let in_flight_w = Arc::clone(&in_flight_bytes);
        let closed_w = Arc::clone(&closed);
        let writer_handle = tokio::spawn(async move {
            while let Some(frame) = out_rx.recv().await {
                if writer.write_all(&frame.bytes).await.is_err() || writer.flush().await.is_err() {
                    closed_w.store(true, Ordering::Release);
                    break;
                }
                in_flight_w.fetch_sub(frame.payload_bytes, Ordering::AcqRel);
            }
            let _ = writer.shutdown().await;
        });

        let pull_r = Arc::clone(&active_pull);
        let notify_r = Arc::clone(&pull_notify);
        let facts_r = Arc::clone(&latest_facts);
        let pongs_r = Arc::clone(&pending_pongs);
        let timed_r = Arc::clone(&pending_timed);
        let closed_r = Arc::clone(&closed);
        let reader_handle = tokio::spawn(async move {
            while !closed_r.load(Ordering::Acquire) {
                let pkt = match tokio::time::timeout(
                    Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS),
                    read_bridge_frame(&mut reader),
                )
                .await
                {
                    Ok(Ok(pkt)) => pkt,
                    _ => break,
                };
                if let BridgePacket::Control(ctrl) = pkt {
                    match ctrl {
                        BridgeControlMessage::Pull {
                            credit,
                            frames,
                            facts,
                        } => {
                            *facts_r.write() = facts;
                            *pull_r.lock() = Some(PullGrant { credit, frames });
                            notify_r.notify_waiters();
                        }
                        BridgeControlMessage::ClockPong {
                            seq,
                            remote_receive_ms,
                            remote_send_ms,
                            native_read_before_ms,
                            native_read_after_ms,
                            clock,
                            facts,
                            ..
                        } => {
                            let core_recv_ms = monotonic_ms();
                            if let Some(f) = facts {
                                *facts_r.write() = f;
                            } else if let Some(clk) = clock {
                                facts_r.write().clock = Some(clk);
                            }
                            let _ = (native_read_before_ms, native_read_after_ms);
                            if let Some(tx) = pongs_r.lock().remove(&seq) {
                                let _ = tx.send(BridgeClockSample {
                                    core_send_ms: core_recv_ms
                                        - (remote_send_ms - remote_receive_ms),
                                    receiver_recv_ms: remote_receive_ms,
                                    receiver_send_ms: remote_send_ms,
                                    core_recv_ms,
                                });
                            }
                        }
                        BridgeControlMessage::TimedResult {
                            request_id,
                            ok,
                            facts,
                            error,
                            ..
                        } => {
                            if let Some(f) = &facts {
                                *facts_r.write() = f.clone();
                            }
                            if let Some(tx) = timed_r.lock().remove(&request_id) {
                                let _ = tx.send(if ok {
                                    Ok(facts.unwrap_or_default())
                                } else {
                                    Err(BridgeError::SyncFault(
                                        error.unwrap_or_else(|| "timed operation failed".into()),
                                    ))
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
            closed_r.store(true, Ordering::Release);
            notify_r.notify_waiters();
        });

        let closed_k = Arc::clone(&closed);
        let in_flight_k = Arc::clone(&in_flight_bytes);
        let out_tx_k = out_tx.clone();
        let keepalive_handle = tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(
                (BRIDGE_LIVENESS_TIMEOUT_MS / 3).max(500),
            ));
            interval.tick().await; // skip immediate tick right after handshake
            let mut seq: u64 = 1;
            while !closed_k.load(Ordering::Acquire) {
                interval.tick().await;
                if closed_k.load(Ordering::Acquire) {
                    break;
                }
                let pkt = BridgePacket::Control(BridgeControlMessage::ClockProbe {
                    seq: 0x8000_0000_0000_0000 | seq,
                    epoch: 1,
                });
                if let Ok(bytes) = encode_bridge_frame(&pkt) {
                    let payload_bytes = bytes.len() as u64;
                    in_flight_k.fetch_add(payload_bytes, Ordering::AcqRel);
                    if out_tx_k
                        .try_send(OutFrame {
                            bytes,
                            payload_bytes,
                        })
                        .is_err()
                    {
                        in_flight_k.fetch_sub(payload_bytes, Ordering::AcqRel);
                    }
                }
                seq = seq.wrapping_add(1);
            }
        });

        Ok(Self {
            peer_name,
            active_pull,
            pull_notify,
            in_flight_bytes,
            latest_facts,
            capabilities,
            pending_pongs,
            pending_timed,
            out_tx,
            closed,
            next_seq: AtomicU64::new(1),
            epoch: AtomicU32::new(1),
            tasks: vec![writer_handle, reader_handle, keepalive_handle],
        })
    }

    /// Transport epoch attached by the sender after validating a native source timeline.
    pub fn transport_epoch(&self)->u32{self.epoch.load(Ordering::Acquire)}

    /// Returns the authenticated receiver peer name.
    #[must_use]
    pub fn is_connected(&self) -> bool { !self.closed.load(Ordering::Acquire) }

    pub fn peer_name(&self) -> &str {
        &self.peer_name
    }

    /// Returns receiver capabilities advertised inside `ready`.
    #[must_use]
    pub fn capabilities(&self) -> &[String] {
        &self.capabilities
    }

    /// Returns latest advertised `BridgeReceiverFacts`.
    #[must_use]
    pub fn facts(&self) -> BridgeReceiverFacts {
        self.latest_facts.read().clone()
    }

    /// Returns available pull offer frames (`0` if waiting for next `pull`).
    #[must_use]
    pub fn credit_frames(&self) -> u32 {
        self.active_pull.lock().map_or(0, |p| p.frames)
    }

    /// Sends an encoded audio frame (`kind = 1` or `kind = 2`) honoring `pull` grants and the `128 KiB` write cap.
    pub async fn send_audio(&self, mut packet: BridgeAudioPacket) -> BridgeResult<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(BridgeError::Protocol("bridge sender closed".into()));
        }
        let deadline =
            tokio::time::Instant::now() + Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS);
        let grant = loop {
            if self.closed.load(Ordering::Acquire) {
                return Err(BridgeError::Protocol("bridge sender closed".into()));
            }
            let buf_ok = self.in_flight_bytes.load(Ordering::Acquire) as usize
                + packet.payload.len()
                + BRIDGE_HEADER_V2_BYTES
                <= BRIDGE_MAX_WRITE_BUFFER_BYTES;
            if buf_ok {
                let mut pull = self.active_pull.lock();
                if let Some(g) = *pull {
                    if g.frames >= packet.frames {
                        *pull = None;
                        break g;
                    }
                }
            }
            let fut = self.pull_notify.notified();
            tokio::time::timeout_at(deadline, fut)
                .await
                .map_err(|_| BridgeError::Timeout("bridge pull grant wait timed out".into()))?;
        };
        packet.credit = grant.credit;
        packet.epoch = self.epoch.load(Ordering::Acquire);
        self.enqueue_packet(BridgePacket::Audio(packet)).await
    }

    /// Replies to the active `pull` grant with `idle` when source buffers are momentarily empty or at EOF.
    pub async fn send_idle(&self, eof: bool) -> BridgeResult<()> {
        let grant = self.active_pull.lock().take();
        if let Some(g) = grant {
            self.enqueue_packet(BridgePacket::Control(BridgeControlMessage::Idle {
                credit: g.credit,
                eof,
            }))
            .await?;
        }
        Ok(())
    }

    /// Sends `flush` advancing transport epoch cleanly.
    pub async fn flush(&self) -> BridgeResult<u32> {
        let next_epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        *self.active_pull.lock() = None;
        self.enqueue_packet(BridgePacket::Control(BridgeControlMessage::Flush {
            epoch: next_epoch,
        }))
        .await?;
        Ok(next_epoch)
    }

    /// Sends a `clock-probe` message and awaits `clock-pong` using receiver monotonic timestamps.
    pub async fn ping_clock(&self) -> BridgeResult<BridgeClockSample> {
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let epoch = self.epoch.load(Ordering::Acquire);
        let (tx, rx) = oneshot::channel();
        self.pending_pongs.lock().insert(seq, tx);
        let core_send_ms = monotonic_ms();
        self.enqueue_packet(BridgePacket::Control(BridgeControlMessage::ClockProbe {
            seq,
            epoch,
        }))
        .await?;
        let mut sample =
            tokio::time::timeout(Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS), rx)
                .await
                .map_err(|_| BridgeError::Timeout("clock-probe timed out".into()))?
                .map_err(|_| BridgeError::Protocol("clock-probe channel dropped".into()))?;
        sample.core_send_ms = core_send_ms;
        Ok(sample)
    }

    /// Sends `timed-prepare` and awaits `timed-result`.
    pub async fn prepare_timed(&self, adaptive: bool) -> BridgeResult<BridgeReceiverFacts> {
        let request_id = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let epoch = self.epoch.load(Ordering::Acquire);
        self.request_timed(
            BridgeControlMessage::TimedPrepare {
                request_id,
                epoch,
                adaptive,
            },
            request_id,
        )
        .await
    }

    /// Sends `timed-rate` adaptive PPM correction and awaits `timed-result`.
    pub async fn set_timed_correction(
        &self,
        ppm: f64,
        stream_generation: u64,
        clock_epoch: u64,
    ) -> BridgeResult<BridgeReceiverFacts> {
        let request_id = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let epoch = self.epoch.load(Ordering::Acquire);
        self.request_timed(
            BridgeControlMessage::TimedRate {
                request_id,
                epoch,
                ppm,
                stream_generation,
                clock_epoch,
            },
            request_id,
        )
        .await
    }

    /// Sends `timed-arm` and awaits `timed-result`.
    pub async fn arm_timed(
        &self,
        start_at_receiver_ms: f64,
        stream_generation: u64,
        clock_epoch: u64,
        media_frame: u64,
    ) -> BridgeResult<BridgeReceiverFacts> {
        let request_id = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let epoch = self.epoch.load(Ordering::Acquire);
        self.request_timed(
            BridgeControlMessage::TimedArm {
                request_id,
                epoch,
                start_at_receiver_ms,
                media_frame,
                stream_generation,
                clock_epoch,
            },
            request_id,
        )
        .await
    }

    /// Sends `timed-cancel` and awaits `timed-result`.
    pub async fn cancel_timed(&self) -> BridgeResult<BridgeReceiverFacts> {
        let request_id = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let epoch = self.epoch.load(Ordering::Acquire);
        let facts=self.request_timed(
            BridgeControlMessage::TimedCancel { request_id, epoch },
            request_id,
        )
        .await?;
        if facts.started || !facts.timed_start.as_ref().is_some_and(|t|matches!(t.state.as_str(),"disabled"|"idle")){return Err(BridgeError::SyncFault("输出桥未确认定时播放已停止".into()));}
        Ok(facts)
    }

    async fn request_timed(
        &self,
        msg: BridgeControlMessage,
        request_id: u64,
    ) -> BridgeResult<BridgeReceiverFacts> {
        let (tx, rx) = oneshot::channel();
        self.pending_timed.lock().insert(request_id, tx);
        self.enqueue_packet(BridgePacket::Control(msg)).await?;
        tokio::time::timeout(Duration::from_millis(BRIDGE_LIVENESS_TIMEOUT_MS), rx)
            .await
            .map_err(|_| BridgeError::Timeout("timed control request timed out".into()))?
            .map_err(|_| BridgeError::Protocol("timed control channel dropped".into()))?
    }

    async fn enqueue_packet(&self, packet: BridgePacket) -> BridgeResult<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(BridgeError::Protocol("bridge sender closed".into()));
        }
        let bytes = encode_bridge_frame(&packet)?;
        let payload_bytes = bytes.len() as u64;
        self.in_flight_bytes
            .fetch_add(payload_bytes, Ordering::AcqRel);
        if self
            .out_tx
            .send(OutFrame {
                bytes,
                payload_bytes,
            })
            .await
            .is_err()
        {
            self.in_flight_bytes
                .fetch_sub(payload_bytes, Ordering::AcqRel);
            return Err(BridgeError::Protocol("bridge writer closed".into()));
        }
        Ok(())
    }

    /// Gracefully sends `Bye` and closes background transport tasks.
    pub async fn close(&mut self) {
        self.close_session().await;
    }

    /// Retire this particular connection even if an in-flight group still holds its handle.
    pub async fn close_session(&self) {
        let _ = self.enqueue_packet(BridgePacket::Control(BridgeControlMessage::Bye)).await;
        self.closed.store(true, Ordering::Release);
        for task in &self.tasks { task.abort(); }
    }
}

impl Drop for BridgeSender {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}

/// Async future wrapper convenience type for pluggable callbacks.
pub type BoxFuture<'a, T> = Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;
