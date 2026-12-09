//! Multi-zone sessions, SyncGroup orchestration, extended Audio Bridge host,
//! real signal-path computation, and DLNA/Chromecast discovery & casting (M5b F20).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::Arc;

use std::time::Duration;

use parking_lot::Mutex as SyncMutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tae::{AutoMixMode, ReplayGainMode};
use twilight_bridge::{
    BridgeAudioFormat,
    BridgeReceiverFacts, BridgeReceiverServer, BridgeReceiverSink, BridgeResult, BridgeSender,
    BridgeUri, BridgeWireFormat, CastDeviceInfo, CastProtocol,
    MemberObservation, RemoteHttpServerConfig, RemoteServerMode, RemoteTlsIdentity,
    SYNC_GROUP_SKEW_TOLERANCE_MS, SyncGroupDescriptor, SyncGroupEngine, SyncGroupMember,
    SyncGroupMemberOutput, SyncGroupPhase, discover_chromecasts, generate_bridge_token,
    monotonic_ms, sanitize_downstream_delay_ms,
};
use twilight_db::library::{LibraryPagedReader, LibraryQuery, SortDirection, query_window_snapshot};
use twilight_db::queue::{QueueInsertItem, read_queue_page};

use crate::error::{CoreError, CoreResult};
use crate::hub::{ActiveAudioZone, TwilightRuntime};
use crate::playback::PlaybackTransportState;

pub const MAX_CORE_ZONES: usize = 4;
pub const GROUP_MIN_MEMBERS: usize = 2;
pub const GROUP_MAX_MEMBERS: usize = MAX_CORE_ZONES;
pub const ZONE_NAME_MAX_LENGTH: usize = 80;
pub const LOCAL_ZONE_ID: &str = "local";

pub const PCM_BRIDGE_RATES: &[u32] = &[
    44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 352_800, 384_000, 705_600, 768_000,
];
pub const DOP_BRIDGE_RATES: &[u32] = &[
    176_400, 192_000, 352_800, 384_000, 705_600, 768_000, 1_411_200, 1_536_000,
];
pub const DSD_BRIDGE_RATES: &[u32] = &[
    2_822_400, 3_072_000, 5_644_800, 6_144_000, 11_289_600, 12_288_000, 22_579_200, 24_576_000,
];
pub const BRIDGE_CHANNEL_LAYOUTS: &[u8] = &[1, 2, 6, 8];

pub fn allowed_rates_for_wire_format(wire: BridgeWireFormat) -> &'static [u32] {
    match wire {
        BridgeWireFormat::Float32Le => PCM_BRIDGE_RATES,
        BridgeWireFormat::DopInt24Le => DOP_BRIDGE_RATES,
        BridgeWireFormat::DsdInt8Lsb1 | BridgeWireFormat::DsdInt8Msb1 | BridgeWireFormat::DsdInt8Ner8 => {
            DSD_BRIDGE_RATES
        }
    }
}

pub fn parse_bridge_wire_format(raw: &str) -> CoreResult<BridgeWireFormat> {
    parse_bridge_wire_format_for(raw, crate::i18n::AppLocale::ZhCn)
}

pub fn parse_bridge_wire_format_for(
    raw: &str,
    locale: crate::i18n::AppLocale,
) -> CoreResult<BridgeWireFormat> {
    match raw.trim() {
        "float32-le" => Ok(BridgeWireFormat::Float32Le),
        "dop-int24-le" => Ok(BridgeWireFormat::DopInt24Le),
        "dsd-int8-lsb1" => Ok(BridgeWireFormat::DsdInt8Lsb1),
        "dsd-int8-msb1" => Ok(BridgeWireFormat::DsdInt8Msb1),
        "dsd-int8-ner8" => Ok(BridgeWireFormat::DsdInt8Ner8),
        other => Err(CoreError::invalid_arg(match locale {
            crate::i18n::AppLocale::ZhCn => format!("不支持的输出桥编码格式：{other}"),
            crate::i18n::AppLocale::EnUs => {
                format!("Unsupported audio bridge wire format: {other}")
            }
        })),
    }
}

pub fn bridge_wire_format_str(wire: BridgeWireFormat) -> &'static str {
    match wire {
        BridgeWireFormat::Float32Le => "float32-le",
        BridgeWireFormat::DopInt24Le => "dop-int24-le",
        BridgeWireFormat::DsdInt8Lsb1 => "dsd-int8-lsb1",
        BridgeWireFormat::DsdInt8Msb1 => "dsd-int8-msb1",
        BridgeWireFormat::DsdInt8Ner8 => "dsd-int8-ner8",
    }
}

pub fn default_channel_mask(channels: u8) -> u64 {
    match channels {
        1 => 0x0004, // FC
        2 => 0x0003, // FL | FR
        6 => 0x060f, // 5.1 side surround
        8 => 0x063f, // 7.1
        _ => 0x0003,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneQueueEntry {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(default,skip_serializing_if="Option::is_none")]pub cover_ref:Option<String>,
    pub duration: f64,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub bit_depth: Option<u32>,
    #[serde(default)]
    pub codec: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneDspConfig {
    pub dsp_enabled: bool,
    pub direct_mode: bool,
    pub eq_enabled: bool,
    pub eq_preamp_db: f32,
    pub loudnorm_enabled: bool,
    pub crossfeed_enabled: bool,
    pub limiter_enabled: bool,
    #[serde(default)]
    pub processing: Option<tae::AudioProcessingSettings>,
    #[serde(default)]
    pub graph: Option<tae::types::DspGraphConfig>,
    #[serde(default)]
    pub scenes: Vec<tae::DspScene>,
    #[serde(default)]
    pub active_scene_id: Option<String>,
    #[serde(default)]
    pub pinned_scene_id: Option<String>,
}

impl Default for ZoneDspConfig {
    fn default() -> Self {
        Self {
            dsp_enabled: true,
            direct_mode: false,
            eq_enabled: false,
            eq_preamp_db: 0.0,
            loudnorm_enabled: false,
            crossfeed_enabled: false,
            limiter_enabled: true,
            processing: None,
            graph: None,
            scenes: Vec::new(),
            active_scene_id: None,
            pinned_scene_id: None,
        }
    }
}

impl ZoneDspConfig {
    pub fn estimated_delay_ms(&self) -> f64 {
        if self.direct_mode || !self.dsp_enabled {
            return 0.0;
        }
        let mut delay = 0.0;
        if self.eq_enabled {
            delay += 1.4;
        }
        if self.loudnorm_enabled {
            delay += 2.2;
        }
        if self.crossfeed_enabled {
            delay += 0.8;
        }
        if self.limiter_enabled {
            delay += 1.5;
        }
        delay
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneDspPatch {
    pub dsp_enabled: Option<bool>,
    pub direct_mode: Option<bool>,
    pub eq_enabled: Option<bool>,
    pub eq_preamp_db: Option<f32>,
    pub loudnorm_enabled: Option<bool>,
    pub crossfeed_enabled: Option<bool>,
    pub limiter_enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneLiveTelemetry {
    pub clock_offset_ms: Option<f64>,
    pub rtt_ms: Option<f64>,
    pub drift_ppm: Option<f64>,
    pub pi_rate_correction_ppm: f64,
    pub buffer_fill_ms: f64,
    pub dsp_delay_ms: f64,
    pub wire_format: String,
    pub sample_rate_hz: u32,
    pub channels: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ZoneSignalTone {
    Exact,
    Adapted,
    Enhanced,
    Fault,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneSignalNode {
    pub id: String,
    pub stage_id: String,
    pub stage_label: String,
    pub label: String,
    pub value: String,
    pub tone: ZoneSignalTone,
    pub detail: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneSignalPathSnapshot {
    pub zone_id: String,
    pub owner_name: String,
    pub verdict_label: String,
    pub verdict_tone: ZoneSignalTone,
    pub nodes: Vec<ZoneSignalNode>,
    #[serde(flatten,default)] pub facts: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedZoneRecord {
    pub id: String,
    pub name: String,
    #[serde(default = "default_revision_one")]
    pub revision: u64,
    /// Output intent only: NEVER serialize a raw Bridge invitation URI or bearer token to disk
    /// (matches Electron `bridgeSelectionStore.ts`).
    #[serde(default)]
    pub peer_configured: bool,
    /// Optional non-secret `host:port` hint for reconnect context (never contains `?token=...`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_host_hint: Option<String>,
    /// Optional non-secret SHA-256 TLS certificate fingerprint of the paired Bridge peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_fingerprint: Option<String>,
    /// Legacy pre-fix field ignored on deserialize and NEVER serialized back to disk.
    #[serde(default, rename = "peerUri", skip_serializing)]
    legacy_peer_uri: Option<String>,
    #[serde(default)]
    pub peer_name: Option<String>,
    #[serde(default)]
    pub adaptive_supported: bool,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub position_secs: f64,
    #[serde(default = "default_volume")]
    pub volume: f32,
    #[serde(default)]
    pub volume_trim_db: f32,
    #[serde(default)]
    pub queue: Vec<ZoneQueueEntry>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub queue_id:Option<String>,
    #[serde(default)]
    pub queue_index: Option<usize>,
    #[serde(default)]
    pub queue_revision: u64,
    #[serde(default)]
    pub dsp: ZoneDspConfig,
    #[serde(default)]
    pub telemetry: Option<ZoneLiveTelemetry>,
}

fn default_revision_one() -> u64 {
    1
}

fn default_volume() -> f32 {
    0.75
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneSessionsStore {
    pub version: u32,
    #[serde(default,skip_serializing_if="HashMap::is_empty")] pub group_bookmarks:HashMap<String,zone_group_queue::GroupBookmark>,
    pub revision: u64,
    pub selected_zone_id: Option<String>,
    pub selected_group_id: Option<String>,
    #[serde(default)]
    pub local_volume_trim_db: f32,
    pub zones: Vec<PersistedZoneRecord>,
}

impl Default for ZoneSessionsStore {
    fn default() -> Self {
        Self {
            version: 1,
            group_bookmarks:HashMap::new(),
            revision: 1,
            selected_zone_id: Some(LOCAL_ZONE_ID.to_string()),
            selected_group_id: None,
            local_volume_trim_db: 0.0,
            zones: Vec::new(),
        }
    }
}

impl ZoneSessionsStore {
    pub fn load_or_default(path: &Path) -> Self {
        if !path.exists() {
            return Self::default();
        }
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .map(|mut store| {
                // On cold boot, non-local zones start paused and disconnected until reconnected.
                // Also migrate and scrub any legacy pre-fix `peerUri` bearer secret immediately.
                for z in &mut store.zones {
                    z.playing = false;
                    if z.legacy_peer_uri.take().is_some() {
                        z.peer_configured = true;
                    }
                }
                if store.selected_zone_id.is_none() && store.selected_group_id.is_none() {
                    store.selected_zone_id = Some(LOCAL_ZONE_ID.to_string());
                }
                store
            })
            .unwrap_or_default()
    }

    pub fn save_atomic(&self, path: &Path) -> CoreResult<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneSessionSnapshot {
    pub id: String,
    pub name: String,
    pub is_local: bool,
    pub revision: u64,
    pub connected: bool,
    pub adaptive_supported: bool,
    pub playing: bool,
    #[serde(default)] pub transport_error:Option<String>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume: f32,
    pub volume_trim_db: f32,
    pub group_id: Option<String>,
    pub peer_name: Option<String>,
    pub peer_uri_configured: bool,
    pub track_title: Option<String>,
    #[serde(default)]pub cover_ref:Option<String>,
    pub track_artist: Option<String>,
    pub track_album: Option<String>,
    pub queue_total: usize,
    pub queue_index: Option<usize>,
    pub queue_revision: u64,
    pub queue_items: Vec<ZoneQueueEntry>,
    #[serde(serialize_with="zone_dsp::serialize_public")]
    pub dsp: ZoneDspConfig,
    pub telemetry: Option<ZoneLiveTelemetry>,
    pub signal_path: ZoneSignalPathSnapshot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZonesRegistrySnapshot {
    pub revision: u64,
    pub limit: usize,
    pub selected_zone_id: Option<String>,
    pub selected_group_id: Option<String>,
    pub zones: Vec<ZoneSessionSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneCreateOutcome {
    pub zone_id: String,
    pub connect_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZoneTransportCommand {
    PlayPause,
    Play,
    Pause,
    Stop,
    Previous,
    Next,
    SetVolume(f32),
    Seek(f64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneHandoffRequest {
    pub source_zone_id: String,
    pub target_zone_id: String,
    pub replace_existing: bool,
    pub resume_playback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum GroupAutoMixMode {
    #[default]
    Off,
    Natural,
    Dj,
}

impl GroupAutoMixMode {
    pub fn parse_wire(raw: &str) -> CoreResult<Self> {
        Self::parse_wire_for(raw, crate::i18n::AppLocale::ZhCn)
    }

    pub fn parse_wire_for(raw: &str, locale: crate::i18n::AppLocale) -> CoreResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "disabled" => Ok(Self::Off),
            "natural" | "smart" | "smarttransition" => Ok(Self::Natural),
            "dj" | "aidj" => Ok(Self::Dj),
            other => Err(CoreError::invalid_arg(match locale {
                crate::i18n::AppLocale::ZhCn => format!("不支持的同步组 AutoMix 模式：{other}"),
                crate::i18n::AppLocale::EnUs => {
                    format!("Unsupported sync group AutoMix mode: {other}")
                }
            })),
        }
    }

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Natural => "natural",
            Self::Dj => "dj",
        }
    }

    pub const fn to_tae(self) -> AutoMixMode {
        match self {
            Self::Off => AutoMixMode::Off,
            Self::Natural => AutoMixMode::SmartTransition,
            Self::Dj => AutoMixMode::AiDJ,
        }
    }

    pub const fn from_tae(mode: Option<AutoMixMode>) -> Self {
        match mode {
            Some(AutoMixMode::SmartTransition) => Self::Natural,
            Some(AutoMixMode::AiDJ) => Self::Dj,
            _ => Self::Off,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupCreateMember {
    pub zone_id: String,
    pub downstream_delay_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupCreateRequest {
    pub name: String,
    pub members: Vec<SyncGroupCreateMember>,
    pub source_zone_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupMemberSnapshot {
    pub zone_id: String,
    pub name: String,
    pub output_label: String,
    pub connected: bool,
    pub adaptive_supported: bool,
    pub volume_trim_db: f32,
    pub downstream_delay_ms: f64,
    pub dsp_delay_ms: Option<f64>,
    pub start_at_core_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupSessionSnapshot {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub phase: SyncGroupPhase,
    pub mix_state:String, pub mix_reason:String,
    #[serde(default)]
    pub mix_strategy: String,
    #[serde(default)]
    pub mix_duration_seconds: f64,
    #[serde(default)]
    pub mix_stem_enhanced: bool,
    pub skew_ms: Option<f64>,
    pub observation_range_ms: Option<f64>,
    pub tolerance_ms: f64,
    pub playing: bool,
    pub position_secs:f64,
    pub volume: f32,
    pub current_track:Option<ZoneQueueEntry>,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    pub automix_mode: GroupAutoMixMode,
    pub automix_available: bool,
    pub queue_total: usize,
    pub queue_index: Option<usize>,
    pub queue_id:Option<String>,
    pub queue_items: Vec<ZoneQueueEntry>,
    pub members: Vec<SyncGroupMemberSnapshot>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct SyncGroupRuntimeMeta {
    pub run_id:u64,
    pub revision: u64,
    pub phase: SyncGroupPhase,
    pub mix_state:String, pub mix_reason:String,
    pub mix_strategy: String,
    pub mix_duration_seconds: f64,
    pub mix_stem_enhanced: bool,
    pub skew_ms: Option<f64>,
    pub observation_range_ms: Option<f64>,
    pub playing: bool,
    pub position_secs:f64,
    pub volume: f32,
    pub queue: Arc<Vec<ZoneQueueEntry>>,
    pub queue_index: Option<usize>,
    pub queue_id:Option<String>,
    pub member_dsp_delays: HashMap<String, f64>,
    pub member_start_at_core_ms: HashMap<String, f64>,
    pub error: Option<String>,
}

impl Default for SyncGroupRuntimeMeta {
    fn default() -> Self {
        Self {
            run_id:0,
            revision: 1,
            phase: SyncGroupPhase::Paused,
            mix_state:"off".into(),mix_reason:String::new(),
            mix_strategy: String::new(),
            mix_duration_seconds: 0.0,
            mix_stem_enhanced: false,
            skew_ms: None,
            observation_range_ms: None,
            playing: false,
            position_secs:0.,
            volume: 0.75,
            queue: Arc::default(),
            queue_index: None,
            queue_id:None,
            member_dsp_delays: HashMap::new(),
            member_start_at_core_ms: HashMap::new(),
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeHostSnapshot {
    pub supported: bool,
    pub hosting: bool,
    pub receiving: bool,
    pub wire_format: String,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub invitation_uri: Option<String>,
    pub main_output_id: String,
    pub main_output_connected: bool,
    pub paired_peer_name: Option<String>,
    pub error: Option<String>,
}

/// Real TLS receiver sink backing the extended Audio Bridge Host (`float32-le`, `dop-int24-le`, `dsd-*`, 1/2/6/8 ch).
pub(crate) struct ActiveBridgeHostServer {
    pub server: BridgeReceiverServer,
    pub sink: Arc<dyn BridgeReceiverSink>,
    pub invitation_uri: String,
}

pub(crate) struct ExtendedBridgeHost {
    pub wire_format: BridgeWireFormat,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub active: Option<ActiveBridgeHostServer>,
    pub main_output_bridge: bool,
    pub paired_peer_uri: Option<BridgeUri>,
    pub paired_peer_name: Option<String>,
    pub main_sender: Option<Arc<BridgeSender>>,
    pub error: Option<String>,
}

impl Default for ExtendedBridgeHost {
    fn default() -> Self {
        Self {
            wire_format: BridgeWireFormat::Float32Le,
            sample_rate_hz: 48_000,
            channels: 2,
            active: None,
            main_output_bridge: false,
            paired_peer_uri: None,
            paired_peer_name: None,
            main_sender: None,
            error: None,
        }
    }
}

impl ExtendedBridgeHost {
    pub(crate) async fn shutdown(&mut self) {
        if let Some(mut active) = self.active.take() {
            active.server.shutdown().await;
            active.sink.flush();
        }
        if let Some(sender) = self.main_sender.take() {
            sender.close_session().await;
        }
    }
}

#[path="zone_group_queue.rs"] pub(crate) mod zone_group_queue;
#[path="zone_deck.rs"] pub(crate) mod zone_deck;
#[path="zone_dsp.rs"] pub(crate) mod zone_dsp;
#[path="zone_signal_facts.rs"] mod zone_signal_facts;
#[path="zone_collective_mix.rs"] mod zone_collective_mix;
#[path="zone_transitions.rs"] pub(crate) mod zone_transitions;
#[path="zone_sync_member.rs"] mod zone_sync_member;
use zone_sync_member::ZoneSyncMemberOutput;

fn receiver_telemetry(f:&BridgeReceiverFacts,ping:Option<(f64,f64)>,_dsp:&ZoneDspConfig)->ZoneLiveTelemetry{
 let frames_to_ms=|frames:u64|if f.sample_rate==0{0.}else{frames as f64 *1000./f64::from(f.sample_rate)};
 ZoneLiveTelemetry{clock_offset_ms:ping.map(|p|p.1),rtt_ms:ping.map(|p|p.0),drift_ppm:None,pi_rate_correction_ppm:f.adaptive.as_ref().map_or(0.,|a|a.effective_ppm),buffer_fill_ms:frames_to_ms(f.buffered_frames),dsp_delay_ms:f.adaptive.as_ref().map_or(0.,|a|frames_to_ms(a.resampler_delay_frames as u64)),wire_format:bridge_wire_format_str(f.wire_format).into(),sample_rate_hz:f.sample_rate,channels:f.channels as u8}
}

fn schedule_group_advance(weak:std::sync::Weak<TwilightRuntime>,group:String,run:u64){
    let job:std::pin::Pin<Box<dyn std::future::Future<Output=()>+Send>>=Box::pin(async move{
        if let Some(rt)=weak.upgrade(){let _=rt.group_transport_if(&group,ZoneTransportCommand::Next,Some(run)).await;}
    });tokio::spawn(job);
}
fn supervise_group(weak:std::sync::Weak<TwilightRuntime>,group:String,run:u64){
    tokio::spawn(async move{
        loop{
            tokio::time::sleep(Duration::from_millis(100)).await;
            let Some(runtime)=weak.upgrade()else{break};let zones=&runtime.zones;
            let _lane=zones.group_lane.lock().await;
            let mut engines=zones.sync_group_engines.lock().await;
            if !zones.sync_group_runtime.read().get(&group).is_some_and(|m|m.run_id==run && m.playing){break}
            let Some(engine)=engines.get_mut(&group)else{break};
            let result=engine.drive(&runtime).await;
            let (mix_state,mix_reason)=engine.mix_status();
            let (mix_strategy,mix_duration_seconds,mix_stem_enhanced)=engine.mix_telemetry();
            let mut states=zones.sync_group_runtime.write();let Some(m)=states.get_mut(&group)else{break};
            if m.run_id!=run{break}
            m.mix_state=mix_state;m.mix_reason=mix_reason;
            m.mix_strategy=mix_strategy;m.mix_duration_seconds=mix_duration_seconds;m.mix_stem_enhanced=mix_stem_enhanced;
            match result{Ok((s,promoted))=>{if let Some(i)=promoted{m.queue_index=Some(i);}m.phase=s.phase;if let Some(pos)=s.source_position{m.position_secs=pos;}m.playing=matches!(s.phase,SyncGroupPhase::Playing|SyncGroupPhase::Rebuffering);m.skew_ms=s.estimated_skew_ms;m.observation_range_ms=s.observation_range_ms;m.error=s.error;},
                Err(err)=>{m.phase=SyncGroupPhase::Failed;m.playing=false;m.error=Some(err.to_string());m.skew_ms=None;m.observation_range_ms=None;}}
            m.revision+=1;if !m.playing{if m.phase==SyncGroupPhase::Completed{
                if let Some(t)=m.queue.get(m.queue_index.unwrap_or(0)){m.position_secs=t.duration;}
                if m.queue_index.unwrap_or(0)+1<m.queue.len(){schedule_group_advance(weak.clone(),group.clone(),run);}
            }break}
        }
    });
}

pub fn discover_lan_ipv4_addresses() -> Vec<Ipv4Addr> {
    let mut addrs = Vec::new();
    for probe in ["192.0.2.1:9", "10.255.255.1:9", "192.168.0.1:9", "172.16.0.1:9"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
            && sock.connect(probe).is_ok()
            && let Ok(local) = sock.local_addr()
            && let IpAddr::V4(v4) = local.ip()
            && !v4.is_unspecified()
            && !v4.is_loopback()
            && twilight_bridge::is_private_or_local_ip(IpAddr::V4(v4))
            && !addrs.contains(&v4)
        {
            addrs.push(v4);
        }
    }
    addrs
}

fn validate_zone_name_core(
    name: &str,
    taken: &[String],
    locale: crate::i18n::AppLocale,
) -> CoreResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "请输入声区名称",
            "Please enter a zone name",
        )));
    }
    if trimmed.chars().count() > ZONE_NAME_MAX_LENGTH {
        return Err(CoreError::invalid_arg(match locale {
            crate::i18n::AppLocale::ZhCn => format!("声区名称最多 {ZONE_NAME_MAX_LENGTH} 个字符"),
            crate::i18n::AppLocale::EnUs => {
                format!("Zone name can be at most {ZONE_NAME_MAX_LENGTH} characters")
            }
        }));
    }
    if trimmed.contains('\0') {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "声区名称包含无效字符",
            "Zone name contains invalid characters",
        )));
    }
    if taken.iter().any(|existing| existing.trim() == trimmed) {
        return Err(CoreError::Conflict(
            crate::i18n::pick(
                locale,
                "已有同名声区，换一个名字以便区分",
                "A zone with this name already exists; choose a different name",
            )
            .into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn read_local_dsp_config(settings: &crate::settings::AppSettings) -> ZoneDspConfig {
    let p = &settings.audio_processing;
    ZoneDspConfig {
        dsp_enabled: p.dsp_enabled,
        direct_mode: p.direct_mode,
        eq_enabled: p.eq_enabled,
        eq_preamp_db: p.eq_preamp as f32,
        loudnorm_enabled: p.volume_normalization != ReplayGainMode::Off,
        crossfeed_enabled: p.crossfeed_enabled,
        limiter_enabled: p.true_peak_limiter_enabled,
        processing: Some(p.clone()),
        graph: settings.dsp_rack_graph.clone(),
        scenes: settings.dsp_scenes.clone(),
        active_scene_id: settings.dsp_pinned_scene_id.clone(),
        pinned_scene_id: settings.dsp_pinned_scene_id.clone(),
    }
}


impl TwilightRuntime {
    /// Returns the full multi-zone registry (local + up to 3 additional bridge zones, cap 4).
    pub async fn list_zones(&self)->ZonesRegistrySnapshot{self.list_zones_window(usize::MAX,false).await}
    pub async fn list_zones_for_wall(&self)->ZonesRegistrySnapshot{self.list_zones_window(6,true).await}
    async fn list_zones_window(&self,limit:usize,from_current:bool) -> ZonesRegistrySnapshot {
        let groups = self.zones.list_sync_groups();
        let group_of = |zone_id: &str| -> Option<String> {
            groups
                .iter()
                .find(|g| g.members.iter().any(|m| m.zone_id == zone_id))
                .map(|g| g.id.clone())
        };

        let mut signal_engines:HashMap<String,Arc<tae::Engine>>=self.zones.independent_decks.lock().iter().map(|(id,d)|(id.clone(),d.signal_engine())).collect();
        if let Some(n)=self.app.playback().native(){signal_engines.insert(LOCAL_ZONE_ID.into(),n.engine.clone());}
        { let groups=self.zones.sync_group_engines.lock().await;for run in groups.values(){signal_engines.extend(run.signal_engines());} }
        // Native status uses synchronous FFI and can wait on the audio host.
        // Read it outside the TLS/GPUI async poll stack, just like playback snapshots.
        let signal_native:HashMap<_,_>=tokio::task::spawn_blocking(move || {
            signal_engines.into_iter().filter_map(|(id,e)|zone_signal_facts::Native::read(&e).map(|n|(id,n))).collect()
        }).await.unwrap_or_default();
        let pb = self.app.playback().snapshot();
        let settings = self.app.settings().snapshot();
        let local_dsp = read_local_dsp_config(&settings);
        let active_zone = self.zones.active_zone();
        let host_guard = self.zones.bridge_host.lock().await;
        let main_bridge_connected = host_guard.main_output_bridge
            && host_guard
                .main_sender
                .as_ref()
                .is_some_and(|s|s.is_connected());
        let main_peer_name = if host_guard.main_output_bridge {
            host_guard.paired_peer_name.clone()
        } else {
            None
        };
        let main_bridge_facts = host_guard.main_output_bridge.then(||host_guard.main_sender.as_ref().map(|s|s.facts())).flatten();
        drop(host_guard);
        let senders=self.zones.zone_senders.lock().await;let store=self.zones.zone_sessions.read();


        let local_queue_items:Vec<_>=pb.window.as_ref().and_then(|w|read_queue_page(self.app.db(),&w.queue.id,0,50).ok())
            .map(|p|p.items.into_iter().map(zone_group_queue::restore_entry).collect()).unwrap_or_default();

        let (local_queue_total, local_queue_index, local_queue_revision) = pb
            .window
            .as_ref()
            .map(|w| {
                (
                    w.queue.total.max(0) as usize,
                    (w.queue.index >= 0).then_some(w.queue.index as usize),
                    w.queue.revision.max(0) as u64,
                )
            })
            .unwrap_or((0, None, 0));

        let outside=pb.window.as_ref().and_then(|w|local_queue_index.filter(|i|*i>=local_queue_items.len()).and_then(|i|read_queue_page(self.app.db(),&w.queue.id,i,1).ok()).and_then(|page|page.items.into_iter().next()).map(zone_group_queue::restore_entry));
        let local_current = outside.as_ref().or_else(||local_queue_index
            .and_then(|idx| local_queue_items.get(idx))
            .or_else(|| local_queue_items.first()));
        let local_playing = pb.clock.state == PlaybackTransportState::Playing;
        let local_connected = if main_peer_name.is_some() {
            main_bridge_connected
        } else {
            true
        };
        let main_bridge_adaptive = main_bridge_connected
            && main_bridge_facts.as_ref().is_some_and(|facts| {
                facts.adaptive_supported
            });
        let local_telemetry=main_bridge_facts.as_ref().filter(|_|main_bridge_connected).map(|f|receiver_telemetry(f,None,&local_dsp));
        let cast_label = match &active_zone {
            ActiveAudioZone::Dlna { device } => Some(format!("DLNA · {}", device.friendly_name)),
            ActiveAudioZone::Chromecast { name, .. } => Some(format!("Chromecast · {name}")),
            _ => None,
        };
        let locale = self.app.resolved_locale();
        let local_zone_name = crate::i18n::pick(locale, "此电脑主会话", "This Computer Main Session");
        let local_group_id = group_of(LOCAL_ZONE_ID);
        let local_signal = zone_signal_facts::project(LOCAL_ZONE_ID,local_zone_name,main_bridge_facts.is_some(),local_connected,signal_native.get(LOCAL_ZONE_ID),main_bridge_facts.as_ref(),main_peer_name.as_deref(),local_current,locale);

        let mut zones = Vec::with_capacity(1 + store.zones.len());
        zones.push(ZoneSessionSnapshot {
            id: LOCAL_ZONE_ID.to_string(),
            name: local_zone_name.to_string(),
            is_local: true,
            revision: store.revision,
            connected: local_connected,
            adaptive_supported: main_bridge_adaptive,
            playing: local_playing,
            transport_error:None,
            position_secs: pb.clock.position,
            duration_secs: pb.clock.duration,
            volume: pb.volume as f32,
            volume_trim_db: store.local_volume_trim_db,
            group_id: local_group_id,
            peer_name: main_peer_name.or(cast_label),
            peer_uri_configured: main_bridge_connected,
            cover_ref:local_current.and_then(|c|c.cover_ref.clone()),
            track_title: local_current.map(|c| c.title.clone()),
            track_artist: local_current.map(|c| c.artist.clone()),
            track_album: local_current.map(|c| c.album.clone()),
            queue_total: local_queue_total,
            queue_index: local_queue_index,
            queue_revision: local_queue_revision,
            queue_items: if from_current { pb.window.as_ref().and_then(|w|read_queue_page(self.app.db(),&w.queue.id,local_queue_index.unwrap_or(0),limit).ok()).map(|p|p.items.into_iter().map(zone_group_queue::restore_entry).collect()).unwrap_or_default() } else { local_queue_items },
            dsp: local_dsp,
            telemetry: local_telemetry,
            signal_path: local_signal,
        });


        for rec in &store.zones {
            let live_sender = senders.get(&rec.id);
            let connected = live_sender.is_some_and(|s|s.is_connected());
            let measured=live_sender.filter(|s|s.is_connected()).map(|s|receiver_telemetry(&s.facts(),rec.telemetry.as_ref().and_then(|t|t.rtt_ms.zip(t.clock_offset_ms)),&rec.dsp));
            let deck=self.zones.independent_decks.lock().get(&rec.id).map(|d|d.snapshot());
            let current_index=deck.as_ref().map(|s|s.index).or(rec.queue_index);
            let playing=connected && deck.as_ref().is_some_and(|s|s.playing);
            let current=current_index.and_then(|idx|rec.queue.get(idx)).or_else(||rec.queue.first());
            let duration_secs = current.map_or(0.0, |c| c.duration);
            let gid = group_of(&rec.id);
            let signal_path = zone_signal_facts::project(&rec.id,&rec.name,true,connected,signal_native.get(&rec.id),live_sender.map(|s|s.facts()).as_ref(),rec.peer_name.as_deref(),current,locale);
            zones.push(ZoneSessionSnapshot {
                id: rec.id.clone(),
                name: rec.name.clone(),
                is_local: false,
                revision: rec.revision,
                connected,
                adaptive_supported: connected && live_sender.is_some_and(|s|s.facts().adaptive_supported),
                playing,
                transport_error:deck.as_ref().and_then(|p|p.error.clone()),
                position_secs: deck.as_ref().map_or(rec.position_secs,|p|p.position),
                duration_secs,
                volume: rec.volume,
                volume_trim_db: rec.volume_trim_db,
                group_id: gid,
                peer_name: rec.peer_name.clone(),
                peer_uri_configured: rec.peer_configured || connected,
                cover_ref:current.and_then(|c|c.cover_ref.clone()),
                track_title: current.map(|c| c.title.clone()),
                track_artist: current.map(|c| c.artist.clone()),
                track_album: current.map(|c| c.album.clone()),
                queue_total: rec.queue.len(),
                queue_index: current_index,
                queue_revision: rec.queue_revision,
                queue_items: rec.queue.iter().skip(if from_current {current_index.unwrap_or(0)} else {0}).take(limit).cloned().collect(),
                dsp: rec.dsp.clone(),
                telemetry: measured,
                signal_path,
            });
        }
        drop(senders);

        ZonesRegistrySnapshot {
            revision: store.revision,
            limit: MAX_CORE_ZONES,
            selected_zone_id: store.selected_zone_id.clone(),
            selected_group_id: store.selected_group_id.clone(),
            zones,
        }
    }

    /// Creates a new Bridge zone (up to `MAX_CORE_ZONES = 4`), optionally connecting an Audio Bridge invitation URI.
    /// If connecting fails after creation, the zone remains created and `connect_error` is returned so the UI
    /// falls back cleanly to `ZoneConnectDialog` (matching Electron `ZonesPage.vue`).
    pub async fn create_zone(
        &self,
        name: &str,
        peer_uri: Option<&str>,
    ) -> CoreResult<ZoneCreateOutcome> {
        self.create_zone_checked(name,peer_uri,None).await
    }
    pub(crate) async fn create_zone_checked(&self,name:&str,peer_uri:Option<&str>,expected:Option<u64>)->CoreResult<ZoneCreateOutcome>{
        let locale = self.app.resolved_locale();
        let zone_id = {
            let _lane=self.zones.independent_lane.lock().await;
            let mut durable=self.zones.zone_sessions.write();let mut store=durable.clone();
            if expected.is_some_and(|r|r!=store.revision){return Err(CoreError::Conflict("声区列表已变化".into()))}
            let total_count = 1 + store.zones.len();
            if total_count >= MAX_CORE_ZONES {
                return Err(CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("已达到 {MAX_CORE_ZONES} 个声区的上限，请先移除一个声区")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Reached the limit of {MAX_CORE_ZONES} zones; remove one first")
                    }
                }));
            }
            let mut taken: Vec<String> = vec![crate::i18n::pick(
                locale,
                "此电脑主会话",
                "This Computer Main Session",
            )
            .to_string()];
            taken.extend(store.zones.iter().map(|z| z.name.clone()));
            let valid_name = validate_zone_name_core(name, &taken, locale)?;
            let id = format!("zone-{}", uuid::Uuid::new_v4());
            store.zones.push(PersistedZoneRecord {
                id: id.clone(),
                name: valid_name,
                revision: 1,
                peer_configured: false,
                peer_host_hint: None,
                peer_fingerprint: None,
                legacy_peer_uri: None,
                peer_name: None,
                adaptive_supported: false,
                playing: false,
                position_secs: 0.0,
                volume: 0.75,
                volume_trim_db: 0.0,
                queue: Vec::new(),
                queue_id:None,
                queue_index: None,
                queue_revision: 1,
                dsp: ZoneDspConfig::default(),
                telemetry: None,
            });
            store.revision = store.revision.saturating_add(1);
            store.selected_zone_id = Some(id.clone());
            store.selected_group_id = None;
            store.save_atomic(&self.zones.zones_store_path)?;
            *durable=store;
            id
        };

        let connect_error = if let Some(raw_uri) = peer_uri.map(str::trim).filter(|s| !s.is_empty())
        {
            match self.connect_zone(&zone_id, raw_uri).await {
                Ok(_) => None,
                Err(err) => Some(err.to_string()),
            }
        } else {
            None
        };

        self.broadcast_core_state().await;
        Ok(ZoneCreateOutcome {
            zone_id,
            connect_error,
        })
    }

    /// Connects a non-local zone to an encrypted `twilight-bridge://` output bridge peer.
    pub async fn connect_zone(
        &self,
        zone_id: &str,
        peer_uri_str: &str,
    ) -> CoreResult<ZoneSessionSnapshot> {
        let locale = self.app.resolved_locale();
        if zone_id == LOCAL_ZONE_ID {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "本机声区的输出在「本机输出与输出桥」中设置",
                "Local zone output is configured in \"Local Output & Audio Bridge\"",
            )));
        }
        {
            let store = self.zones.zone_sessions.read();
            if !store.zones.iter().any(|z| z.id == zone_id) {
                return Err(CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                }));
            }
        }
        let uri = BridgeUri::parse(peer_uri_str.trim())
            .map_err(|_| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "输出桥邀请无效，请复制完整邀请",
                    "Invalid Audio Bridge invitation; copy the full invitation",
                ))
            })?;
        let sender = BridgeSender::connect(&uri, "Twilight Echo")
            .await
            .map_err(|e| {
                CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("输出桥连接失败：{e}"),
                    crate::i18n::AppLocale::EnUs => format!("Failed to connect Audio Bridge: {e}"),
                })
            })?;
        let facts = sender.facts();
        let ping_sample = sender.ping_clock().await.ok();
        let ping=ping_sample.map(|s|((s.core_recv_ms-s.core_send_ms-(s.receiver_send_ms-s.receiver_recv_ms)).max(0.),((s.receiver_recv_ms-s.core_send_ms)+(s.receiver_send_ms-s.core_recv_ms))*0.5));
        let peer_name = if facts.device_name.is_empty() {
            sender.peer_name().to_string()
        } else {
            format!("{} · {}", sender.peer_name(), facts.device_name)
        };
        let adaptive_supported = facts.adaptive_supported;
        let sender=Arc::new(sender);
        let _group_lane=self.zones.group_lane.lock().await;
        let _lane=self.zones.independent_lane.lock().await;
        self.stop_independent(zone_id).await?;
        self.app.playback().register_external_provider_queue(&format!("zone:{zone_id}"),None);
        let previous={
            let mut senders=self.zones.zone_senders.lock().await;
            let mut current=self.zones.zone_sessions.write();let mut store=current.clone();
            let rec=store.zones.iter_mut().find(|v|v.id==zone_id).ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "声区已在连接时移除", "Zone was removed while connecting").into()))?;
                let host_hint = if uri.host.contains(':') {
                    format!("[{}]:{}", uri.host, uri.port)
                } else {
                    format!("{}:{}", uri.host, uri.port)
                };
                rec.peer_configured = true;
                rec.peer_host_hint = Some(host_hint);
                rec.peer_fingerprint = Some(uri.fingerprint.clone());
                rec.legacy_peer_uri = None;
                rec.peer_name = Some(peer_name);
                rec.adaptive_supported = adaptive_supported;
                rec.playing = false;
                rec.revision = rec.revision.saturating_add(1);
                rec.telemetry=Some(receiver_telemetry(&facts,ping,&rec.dsp));

            store.revision=store.revision.saturating_add(1);store.save_atomic(&self.zones.zones_store_path)?;*current=store;
            senders.insert(zone_id.to_owned(),sender)
        };
        // Replacement is already authenticated and durable. Revoke the old lane and
        // require actual timed-cancel acknowledgements before a failed group is reusable.
        if let Some(group)=self.zones.list_sync_groups().into_iter().find(|g|g.members.iter().any(|m|m.zone_id==zone_id)){
            let mut engines=self.zones.sync_group_engines.lock().await;
            if let Some(engine)=engines.get_mut(&group.id){
                let old_result=engine.pause().await;
                let mut pending=Vec::new();
                if old_result.is_err() && let Some(old)=previous.as_ref().filter(|s|s.is_connected())
                    && let Err(e)=old.cancel_timed().await {pending.push(e.to_string());}
                for member in &group.members{
                    let live=if member.zone_id==LOCAL_ZONE_ID{self.zones.bridge_host.lock().await.main_sender.clone()}else{self.zones.zone_senders.lock().await.get(&member.zone_id).cloned()};
                    if let Some(live)=live.filter(|p|p.is_connected()){
                        if let Err(e)=live.cancel_timed().await{pending.push(format!("{}: {e}",member.zone_id));}
                    }else{
                        pending.push(match locale {
                            crate::i18n::AppLocale::ZhCn => format!("{} 未连接", member.zone_id),
                            crate::i18n::AppLocale::EnUs => format!("{} disconnected", member.zone_id),
                        });
                    }
                }
                if pending.is_empty(){engines.remove(&group.id);}
                let mut groups=self.zones.sync_group_runtime.write();if let Some(meta)=groups.get_mut(&group.id){
                    meta.playing=false;meta.run_id=meta.run_id.wrapping_add(1);meta.revision+=1;meta.skew_ms=None;meta.observation_range_ms=None;
                    if pending.is_empty(){meta.phase=SyncGroupPhase::Paused;meta.error=None;}else{
                        meta.phase=SyncGroupPhase::Failed;
                        meta.error=Some(match locale {
                            crate::i18n::AppLocale::ZhCn => format!("并非所有成员都已确认停止：{}", pending.join("；")),
                            crate::i18n::AppLocale::EnUs => format!("Not all members confirmed stop: {}", pending.join("; ")),
                        });
                    }
                }
            }
        }
        if let Some(old)=previous{old.close_session().await;}

        self.broadcast_core_state().await;
        self.list_zones()
            .await
            .zones
            .into_iter()
            .find(|z| z.id == zone_id)
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                })
            })
    }

    /// Removes a non-local, ungrouped zone and closes its BridgeSender cleanly.
    pub async fn remove_zone(&self, zone_id: &str) -> CoreResult<()> {
        let locale = self.app.resolved_locale();
        if zone_id == LOCAL_ZONE_ID {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "本机声区不能移除",
                "Local zone cannot be removed",
            )));
        }
        let _lane=self.zones.independent_lane.lock().await;
        let in_group = self
            .zones
            .list_sync_groups()
            .iter()
            .any(|g| g.members.iter().any(|m| m.zone_id == zone_id));
        if in_group {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "该声区在同步组中，请先解除编组",
                    "Zone is in a sync group; ungroup it first",
                )
                .into(),
            ));
        }
        self.stop_independent(zone_id).await?;
        if let Some(sender) = self.zones.zone_senders.lock().await.remove(zone_id) {
            sender.close_session().await;
        }
        {
            let mut store = self.zones.zone_sessions.write();
            let before = store.zones.len();
            store.zones.retain(|z| z.id != zone_id);
            if store.zones.len() == before {
                return Err(CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                }));
            }
            if store.selected_zone_id.as_deref() == Some(zone_id) {
                store.selected_zone_id = Some(LOCAL_ZONE_ID.to_string());
            }
            store.revision = store.revision.saturating_add(1);
            store.save_atomic(&self.zones.zones_store_path)?;
        }
        self.app.playback().register_external_provider_queue(&format!("zone:{zone_id}"),None);
        twilight_db::queue::set_queue_references(self.app.db(),&format!("gpui:remote-zone:{zone_id}"),&[])?;
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Selects a zone in the Zones workspace.
    pub async fn select_zone(&self, zone_id: &str) -> CoreResult<()> {
        let locale = self.app.resolved_locale();
        {
            let mut store = self.zones.zone_sessions.write();
            let exists = zone_id == LOCAL_ZONE_ID || store.zones.iter().any(|z| z.id == zone_id);
            if !exists {
                return Err(CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                }));
            }
            store.selected_zone_id = Some(zone_id.to_string());
            store.selected_group_id = None;
            store.save_atomic(&self.zones.zones_store_path)?;
        }
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Selects a sync group in the Zones workspace.
    pub async fn select_sync_group(&self, group_id: &str) -> CoreResult<()> {
        let locale = self.app.resolved_locale();
        let exists = self
            .zones
            .list_sync_groups()
            .iter()
            .any(|g| g.id == group_id);
        if !exists {
            return Err(CoreError::NotFound(match locale {
                crate::i18n::AppLocale::ZhCn => format!("同步组 `{group_id}` 不存在"),
                crate::i18n::AppLocale::EnUs => format!("Sync group `{group_id}` does not exist"),
            }));
        }
        {
            let mut store = self.zones.zone_sessions.write();
            store.selected_group_id = Some(group_id.to_string());
            store.save_atomic(&self.zones.zones_store_path)?;
        }
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Executes transport commands (Play/Pause/PlayPause/Prev/Next/Volume/Seek) on any zone.
    pub async fn zone_transport(&self, zone_id: &str, cmd: ZoneTransportCommand) -> CoreResult<()> {
        self.zone_transport_checked(zone_id,cmd,None).await
    }
    pub(crate) async fn zone_transport_checked(&self, zone_id:&str,cmd:ZoneTransportCommand,expected:Option<u64>)->CoreResult<()> {
        let locale = self.app.resolved_locale();
        let lane=self.zones.independent_lane.lock().await;
        if let Some(g)=self.zones.list_sync_groups().into_iter().find(|g|g.members.iter().any(|m|m.zone_id==zone_id)){
            if matches!(cmd,ZoneTransportCommand::Pause|ZoneTransportCommand::Stop){drop(lane);return self.group_transport(&g.id,cmd).await;}
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "声区已加入同步组，请使用组控制",
                    "Zone is in a sync group; use group controls",
                )
                .into(),
            ));
        }
        if zone_id == LOCAL_ZONE_ID {
            if expected.is_some_and(|r|r!=self.zones.zone_sessions.read().revision){return Err(CoreError::Conflict("声区状态已变化".into()))}
            let p = self.app.playback();
            match cmd {
                ZoneTransportCommand::PlayPause => {
                    if p.snapshot().clock.state == PlaybackTransportState::Playing {
                        p.pause()?;
                    } else {
                        p.play()?;
                    }
                }
                ZoneTransportCommand::Play => {
                    p.play()?;
                }
                ZoneTransportCommand::Pause => {
                    p.pause()?;
                }
                ZoneTransportCommand::Stop => { p.stop()?; }
                ZoneTransportCommand::Previous => {
                    p.previous(true)?;
                }
                ZoneTransportCommand::Next => {
                    p.next(true)?;
                }
                ZoneTransportCommand::SetVolume(vol) => {
                    let applied = p.set_volume(f64::from(vol.clamp(0.0, 1.0)))?;
                    if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                        let _ = self.zones.dlna.set_volume(device, applied).await;
                    } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                        let _ = cast.set_volume(applied).await;
                    }
                }
                ZoneTransportCommand::Seek(sec) => {
                    p.seek(sec.max(0.0))?;
                }
            }
            {let mut guard=self.zones.zone_sessions.write();let mut next=guard.clone();next.revision+=1;next.save_atomic(&self.zones.zones_store_path)?;*guard=next;}
        self.refresh_remote_snapshot().await;
            return Ok(());
        }

        self.independent_transport_reserved(zone_id,cmd,expected).await?;
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Loads matching tracks from local SQLite library into a zone's queue (stays paused to keep audio silent until user plays).
    pub async fn zone_load_queue_from_query(&self, zone_id: &str, query: &str) -> CoreResult<usize> {
        let locale = self.app.resolved_locale();
        let entries=zone_group_queue::library_matches_for(self.app.db(),query,locale)?;
        let _lane=self.zones.independent_lane.lock().await;
        if self.zones.list_sync_groups().iter().any(|g|g.members.iter().any(|m|m.zone_id==zone_id)){
            return Err(CoreError::Conflict(crate::i18n::pick(locale,"声区已加入同步组，请使用组队列","Zone is in a sync group; use group queue").into()));
        }
        if zone_id == LOCAL_ZONE_ID {
            let items:Vec<_>=entries.iter().map(|tr|QueueInsertItem{track_id:tr.track_id.clone(),snapshot_json:None}).collect();
            let count = items.len();
            let mode = self.app.playback().snapshot().play_mode;
            self.app
                .playback()
                .load_tracks(&items, 0, mode, "zones", false)?;
            self.refresh_remote_snapshot().await;
            return Ok(count);
        }

        self.stop_independent(zone_id).await?;
        let count = entries.len();
        {
            let mut guard=self.zones.zone_sessions.write();let mut store=guard.clone();
            let rec = store
                .zones
                .iter_mut()
                .find(|z| z.id == zone_id)
                .ok_or_else(|| {
                    CoreError::NotFound(match locale {
                        crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                        crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                    })
                })?;
            rec.playing = false;
            rec.queue = entries;
            rec.queue_id=None;
            rec.queue_index = Some(0);
            rec.position_secs = 0.0;
            rec.queue_revision = rec.queue_revision.saturating_add(1);
            rec.revision = rec.revision.saturating_add(1);
            store.save_atomic(&self.zones.zones_store_path)?;*guard=store;
        }
        self.app.playback().register_external_provider_queue(&format!("zone:{zone_id}"),None);
        twilight_db::queue::set_queue_references(self.app.db(),&format!("gpui:remote-zone:{zone_id}"),&[])?;
        self.broadcast_core_state().await;
        Ok(count)
    }

    /// Reads a paginated slice of a non-local zone's queue (backing `zones.queue.page` RPC).
    pub fn zone_queue_page(&self, zone_id: &str, offset: usize, limit: usize) -> CoreResult<Value> {
        let locale = self.app.resolved_locale();
        let store = self.zones.zone_sessions.read();
        let rec = store
            .zones
            .iter()
            .find(|z| z.id == zone_id)
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                })
            })?;
        let total = rec.queue.len();
        let start = offset.min(total);
        let end = (start + limit).min(total);
        let items: Vec<Value> = rec.queue[start..end]
            .iter()
            .enumerate()
            .map(|(rel, entry)| {
                json!({
                    "index": start + rel,
                    "id": entry.track_id,
                    "title": entry.title,
                    "artist": entry.artist,
                    "album": entry.album,
                    "duration": entry.duration,
                })
            })
            .collect();
        let current_index = rec.queue_index.map_or(-1i64, |i| i as i64);
        Ok(json!({
            "zoneId": rec.id,
            "offset": start,
            "limit": limit,
            "total": total,
            "revision": rec.queue_revision,
            "index": current_index,
            "items": items,
        }))
    }

    /// Loads matching tracks from local SQLite library into a SyncGroup's shared queue.
    pub async fn group_load_queue_from_query(&self, group_id: &str, query: &str) -> CoreResult<usize> {
        let locale = self.app.resolved_locale();
        let _lane=self.zones.group_lane.lock().await;
        let exists = self
            .zones
            .list_sync_groups()
            .iter()
            .any(|g| g.id == group_id);
        if !exists {
            return Err(CoreError::NotFound(match locale {
                crate::i18n::AppLocale::ZhCn => format!("同步组 `{group_id}` 不存在"),
                crate::i18n::AppLocale::EnUs => format!("Sync group `{group_id}` does not exist"),
            }));
        }
        let entries=zone_group_queue::library_matches_for(self.app.db(),query,locale)?;
        let (queue_id,entries)=self.new_group_queue(&entries,0,None)?;
        let count = entries.len();
        let previous=self.zones.sync_group_runtime.read().get(group_id).cloned();
        let desc_mode = self
            .zones
            .list_sync_groups()
            .into_iter()
            .find(|g| g.id == group_id)
            .map(|g| GroupAutoMixMode::from_tae(g.auto_mix_mode))
            .unwrap_or(GroupAutoMixMode::Off);
        {
            {let mut engines=self.zones.sync_group_engines.lock().await;if let Some(engine)=engines.get_mut(group_id){engine.pause().await?;}engines.remove(group_id);}
        let mut rt_map = self.zones.sync_group_runtime.write();
            let meta = rt_map.entry(group_id.to_string()).or_default();
            meta.position_secs=0.;meta.playing=false;meta.phase=SyncGroupPhase::Paused;meta.error=None;meta.run_id=meta.run_id.wrapping_add(1);
            meta.mix_state = if desc_mode == GroupAutoMixMode::Off {
                "off"
            } else {
                "preparing"
            }
            .into();
            meta.mix_reason.clear();
            meta.mix_strategy.clear();
            meta.mix_duration_seconds = 0.0;
            meta.mix_stem_enhanced = false;
            meta.skew_ms = None;
            meta.observation_range_ms = None;
            meta.queue_id=Some(queue_id);
            meta.queue = Arc::new(entries);
            meta.queue_index = Some(0);
            meta.revision = meta.revision.saturating_add(1);
        }
        if let Err(e)=self.persist_group_cursor(group_id){if let Some(mut old)=previous{old.phase=SyncGroupPhase::Paused;old.playing=false;old.run_id=old.run_id.wrapping_add(1);self.zones.sync_group_runtime.write().insert(group_id.into(),old);}return Err(e);}

        self.broadcast_core_state().await;
        Ok(count)
    }

    /// Reads per-zone DSP configuration.
    pub fn zone_dsp_snapshot(&self, zone_id: &str) -> CoreResult<ZoneDspConfig> {
        if zone_id == LOCAL_ZONE_ID {
            let mut config=read_local_dsp_config(&self.app.settings().snapshot());
            if let Some(native)=self.app.playback().native(){config.active_scene_id=native.dsp.rack_state().scene_id;}
            return Ok(config);
        }
        let locale = self.app.resolved_locale();
        let store = self.zones.zone_sessions.read();
        store
            .zones
            .iter()
            .find(|z| z.id == zone_id)
            .map(|z| z.dsp.clone())
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                })
            })
    }

    /// Computes real signal path nodes + verdict for a zone (never `"转换状态未知"`).
    pub async fn zone_signal_path(&self, zone_id: &str) -> CoreResult<ZoneSignalPathSnapshot> {
        let locale = self.app.resolved_locale();
        let reg = self.list_zones().await;
        reg.zones
            .into_iter()
            .find(|z| z.id == zone_id)
            .map(|z| z.signal_path)
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                })
            })
    }

    /// Hands off queue and playback position from `source_zone_id` to `target_zone_id`.
    pub async fn handoff_zone(&self, req: ZoneHandoffRequest) -> CoreResult<()> {
        self.handoff_zone_checked(req,||Ok(())).await
    }
    pub(crate) async fn handoff_zone_checked(&self,req:ZoneHandoffRequest,check:impl FnOnce()->CoreResult<()>)->CoreResult<()> {
        let _group_lane=self.zones.group_lane.lock().await;
        let _zone_lane=self.zones.independent_lane.lock().await;
        let local_before=self.app.playback().with_zone_transfer(None,||{check()?;Ok((req.source_zone_id==LOCAL_ZONE_ID||req.target_zone_id==LOCAL_ZONE_ID).then(||self.app.playback().snapshot()))})?;
        let locale = self.app.resolved_locale();
        if req.source_zone_id == req.target_zone_id {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请选择另一个声区作为目标",
                "Please select another zone as the target",
            )));
        }
        let reg = self.list_zones().await;
        let source = reg
            .zones
            .iter()
            .find(|z| z.id == req.source_zone_id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "源声区已不存在，请刷新后重试",
                        "Source zone no longer exists; refresh and retry",
                    )
                    .into(),
                )
            })?;
        let target = reg
            .zones
            .iter()
            .find(|z| z.id == req.target_zone_id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "目标声区已不存在，请刷新后重试",
                        "Target zone no longer exists; refresh and retry",
                    )
                    .into(),
                )
            })?;

        if source.group_id.is_some() {
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => format!("「{}」在同步组中，请先解除编组", source.name),
                crate::i18n::AppLocale::EnUs => {
                    format!("\"{}\" is in a sync group; ungroup it first", source.name)
                }
            }));
        }
        if target.group_id.is_some() {
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => {
                    format!("「{}」已加入同步组，请先解除编组", target.name)
                }
                crate::i18n::AppLocale::EnUs => {
                    format!("\"{}\" is in a sync group; ungroup it first", target.name)
                }
            }));
        }
        if source.queue_total == 0 || source.queue_items.is_empty() {
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => {
                    format!("「{}」的队列为空，没有可接力的内容", source.name)
                }
                crate::i18n::AppLocale::EnUs => {
                    format!("\"{}\" has an empty queue; nothing to hand off", source.name)
                }
            }));
        }
        if target.queue_total > 0 && !req.replace_existing {
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => {
                    format!("请先确认替换「{}」当前的队列", target.name)
                }
                crate::i18n::AppLocale::EnUs => format!(
                    "Please confirm replacing the current queue on \"{}\"",
                    target.name
                ),
            }));
        }

        let source_queue_id=if source.is_local{self.app.playback().snapshot().window.map(|w|w.queue.id)}else{self.zones.zone_sessions.read().zones.iter().find(|z|z.id==source.id).and_then(|z|z.queue_id.clone())};
        let source_queue=if let Some(id)=&source_queue_id{zone_group_queue::read_queue(self.app.db(),id)?}else{source.queue_items.clone()};
        let source_index = source.queue_index.unwrap_or(0).min(source_queue.len() - 1);
        let source_position = source.position_secs.max(0.0);
        let can_resume_target = target.is_local || target.connected;
        let should_resume = req.resume_playback && can_resume_target;

        // Keep the two zone owners reserved while the existing outputs settle.
        if !source.is_local{self.independent_transport_reserved(&source.id,ZoneTransportCommand::Pause,None).await?;}
        if !target.is_local{self.independent_transport_reserved(&target.id,ZoneTransportCommand::Pause,None).await?;}

        self.app.playback().with_zone_transfer(local_before.as_ref(),||{
        if source.is_local{self.app.playback().pause()?;}
        // 2. Copy queue + position to target zone
        if target.is_local {
            if let Some(id)=&source_queue_id{
                let copy=twilight_db::queue::clone_library_queue(self.app.db(),id,None)?;let mode=self.app.playback().snapshot().play_mode;
                self.app.playback().bind_queue(&copy.id,mode,should_resume,source_position)?;
            }else{
            let items: Vec<QueueInsertItem> = source_queue
                .iter()
                .map(|entry| QueueInsertItem {
                    track_id: entry.track_id.clone(),
                    snapshot_json: Some(json!({
                        "id": entry.track_id,
                        "title": entry.title,
                        "artist": entry.artist,
                        "album": entry.album,
                        "duration": entry.duration,
                        "filePath": entry.file_path,
                    })
                    .to_string()),
                })
                .collect();
            let mode = self.app.playback().snapshot().play_mode;
            self.app.playback().load_tracks(
                &items,
                source_index,
                mode,
                "zone-handoff",
                should_resume,
            )?;
            if source_position > 0.0 {
                let _ = self.app.playback().seek(source_position);
            }
            }
        } else {
            let copied=source_queue_id.as_ref().map(|id|twilight_db::queue::clone_library_queue(self.app.db(),id,None)).transpose()?;
            let mut guard=self.zones.zone_sessions.write();let mut store=guard.clone();
            if let Some(rec) = store.zones.iter_mut().find(|z| z.id == target.id) {
                rec.queue = source_queue;
                rec.queue_id=copied.as_ref().map(|q|q.id.clone());
                rec.queue_index = Some(source_index);
                rec.position_secs = source_position;
                rec.playing = false;
                rec.queue_revision = rec.queue_revision.saturating_add(1);
                rec.revision = rec.revision.saturating_add(1);
            }
            store.selected_zone_id = Some(target.id.clone());
            store.selected_group_id = None;
            store.revision = store.revision.saturating_add(1);
            store.save_atomic(&self.zones.zones_store_path)?;*guard=store;
            if let Some(q)=copied{twilight_db::queue::set_queue_references(self.app.db(),&format!("gpui:remote-zone:{}",target.id),&[q.id])?;}
        }

        if target.is_local {
            let mut guard=self.zones.zone_sessions.write();let mut store=guard.clone();
            store.selected_zone_id = Some(LOCAL_ZONE_ID.to_string());
            store.selected_group_id = None;
            store.save_atomic(&self.zones.zones_store_path)?;*guard=store;
        }
        Ok(())
        })?;
        if !target.is_local && should_resume { self.independent_transport_reserved(&target.id,ZoneTransportCommand::Play,None).await?; }

        self.refresh_remote_snapshot().await;
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Lists all persisted SyncGroups enriched with live coordination telemetry and member state.
    pub async fn list_sync_groups_detailed(&self)->Vec<SyncGroupSessionSnapshot>{self.sync_groups_window(usize::MAX,false).await}
    pub async fn list_sync_groups_for_wall(&self)->Vec<SyncGroupSessionSnapshot>{self.sync_groups_window(6,true).await}
    async fn sync_groups_window(&self,limit:usize,from_current:bool) -> Vec<SyncGroupSessionSnapshot> {
        let descriptors = self.zones.list_sync_groups();
        if descriptors.is_empty() {
            return Vec::new();
        }
        let reg = self.list_zones_for_wall().await;
        let zone_map: HashMap<String, ZoneSessionSnapshot> = reg
            .zones
            .into_iter()
            .map(|z| (z.id.clone(), z))
            .collect();
        let rt_map = self.zones.sync_group_runtime.read().clone();

        descriptors
            .into_iter()
            .map(|desc| {
                let meta = rt_map.get(&desc.id).cloned().unwrap_or_default();
                let current = meta
                    .queue_index
                    .and_then(|idx| meta.queue.get(idx))
                    .or_else(|| meta.queue.first());
                let members: Vec<SyncGroupMemberSnapshot> = desc
                    .members
                    .iter()
                    .map(|m| {
                        let z = zone_map.get(&m.zone_id);
                        let output_label = match z {
                            Some(zone) if zone.is_local => {
                                if let Some(ref peer) = zone.peer_name {
                                    match self.app.resolved_locale() {
                                        crate::i18n::AppLocale::ZhCn => format!("输出桥 · {peer}"),
                                        crate::i18n::AppLocale::EnUs => {
                                            format!("Audio Bridge · {peer}")
                                        }
                                    }
                                } else {
                                    crate::i18n::pick(
                                        self.app.resolved_locale(),
                                        "本机输出",
                                        "Local Output",
                                    )
                                    .to_string()
                                }
                            }
                            Some(zone) => zone
                                .peer_name
                                .as_ref()
                                .map(|p| match self.app.resolved_locale() {
                                    crate::i18n::AppLocale::ZhCn => format!("输出桥 · {p}"),
                                    crate::i18n::AppLocale::EnUs => format!("Audio Bridge · {p}"),
                                })
                                .unwrap_or_else(|| {
                                    crate::i18n::pick(
                                        self.app.resolved_locale(),
                                        "未配对输出桥",
                                        "Audio Bridge Unpaired",
                                    )
                                    .to_string()
                                }),
                            None => crate::i18n::pick(
                                self.app.resolved_locale(),
                                "已移除的声区",
                                "Removed Zone",
                            )
                            .to_string(),
                        };
                        SyncGroupMemberSnapshot {
                            zone_id: m.zone_id.clone(),
                            name: z.map_or_else(|| m.zone_id.clone(), |zone| zone.name.clone()),
                            output_label,
                            connected: z.is_some_and(|zone| zone.connected),
                            adaptive_supported: z.is_some_and(|zone| zone.adaptive_supported),
                            volume_trim_db: z.map_or(0.0, |zone| zone.volume_trim_db),
                            downstream_delay_ms: m.downstream_delay_ms,
                            dsp_delay_ms: meta
                                .member_dsp_delays
                                .get(&m.zone_id)
                                .copied(),
                            start_at_core_ms: meta.member_start_at_core_ms.get(&m.zone_id).copied(),
                        }
                    })
                    .collect();

                let automix_available = members.iter().all(|m| m.connected && m.adaptive_supported);
                SyncGroupSessionSnapshot {
                    id: desc.id,
                    name: desc.name,
                    revision: meta.revision,
                    phase: meta.phase,
                    mix_state:meta.mix_state,mix_reason:meta.mix_reason,
                    mix_strategy: meta.mix_strategy,
                    mix_duration_seconds: meta.mix_duration_seconds,
                    mix_stem_enhanced: meta.mix_stem_enhanced,
                    skew_ms: meta.skew_ms,
                    observation_range_ms: meta.observation_range_ms,
                    tolerance_ms: SYNC_GROUP_SKEW_TOLERANCE_MS,
                    playing: meta.playing,
                    position_secs:meta.position_secs,
                    volume: meta.volume,
                    current_track:current.cloned(),
                    track_title: current.map(|c| c.title.clone()),
                    track_artist: current.map(|c| c.artist.clone()),
                    automix_mode: GroupAutoMixMode::from_tae(desc.auto_mix_mode),
                    automix_available,
                    queue_total: meta.queue.len(),
                    queue_index: meta.queue_index,
                    queue_id:meta.queue_id,
                    queue_items: meta.queue.iter().skip(if from_current {meta.queue_index.unwrap_or(0)} else {0}).take(limit).cloned().collect(),
                    members,
                    error: meta.error,
                }
            })
            .collect()
    }

    /// Creates a validated SyncGroup (2..=4 ungrouped members), adopts source queue, and persists to `audio-sync-groups.json`.
    pub async fn create_sync_group(
        &self,
        req: SyncGroupCreateRequest,
    ) -> CoreResult<SyncGroupSessionSnapshot> {
        self.create_sync_group_checked(req,||Ok(())).await
    }
    pub(crate) async fn create_sync_group_checked(&self,req:SyncGroupCreateRequest,check:impl FnOnce()->CoreResult<()>)->CoreResult<SyncGroupSessionSnapshot> {
        let _group_lane=self.zones.group_lane.lock().await;
        let _zone_lane=self.zones.independent_lane.lock().await;
        let local_before=self.app.playback().with_zone_transfer(None,||{check()?;Ok(req.members.iter().any(|m|m.zone_id==LOCAL_ZONE_ID).then(||self.app.playback().snapshot()))})?;
        let locale = self.app.resolved_locale();
        if req.members.len() < GROUP_MIN_MEMBERS {
            return Err(CoreError::invalid_arg(match locale {
                crate::i18n::AppLocale::ZhCn => format!("至少选择 {GROUP_MIN_MEMBERS} 个声区"),
                crate::i18n::AppLocale::EnUs => {
                    format!("Select at least {GROUP_MIN_MEMBERS} zones")
                }
            }));
        }
        if req.members.len() > GROUP_MAX_MEMBERS {
            return Err(CoreError::invalid_arg(match locale {
                crate::i18n::AppLocale::ZhCn => format!("最多选择 {GROUP_MAX_MEMBERS} 个声区"),
                crate::i18n::AppLocale::EnUs => format!("Select at most {GROUP_MAX_MEMBERS} zones"),
            }));
        }

        let reg = self.list_zones().await;
        let zone_map: HashMap<String, ZoneSessionSnapshot> = reg
            .zones
            .into_iter()
            .map(|z| (z.id.clone(), z))
            .collect();

        let mut seen = HashSet::new();
        let mut member_names = Vec::with_capacity(req.members.len());
        let mut catalog_members = Vec::with_capacity(req.members.len());
        for m in &req.members {
            if !seen.insert(m.zone_id.clone()) {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "同一个声区只能选择一次",
                    "The same zone can only be selected once",
                )));
            }
            let z = zone_map
                .get(&m.zone_id)
                .ok_or_else(|| {
                    CoreError::NotFound(match locale {
                        crate::i18n::AppLocale::ZhCn => format!("所选声区 `{}` 不存在", m.zone_id),
                        crate::i18n::AppLocale::EnUs => {
                            format!("Selected zone `{}` does not exist", m.zone_id)
                        }
                    })
                })?;
            if z.group_id.is_some() {
                return Err(CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("「{}」已在同步组中", z.name),
                    crate::i18n::AppLocale::EnUs => {
                        format!("\"{}\" is already in a sync group", z.name)
                    }
                }));
            }
            let delay = sanitize_downstream_delay_ms(m.downstream_delay_ms)?;
            member_names.push(z.name.clone());
            catalog_members.push(SyncGroupMember {
                zone_id: m.zone_id.clone(),
                downstream_delay_ms: delay,
            });
        }

        let source_zone = zone_map
            .get(&req.source_zone_id)
            .filter(|z| seen.contains(&z.id))
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "请选择要采用哪个声区的队列",
                    "Please choose which zone's queue to adopt",
                ))
            })?;
        if source_zone.queue_items.is_empty() {
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => format!("「{}」的队列为空，不能采用", source_zone.name),
                crate::i18n::AppLocale::EnUs => {
                    format!("\"{}\" has an empty queue and cannot be adopted", source_zone.name)
                }
            }));
        }

        let name = {
            let trimmed = req.name.trim();
            if trimmed.is_empty() {
                let joined = member_names.join(" + ");
                joined.chars().take(ZONE_NAME_MAX_LENGTH).collect::<String>()
            } else if trimmed.chars().count() > ZONE_NAME_MAX_LENGTH {
                return Err(CoreError::invalid_arg(match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("组名最多 {ZONE_NAME_MAX_LENGTH} 个字符")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Group name can be at most {ZONE_NAME_MAX_LENGTH} characters")
                    }
                }));
            } else {
                trimmed.to_string()
            }
        };

        // Pause member zones before grouping (their own queues stay untouched).
        for m in &catalog_members {
            if m.zone_id!=LOCAL_ZONE_ID{self.independent_transport_reserved(&m.zone_id,ZoneTransportCommand::Pause,None).await?;}
        }

        let group_id = format!("group-{}", uuid::Uuid::new_v4());
        self.app.playback().with_zone_transfer(local_before.as_ref(),||{
        if local_before.is_some(){self.app.playback().pause()?;}
        let source_queue_id=if source_zone.is_local{self.app.playback().snapshot().window.map(|w|w.queue.id)}else{self.zones.zone_sessions.read().zones.iter().find(|z|z.id==source_zone.id).and_then(|z|z.queue_id.clone())};
        let (queue_id,queue)=self.new_group_queue(&source_zone.queue_items,source_zone.queue_index.unwrap_or(0),source_queue_id.as_deref())?;
        let descriptor = SyncGroupDescriptor {
            id: group_id.clone(),
            name,
            members: catalog_members,
            auto_mix_mode: Some(AutoMixMode::Off),
        };
        self.zones.save_sync_group(descriptor)?;

        {
            let mut rt_map = self.zones.sync_group_runtime.write();
            rt_map.insert(
                group_id.clone(),
                SyncGroupRuntimeMeta {
                    run_id:0, revision: 1,
                    phase: SyncGroupPhase::Paused,
                    mix_state:"off".into(),mix_reason:String::new(),
                    mix_strategy: String::new(),
                    mix_duration_seconds: 0.0,
                    mix_stem_enhanced: false,
                    skew_ms: None,
                    observation_range_ms: None,
                    playing: false,
                    position_secs:source_zone.position_secs,
                    volume: source_zone.volume,
                    queue:Arc::new(queue),
                    queue_id:Some(queue_id),
                    queue_index: source_zone.queue_index.or(Some(0)),
                    member_dsp_delays: HashMap::new(),
                    member_start_at_core_ms: HashMap::new(),
                    error: None,
                },
            );
        }
        if let Err(e)=self.persist_group_cursor(&group_id){self.zones.remove_sync_group(&group_id)?;self.zones.sync_group_runtime.write().remove(&group_id);return Err(e);}
        {
            let mut store = self.zones.zone_sessions.write();
            store.selected_group_id = Some(group_id.clone());
            store.revision = store.revision.saturating_add(1);
            store.save_atomic(&self.zones.zones_store_path)?;
        }
        Ok(())
        })?;

        self.broadcast_core_state().await;
        self.list_sync_groups_detailed()
            .await
            .into_iter()
            .find(|g| g.id == group_id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "同步组创建后未找到",
                        "Sync group was not found after creation",
                    )
                    .into(),
                )
            })
    }

    /// Dissolves a SyncGroup: pauses coordinated playback, removes from `audio-sync-groups.json`,
    /// discards group queue while members return to their untouched original queues.
    pub async fn dissolve_sync_group(&self, group_id: &str) -> CoreResult<()> {
        self.dissolve_sync_group_checked(group_id,None).await
    }
    pub(crate) async fn dissolve_sync_group_checked(&self,group_id:&str,expected:Option<u64>)->CoreResult<()> {
        let locale = self.app.resolved_locale();
        let _lane=self.zones.group_lane.lock().await;
        if expected.is_some_and(|r|self.zones.sync_group_runtime.read().get(group_id).is_none_or(|g|g.revision!=r)){return Err(CoreError::Conflict("同步组已变化".into()))}
        {let mut engines=self.zones.sync_group_engines.lock().await;
            if let Some(engine)=engines.get_mut(group_id){engine.pause().await?;}
            engines.remove(group_id);
        }
        if matches!(
            self.zones.active_zone(),
            ActiveAudioZone::SyncGroup { group_id: ref gid, .. } if gid == group_id
        ) {
            *self.zones.active_zone.write() = ActiveAudioZone::Local;
        }
        let removed = self.zones.remove_sync_group(group_id)?;
        if !removed {
            return Err(CoreError::NotFound(match locale {
                crate::i18n::AppLocale::ZhCn => format!("同步组 `{group_id}` 不存在"),
                crate::i18n::AppLocale::EnUs => format!("Sync group `{group_id}` does not exist"),
            }));
        }
        self.forget_group_cursor(group_id)?;
        self.app.playback().register_external_provider_queue(&format!("group:{group_id}"),None);
        self.zones.sync_group_runtime.write().remove(group_id);
        {
            let mut store = self.zones.zone_sessions.write();
            if store.selected_group_id.as_deref() == Some(group_id) {
                store.selected_group_id = None;
                store.selected_zone_id = Some(LOCAL_ZONE_ID.to_string());
            }
            store.revision = store.revision.saturating_add(1);
            store.save_atomic(&self.zones.zones_store_path)?;
        }
        self.refresh_remote_snapshot().await;
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Runs transport controls on a SyncGroup, driving a real `SyncGroupEngine` for coordinated play/pause.
    pub async fn group_transport(&self,group_id:&str,cmd:ZoneTransportCommand)->CoreResult<()>{self.group_transport_if(group_id,cmd,None).await}
    async fn group_transport_if(&self, group_id: &str, cmd: ZoneTransportCommand,expected:Option<u64>) -> CoreResult<()> {
        self.group_transport_checked(group_id,cmd,expected,None).await
    }
    pub(crate) async fn group_transport_checked(&self,group_id:&str,cmd:ZoneTransportCommand,expected:Option<u64>,revision:Option<u64>)->CoreResult<()> {
        let locale = self.app.resolved_locale();
        let _lane=self.zones.group_lane.lock().await;
        if revision.is_some_and(|r|self.zones.sync_group_runtime.read().get(group_id).is_none_or(|g|g.revision!=r)){return Err(CoreError::Conflict("同步组已变化".into()))}
        if let Some(run)=expected && !self.zones.sync_group_runtime.read().get(group_id).is_some_and(|m|m.run_id==run&&m.phase==SyncGroupPhase::Completed){return Ok(());}
        let desc = self
            .zones
            .list_sync_groups()
            .into_iter()
            .find(|g| g.id == group_id)
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("同步组 `{group_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("Sync group `{group_id}` does not exist")
                    }
                })
            })?;

        let reg = self.list_zones().await;
        let zone_map: HashMap<String, ZoneSessionSnapshot> = reg
            .zones
            .into_iter()
            .map(|z| (z.id.clone(), z))
            .collect();

        let effective = match cmd {
            ZoneTransportCommand::PlayPause => {
                let is_playing = self
                    .zones
                    .sync_group_runtime
                    .read()
                    .get(group_id)
                    .is_some_and(|m| m.playing);
                if is_playing {
                    ZoneTransportCommand::Pause
                } else {
                    ZoneTransportCommand::Play
                }
            }
            other => other,
        };

        let effective=match effective{
            ZoneTransportCommand::Seek(_) | ZoneTransportCommand::Previous | ZoneTransportCommand::Next=>{
                let (current,len,was_playing,track_duration)={let states=self.zones.sync_group_runtime.read();let m=states.get(group_id).ok_or_else(||CoreError::invalid_arg(crate::i18n::pick(locale, "同步组没有队列", "Sync group has no queue")))?;(m.queue_index.unwrap_or(0),m.queue.len(),m.playing,m.queue.get(m.queue_index.unwrap_or(0)).map_or(0.,|t|t.duration))};
                if len==0{return Err(CoreError::Conflict(crate::i18n::pick(locale, "同步组队列为空", "Sync group queue is empty").into()));}
                let (i,pos,play)=match effective{ZoneTransportCommand::Seek(v)=>{if !v.is_finite(){return Err(CoreError::invalid_arg(crate::i18n::pick(locale, "定位时间无效", "Invalid seek time")));}(current,if track_duration>0.{v.clamp(0.,track_duration)}else{v.max(0.)},was_playing)},ZoneTransportCommand::Previous=>((current+len-1)%len,0.,true),_=>((current+1)%len,0.,true)};
                {let mut engines=self.zones.sync_group_engines.lock().await;if let Some(engine)=engines.get_mut(group_id){engine.pause().await?;}engines.remove(group_id);}
                {
                    let mix_mode = GroupAutoMixMode::from_tae(desc.auto_mix_mode);
                    let mut state = self.zones.sync_group_runtime.write();
                    let m = state.get_mut(group_id).unwrap();
                    m.queue_index = Some(i);
                    m.position_secs = pos;
                    m.run_id = m.run_id.wrapping_add(1);
                    m.playing = false;
                    m.phase = SyncGroupPhase::Paused;
                    m.mix_state = if mix_mode == GroupAutoMixMode::Off {
                        "off"
                    } else {
                        "preparing"
                    }
                    .into();
                    m.mix_reason.clear();
                    m.mix_strategy.clear();
                    m.mix_duration_seconds = 0.0;
                    m.mix_stem_enhanced = false;
                    m.error = None;
                    m.skew_ms = None;
                    m.observation_range_ms = None;
                    m.revision += 1;
                }
                if play{ZoneTransportCommand::Play}else{ZoneTransportCommand::Pause}
            }
            other=>other,
        };
        match effective {
            ZoneTransportCommand::Play => {
                if self.zones.sync_group_engines.lock().await.get(group_id).is_some_and(|e|e.state().phase==SyncGroupPhase::Playing){return Ok(());}
                let (track,volume,position)={let states=self.zones.sync_group_runtime.read();let m=states.get(group_id).ok_or_else(||CoreError::invalid_arg(crate::i18n::pick(locale, "同步组队列不可用", "Sync group queue is unavailable")))?;
                (m.queue.get(m.queue_index.unwrap_or(0)).cloned().ok_or_else(||CoreError::invalid_arg(crate::i18n::pick(locale, "同步组队列为空", "Sync group queue is empty")))?, m.volume,if m.phase==SyncGroupPhase::Completed{0.}else{m.position_secs})};
                if track.file_path.trim().is_empty(){return Err(CoreError::invalid_arg(crate::i18n::pick(locale, "曲目没有可解码的音源，不能启动同步播放", "Track has no decodable audio source for synchronized playback")));}
                let mode=GroupAutoMixMode::from_tae(desc.auto_mix_mode);
                let window={let states=self.zones.sync_group_runtime.read();let m=&states[group_id];zone_transitions::Window::read_for(self.app().db(),m.queue_id.as_deref().ok_or_else(||CoreError::Conflict(crate::i18n::pick(locale, "同步组队列尚未准备", "Sync group queue is not ready yet").into()))?,m.queue_index.unwrap_or(0),locale)?};
                self.app.playback().register_external_provider_queue(&format!("group:{group_id}"),Some(&window.id));
                let mut members=Vec::new();
                let mut outputs:Vec<Arc<dyn SyncGroupMemberOutput>>=Vec::with_capacity(desc.members.len());
                let mut rate=None;
                for member in &desc.members{
                    let z=zone_map.get(&member.zone_id).ok_or_else(||CoreError::invalid_arg(crate::i18n::pick(locale, "组成员已移除", "Group member was removed")))?;
                    let sender=if member.zone_id==LOCAL_ZONE_ID{self.zones.bridge_host.lock().await.main_sender.clone()}else{self.zones.zone_senders.lock().await.get(&member.zone_id).cloned()}
                        .filter(|s|s.is_connected()).ok_or_else(||CoreError::Conflict(match locale{crate::i18n::AppLocale::ZhCn=>format!("「{}」的输出桥未连接",z.name),crate::i18n::AppLocale::EnUs=>format!("Audio Bridge for \"{}\" is not connected",z.name)}))?;
                    let f=sender.facts();if !f.adaptive_supported||!f.timed_start.as_ref().is_some_and(|t|t.supported){return Err(CoreError::Conflict(match locale{crate::i18n::AppLocale::ZhCn=>format!("「{}」未报告定时自适应能力",z.name),crate::i18n::AppLocale::EnUs=>format!("\"{}\" does not report timed adaptive sync capability",z.name)}));}
                    if f.wire_format!=BridgeWireFormat::Float32Le||f.channels!=2||f.sample_rate<44_100||f.sample_rate>192_000{return Err(CoreError::Conflict(match locale{crate::i18n::AppLocale::ZhCn=>format!("「{}」需要 44.1–192 kHz 双声道浮点 PCM 输出桥",z.name),crate::i18n::AppLocale::EnUs=>format!("\"{}\" requires a 44.1–192 kHz 2ch float PCM Audio Bridge",z.name)}));}
                    rate.get_or_insert(f.sample_rate);
                    let output=Arc::new(ZoneSyncMemberOutput::new(member.zone_id.clone(),sender,member.downstream_delay_ms,&window,mode,position,volume,z.volume_trim_db,&z.dsp,locale,zone_dsp::Environment::for_zone(self,&member.zone_id)?,self.network_input_provider().clone()));members.push(output.clone());outputs.push(output);
                }
                let rate=rate.ok_or_else(||CoreError::invalid_arg(crate::i18n::pick(locale, "同步组缺少输出桥", "Sync group is missing an Audio Bridge")))?;let mut engine=SyncGroupEngine::new(outputs,rate)?;
                let result=async{engine.start_coordinated((position*f64::from(rate)).round() as u64).await?;engine.tick(monotonic_ms()).await.cloned()}.await;
                let engine=zone_transitions::GroupPlaybackRun::new(engine,members,window,position,mode);
                let state=match result{Ok(state)=>state,Err(e)=>{self.zones.sync_group_engines.lock().await.insert(group_id.into(),engine);let mut rt_map=self.zones.sync_group_runtime.write();let meta=rt_map.entry(group_id.into()).or_default();meta.phase=SyncGroupPhase::Failed;meta.playing=false;meta.error=Some(e.to_string());meta.skew_ms=None;meta.observation_range_ms=None;meta.revision+=1;return Err(e.into());}};
                self.zones
                    .sync_group_engines
                    .lock()
                    .await
                    .insert(group_id.to_string(), engine);
                {
                    let mut rt_map = self.zones.sync_group_runtime.write();
                    let meta = rt_map.entry(group_id.to_string()).or_default();
                    meta.mix_state = if mode == GroupAutoMixMode::Off {
                        "off"
                    } else {
                        "preparing"
                    }
                    .into();
                    meta.mix_reason.clear();
                    meta.mix_strategy.clear();
                    meta.mix_duration_seconds = 0.0;
                    meta.mix_stem_enhanced = false;
                    meta.phase = state.phase;
                    meta.playing = state.phase == SyncGroupPhase::Playing;
                    meta.skew_ms = state.estimated_skew_ms;
                    meta.observation_range_ms = state.observation_range_ms;
                    meta.error = state.error.clone();
                    meta.member_dsp_delays = state
                        .members
                        .iter()
                        .map(|m| (m.id.clone(), m.dsp_delay_ms))
                        .collect();
                    meta.member_start_at_core_ms = state
                        .members
                        .iter()
                        .filter_map(|m| m.start_at_core_ms.map(|t| (m.id.clone(), t)))
                        .collect();
                    meta.revision = meta.revision.saturating_add(1);
                }
                // The synchronization loop must keep checking both receivers even when the
                // Zones page is closed. A new Play owns its run; a stale worker cannot tick it.
                let run={let mut states=self.zones.sync_group_runtime.write();let m=states.get_mut(group_id).unwrap();m.run_id=m.run_id.wrapping_add(1);m.run_id};
                supervise_group(self.weak.clone(),group_id.to_owned(),run);
                *self.zones.active_zone.write() = ActiveAudioZone::SyncGroup {
                    group_id: desc.id,
                    group_name: desc.name,
                };
            }
            ZoneTransportCommand::Pause | ZoneTransportCommand::Stop => {
                if let Some(engine) = self.zones.sync_group_engines.lock().await.get_mut(group_id) {
                    engine.pause().await?;
                }
                let mix_mode = GroupAutoMixMode::from_tae(desc.auto_mix_mode);
                let mut rt_map = self.zones.sync_group_runtime.write();
                let meta = rt_map.entry(group_id.to_string()).or_default();
                if matches!(effective,ZoneTransportCommand::Stop){meta.position_secs=0.;}
                meta.run_id = meta.run_id.wrapping_add(1);
                meta.phase = SyncGroupPhase::Paused;
                meta.playing = false;
                meta.mix_state = if mix_mode == GroupAutoMixMode::Off {
                    "off"
                } else {
                    "preparing"
                }
                .into();
                meta.mix_reason.clear();
                meta.mix_strategy.clear();
                meta.mix_duration_seconds = 0.0;
                meta.mix_stem_enhanced = false;
                meta.skew_ms = None;
                meta.observation_range_ms = None;
                meta.revision = meta.revision.saturating_add(1);
            }
            ZoneTransportCommand::SetVolume(vol) => {
                if !vol.is_finite(){return Err(CoreError::invalid_arg(crate::i18n::pick(locale, "音量无效", "Invalid volume")));}
                let clamped = vol.clamp(0.0, 1.0);
                if let Some(engine)=self.zones.sync_group_engines.lock().await.get_mut(group_id) && engine.state().phase==SyncGroupPhase::Playing {engine.apply_volume(clamped).await?;}
                {
                    let mut rt_map = self.zones.sync_group_runtime.write();
                    let meta = rt_map.entry(group_id.to_string()).or_default();
                    meta.volume = clamped;
                    meta.revision = meta.revision.saturating_add(1);
                }
            }
            ZoneTransportCommand::Seek(_) | ZoneTransportCommand::Previous|ZoneTransportCommand::Next|ZoneTransportCommand::PlayPause => unreachable!()
        }

        if let Err(e)=self.persist_group_cursor(group_id){
            if let Some(engine)=self.zones.sync_group_engines.lock().await.get_mut(group_id){engine.pause().await?;}
            if let Some(meta)=self.zones.sync_group_runtime.write().get_mut(group_id){meta.playing=false;meta.phase=SyncGroupPhase::Failed;meta.error=Some(match locale{crate::i18n::AppLocale::ZhCn=>format!("未能保存组队列：{e}"),crate::i18n::AppLocale::EnUs=>format!("Failed to save group queue: {e}")});meta.run_id+=1;}
            return Err(e);
        }
        self.refresh_remote_snapshot().await;
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Sets per-member volume trim (`-12.0..=+12.0 dB`) and persists it.
    pub async fn set_zone_volume_trim(&self, zone_id: &str, trim_db: f32) -> CoreResult<()> {
        let locale = self.app.resolved_locale();
        if !trim_db.is_finite(){return Err(CoreError::invalid_arg(crate::i18n::pick(locale, "音量微调无效", "Invalid volume trim")));}
        let _lane=self.zones.independent_lane.lock().await;
        let clamped = trim_db.clamp(-12.0, 12.0);
        {
            let mut current = self.zones.zone_sessions.write();let mut store=current.clone();
            if zone_id == LOCAL_ZONE_ID {
                store.local_volume_trim_db = clamped;
            } else {
                let rec = store
                    .zones
                    .iter_mut()
                    .find(|z| z.id == zone_id)
                    .ok_or_else(|| CoreError::NotFound(match locale {
                        crate::i18n::AppLocale::ZhCn => format!("声区 `{zone_id}` 不存在"),
                        crate::i18n::AppLocale::EnUs => format!("Zone `{zone_id}` does not exist"),
                    }))?;
                if let Some(deck)=self.zones.independent_decks.lock().get(zone_id){deck.set_volume(rec.volume,clamped)?;}
                rec.volume_trim_db = clamped;
                rec.revision = rec.revision.saturating_add(1);
            }
            if let Err(e)=store.save_atomic(&self.zones.zones_store_path){if let Some(prev)=current.zones.iter().find(|z|z.id==zone_id) && let Some(deck)=self.zones.independent_decks.lock().get(zone_id){deck.set_volume(prev.volume,prev.volume_trim_db)?;}return Err(e);}
            *current=store;
        }
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Sets a SyncGroup's AutoMix mode (`off` | `natural` | `dj`), pauses the group, and persists to `audio-sync-groups.json`.
    pub async fn set_group_automix(
        &self,
        group_id: &str,
        mode: GroupAutoMixMode,
    ) -> CoreResult<SyncGroupSessionSnapshot> {
        self.set_group_automix_checked(group_id,mode,None).await
    }
    pub(crate) async fn set_group_automix_checked(&self,group_id:&str,mode:GroupAutoMixMode,expected:Option<u64>)->CoreResult<SyncGroupSessionSnapshot>{
        let locale = self.app.resolved_locale();
        let _lane=self.zones.group_lane.lock().await;
        if expected.is_some_and(|r|self.zones.sync_group_runtime.read().get(group_id).is_none_or(|g|g.revision!=r)){return Err(CoreError::Conflict("同步组已变化".into()))}
        let mut desc = self
            .zones
            .list_sync_groups()
            .into_iter()
            .find(|g| g.id == group_id)
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("同步组 `{group_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("Sync group `{group_id}` does not exist")
                    }
                })
            })?;
        desc.auto_mix_mode = Some(mode.to_tae());
        {
            let mut engines = self.zones.sync_group_engines.lock().await;
            if let Some(engine) = engines.get_mut(group_id) {
                engine.pause().await?;
            }
            engines.remove(group_id);
        }
        self.zones.save_sync_group(desc)?;
        {
            let mut rt_map = self.zones.sync_group_runtime.write();
            let meta = rt_map.entry(group_id.to_string()).or_default();
            meta.run_id = meta.run_id.wrapping_add(1);
            meta.playing = false;
            meta.phase = SyncGroupPhase::Paused;
            meta.mix_state = if mode == GroupAutoMixMode::Off {
                "off"
            } else {
                "preparing"
            }
            .into();
            meta.mix_reason.clear();
            meta.mix_strategy.clear();
            meta.mix_duration_seconds = 0.0;
            meta.mix_stem_enhanced = false;
            meta.skew_ms = None;
            meta.observation_range_ms = None;
            meta.revision = meta.revision.saturating_add(1);
        }
        self.broadcast_core_state().await;
        self.list_sync_groups_detailed()
            .await
            .into_iter()
            .find(|g| g.id == group_id)
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("同步组 `{group_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("Sync group `{group_id}` does not exist")
                    }
                })
            })
    }

    /// Computes signal path for a member inside a SyncGroup.
    pub async fn group_signal_path(
        &self,
        group_id: &str,
        member_zone_id: Option<&str>,
    ) -> CoreResult<ZoneSignalPathSnapshot> {
        let locale = self.app.resolved_locale();
        let group = self
            .list_sync_groups_detailed()
            .await
            .into_iter()
            .find(|g| g.id == group_id)
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("同步组 `{group_id}` 不存在"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("Sync group `{group_id}` does not exist")
                    }
                })
            })?;
        let target_id = member_zone_id
            .filter(|id| group.members.iter().any(|m| m.zone_id == *id))
            .or_else(|| group.members.first().map(|m| m.zone_id.as_str()))
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "同步组没有可用成员",
                        "Sync group has no available members",
                    )
                    .into(),
                )
            })?;
        let mut path = self.zone_signal_path(target_id).await?;
        if let Some(dsp_node) = path.nodes.iter_mut().find(|n| n.id == "dsp") {
            let mode_label = match group.automix_mode {
                GroupAutoMixMode::Off => crate::i18n::pick(locale, "关闭", "Off"),
                GroupAutoMixMode::Natural => {
                    crate::i18n::pick(locale, "自然过渡", "Natural Transition")
                }
                GroupAutoMixMode::Dj => crate::i18n::pick(locale, "DJ 节拍混音", "DJ Beat Mix"),
            };
            dsp_node.detail.push(match locale {
                crate::i18n::AppLocale::ZhCn => {
                    format!("同步组「{}」· AutoMix：{mode_label}", group.name)
                }
                crate::i18n::AppLocale::EnUs => {
                    format!("Sync Group \"{}\" · AutoMix: {mode_label}", group.name)
                }
            });
        }
        Ok(path)
    }

    /// Returns extended Audio Bridge Host snapshot (`supported = true`).
    pub async fn bridge_host_snapshot(&self) -> BridgeHostSnapshot {
        let guard = self.zones.bridge_host.lock().await;
        let hosting = guard.active.is_some();
        let receiving = guard
            .active
            .as_ref()
            .is_some_and(|a| {let f=a.sink.facts();f.started||f.buffered_frames>0});
        let main_connected = if guard.main_output_bridge {
            guard
                .main_sender
                .as_ref()
                .is_some_and(|s|s.is_connected())
        } else {
            true
        };
        BridgeHostSnapshot {
            supported: true,
            hosting,
            receiving,
            wire_format: bridge_wire_format_str(guard.wire_format).to_string(),
            sample_rate_hz: guard.sample_rate_hz,
            channels: guard.channels,
            invitation_uri: guard.active.as_ref().map(|a| a.invitation_uri.clone()),
            main_output_id: if guard.main_output_bridge {
                "bridge".to_string()
            } else {
                LOCAL_ZONE_ID.to_string()
            },
            main_output_connected: main_connected,
            paired_peer_name: guard.paired_peer_name.clone(),
            error: guard.error.clone(),
        }
    }

    pub async fn set_bridge_host_format(&self, wire_format: &str) -> CoreResult<BridgeHostSnapshot> {
        let locale = self.app.resolved_locale();
        let parsed = parse_bridge_wire_format_for(wire_format, locale)?;
        {
            let mut guard = self.zones.bridge_host.lock().await;
            if guard.active.is_some() {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "请先关闭输出桥接收，再更改格式",
                        "Disable Audio Bridge receiver before changing format",
                    )
                    .into(),
                ));
            }
            guard.wire_format = parsed;
            let allowed = allowed_rates_for_wire_format(parsed);
            if !allowed.contains(&guard.sample_rate_hz) {
                guard.sample_rate_hz = allowed[0];
            }
            if parsed != BridgeWireFormat::Float32Le && guard.channels > 2 {
                guard.channels = 2;
            }
            guard.error = None;
        }
        Ok(self.bridge_host_snapshot().await)
    }

    pub async fn set_bridge_host_rate(&self, sample_rate_hz: u32) -> CoreResult<BridgeHostSnapshot> {
        let locale = self.app.resolved_locale();
        {
            let mut guard = self.zones.bridge_host.lock().await;
            if guard.active.is_some() {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "请先关闭输出桥接收，再更改采样率",
                        "Disable Audio Bridge receiver before changing sample rate",
                    )
                    .into(),
                ));
            }
            let allowed = allowed_rates_for_wire_format(guard.wire_format);
            if !allowed.contains(&sample_rate_hz) {
                return Err(CoreError::invalid_arg(match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("当前格式不支持采样率 {sample_rate_hz} Hz")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Sample rate {sample_rate_hz} Hz is not supported by the current format")
                    }
                }));
            }
            guard.sample_rate_hz = sample_rate_hz;
            guard.error = None;
        }
        Ok(self.bridge_host_snapshot().await)
    }

    pub async fn set_bridge_host_channels(&self, channels: u8) -> CoreResult<BridgeHostSnapshot> {
        let locale = self.app.resolved_locale();
        if !BRIDGE_CHANNEL_LAYOUTS.contains(&channels) {
            return Err(CoreError::invalid_arg(match locale {
                crate::i18n::AppLocale::ZhCn => {
                    format!("不支持的声道数：{channels}（支持 1 / 2 / 6 / 8）")
                }
                crate::i18n::AppLocale::EnUs => {
                    format!("Unsupported channel count: {channels} (supports 1 / 2 / 6 / 8)")
                }
            }));
        }
        {
            let mut guard = self.zones.bridge_host.lock().await;
            if guard.active.is_some() {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "请先关闭输出桥接收，再更改声道布局",
                        "Disable Audio Bridge receiver before changing channel layout",
                    )
                    .into(),
                ));
            }
            guard.channels = channels;
            guard.error = None;
        }
        Ok(self.bridge_host_snapshot().await)
    }

    /// Starts or stops the real TLS `BridgeReceiverServer` with full PCM/DoP/DSD & channel support.
    pub async fn toggle_bridge_host(&self, enabled: bool) -> CoreResult<BridgeHostSnapshot> {
        let locale = self.app.resolved_locale();
        let mut guard = self.zones.bridge_host.lock().await;
        if !enabled {
            if let Some(mut old) = guard.active.take() {
                old.server.shutdown().await;
                old.sink.flush();
            }
            guard.error = None;
            drop(guard);
            self.broadcast_core_state().await;
            return Ok(self.bridge_host_snapshot().await);
        }

        if guard.active.is_some() {
            drop(guard);
            return Ok(self.bridge_host_snapshot().await);
        }
        if guard.main_output_bridge {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "主会话正在使用输出桥，请先改回本机输出",
                    "Main session is using Audio Bridge; switch back to local output first",
                )
                .into(),
            ));
        }

        let mask = default_channel_mask(guard.channels);
        let fmt = BridgeAudioFormat::new(
            guard.sample_rate_hz,
            u32::from(guard.channels),
            guard.wire_format,
            mask,
        )?;
        let identity = RemoteTlsIdentity::load_or_generate(
            &self.app.paths().data_dir.join("bridge-host-tls.json"),
            &self.config.remote_server_name,
        )?;
        let token = generate_bridge_token()?;
        let bind_ip = self.config.desktop_remote_bind_ip;
        let advertised_host = if bind_ip.is_loopback() {
            "127.0.0.1".to_string()
        } else {
            discover_lan_ipv4_addresses()
                .first()
                .map_or_else(|| "127.0.0.1".to_string(), ToString::to_string)
        };
        let sink:Arc<dyn BridgeReceiverSink>=if let Some(factory)=&self.config.zone_receiver_factory{factory(fmt)?}else{
            let prefs=self.app().settings().snapshot();
            let local=crate::playback::profile_local_output(&prefs)?;
            Arc::new(twilight_bridge::NativeReceiverSink::new(local.output.as_str(),local.device_id,fmt,32768))
        };
        let _ = self.app.playback().pause();
        let server = BridgeReceiverServer::start(
            SocketAddr::new(bind_ip, 0),
            identity,
            self.config.remote_server_name.clone(),
            token,
            sink.clone(),
        )
        .await?;
        let invitation_uri = server.uri_for_host(&advertised_host).to_uri_string();
        guard.active = Some(ActiveBridgeHostServer {
            server,
            sink,
            invitation_uri,
        });
        guard.error = None;
        drop(guard);
        self.broadcast_core_state().await;
        Ok(self.bridge_host_snapshot().await)
    }

    /// Connects the main desktop session to a paired `twilight-bridge://` receiver invitation.
    pub async fn connect_main_session_bridge(
        &self,
        invitation_uri: &str,
    ) -> CoreResult<BridgeHostSnapshot> {
        let locale = self.app.resolved_locale();
        let uri = BridgeUri::parse(invitation_uri.trim())
            .map_err(|_| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "输出桥邀请无效，请复制完整邀请",
                    "Invalid Audio Bridge invitation; copy the full invitation",
                ))
            })?;
        {
            let guard = self.zones.bridge_host.lock().await;
            if guard.active.is_some() {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "请先关闭接收并撤销邀请",
                        "Disable receiver and revoke invitation first",
                    )
                    .into(),
                ));
            }
        }
        let sender = BridgeSender::connect(&uri, "Twilight Echo")
            .await
            .map_err(|e| {
                CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("输出桥连接失败：{e}"),
                    crate::i18n::AppLocale::EnUs => format!("Failed to connect Audio Bridge: {e}"),
                })
            })?;
        let facts = sender.facts();
        let peer_name = if facts.device_name.is_empty() {
            sender.peer_name().to_string()
        } else {
            format!("{} · {}", sender.peer_name(), facts.device_name)
        };
        let _ = self.app.playback().pause();
        {
            let mut guard = self.zones.bridge_host.lock().await;
            if let Some(old) = guard.main_sender.replace(Arc::new(sender)) {
                old.close_session().await;
            }
            guard.paired_peer_uri = Some(uri);
            guard.paired_peer_name = Some(peer_name);
            guard.main_output_bridge = true;
            guard.error = None;
        }
        self.refresh_remote_snapshot().await;
        self.broadcast_core_state().await;
        Ok(self.bridge_host_snapshot().await)
    }

    /// Switches main desktop session output between `"local"` and paired `"bridge"`.
    pub async fn select_main_session_output(
        &self,
        use_bridge: bool,
    ) -> CoreResult<BridgeHostSnapshot> {
        self.select_main_session_output_checked(use_bridge,None).await
    }
    pub(crate) async fn select_main_session_output_checked(&self,use_bridge:bool,expected:Option<u64>)->CoreResult<BridgeHostSnapshot>{
        let _lane=self.zones.independent_lane.lock().await;
        if expected.is_some_and(|r|r!=self.zones.zone_sessions.read().revision){return Err(CoreError::Conflict("声区状态已变化".into()))}
        let locale = self.app.resolved_locale();
        let local_grouped = self
            .zones
            .list_sync_groups()
            .iter()
            .any(|g| g.members.iter().any(|m| m.zone_id == LOCAL_ZONE_ID));
        if !use_bridge && local_grouped {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "主会话编组期间不可切换回本机输出",
                    "Cannot switch back to local output while main session is in a sync group",
                )
                .into(),
            ));
        }
        let peer_to_connect = {
            let mut guard = self.zones.bridge_host.lock().await;
            if guard.active.is_some() {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "请先关闭接收并撤销邀请",
                        "Disable receiver and revoke invitation first",
                    )
                    .into(),
                ));
            }
            if !use_bridge {
                if let Some(old) = guard.main_sender.take() {
                    old.close_session().await;
                }
                guard.main_output_bridge = false;
                guard.error = None;
                None
            } else {
                let uri = guard
                    .paired_peer_uri
                    .clone()
                    .ok_or_else(|| {
                        CoreError::NotFound(
                            crate::i18n::pick(
                                locale,
                                "尚未配对输出桥，请先粘贴邀请连接",
                                "Audio Bridge is not paired yet; paste an invitation to connect",
                            )
                            .into(),
                        )
                    })?;
                if guard
                    .main_sender
                    .as_ref()
                    .is_some_and(|s|s.is_connected())
                {
                    guard.main_output_bridge = true;
                    guard.error = None;
                    None
                } else {
                    Some(uri)
                }
            }
        };
        if let Some(uri) = peer_to_connect {
            let sender = BridgeSender::connect(&uri, "Twilight Echo")
                .await
                .map_err(|e| {
                    CoreError::Conflict(match locale {
                        crate::i18n::AppLocale::ZhCn => format!("输出桥重连失败：{e}"),
                        crate::i18n::AppLocale::EnUs => {
                            format!("Failed to reconnect Audio Bridge: {e}")
                        }
                    })
                })?;
            let mut guard = self.zones.bridge_host.lock().await;
            guard.main_sender = Some(Arc::new(sender));
            guard.main_output_bridge = true;
            guard.error = None;
        }
        {let mut guard=self.zones.zone_sessions.write();let mut next=guard.clone();next.revision+=1;next.save_atomic(&self.zones.zones_store_path)?;*guard=next;}
        self.refresh_remote_snapshot().await;
        self.broadcast_core_state().await;
        Ok(self.bridge_host_snapshot().await)
    }

    /// Runs bounded non-blocking SSDP (DLNA) + mDNS (Chromecast) discovery on LAN.
    pub async fn scan_cast_devices(&self) -> CoreResult<Vec<CastDeviceInfo>> {
        let window = Duration::from_millis(850);
        let dlna_fut = self.zones.dlna.discover_devices(window);
        let cc_fut = discover_chromecasts(window);
        let (dlna_res, cc_res) = tokio::join!(dlna_fut, cc_fut);

        let mut merged = Vec::new();
        let mut seen = HashSet::new();
        for dev in dlna_res.unwrap_or_default().into_iter().chain(cc_res.unwrap_or_default()) {
            let key = if !dev.usn.is_empty() {
                dev.usn.clone()
            } else {
                format!("{:?}:{:?}:{:?}", dev.protocol, dev.host, dev.port)
            };
            if seen.insert(key) {
                merged.push(dev);
            }
        }
        *self.zones.cast_devices.write() = merged.clone();
        Ok(merged)
    }

    #[cfg(feature="provider-fixtures")]
    #[doc(hidden)]
    pub fn set_loopback_cast_fixture(&self,device:CastDeviceInfo)->CoreResult<()>{
        let url=device.av_transport_url.as_deref().unwrap_or("");
        if !url.starts_with("http://127.0.0.1:") || !matches!(device.protocol,CastProtocol::Dlna){return Err(CoreError::invalid_arg("Visual fixture must be a loopback receiver"));}
        *self.zones.cast_devices.write()=vec![device];Ok(())
    }
    /// Returns the last discovered DLNA / Chromecast device list.
    pub fn cached_cast_devices(&self) -> Vec<CastDeviceInfo> {
        self.zones.cast_devices.read().clone()
    }

    /// Auto-starts `MediaOnly` HTTP server if needed, issues a `/media/{token}` URL for the active track,
    /// and casts it to the selected DLNA or Chromecast device.
    pub async fn cast_active_track_to_device(
        self: &Arc<Self>,
        device: CastDeviceInfo,
    ) -> CoreResult<ActiveAudioZone> {
        let locale = self.app.resolved_locale();
        let id=self.app.playback().snapshot().window.and_then(|w|w.current).map(|e|e.entry_id)
            .ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "当前没有选中的投送曲目", "No track is currently selected for casting").into()))?;
        self.cast_occurrence_to_device(device,&id).await
    }

    /// A clicked selection may outlive its row while media or a receiver is preparing.
    pub async fn cast_occurrence_to_device(self:&Arc<Self>,device:CastDeviceInfo,occurrence:&str)->CoreResult<ActiveAudioZone>{
        self.cast_user_epoch.fetch_add(1,std::sync::atomic::Ordering::AcqRel);
        let generation=self.zones.next_cast_intent();
        let _lane=self.zones.cast_lane.lock().await;
        self.cast_load_locked(device,occurrence,generation,None,true).await
    }
    pub(super) fn cast_load_locked<'a>(self:&'a Arc<Self>,device:CastDeviceInfo,occurrence:&'a str,generation:u64,start:Option<f64>,autoplay:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=CoreResult<ActiveAudioZone>>+Send+'a>>{self.cast_load_staged(device,occurrence,generation,start,autoplay,None)}
    pub(super) fn cast_load_staged<'a>(self:&'a Arc<Self>,device:CastDeviceInfo,occurrence:&'a str,generation:u64,start:Option<f64>,autoplay:bool,pending:Option<crate::playback::playback_cast::ChromeStep>)->std::pin::Pin<Box<dyn std::future::Future<Output=CoreResult<ActiveAudioZone>>+Send+'a>>{ Box::pin(async move{
        let locale = self.app.resolved_locale();
        let mut changes=self.zones.cast_generation.subscribe();
        let anchor=pending.as_ref().map_or(occurrence,|p|p.anchor.as_str());
        let current=|| self.app.playback().snapshot().window.filter(|w|pending.as_ref().is_none_or(|p|w.queue.id==p.queue && w.queue.revision==p.revision)).and_then(|w|w.current).filter(|e|e.entry_id==anchor && *self.zones.cast_generation.borrow()==generation)
            .ok_or_else(||CoreError::Conflict(crate::i18n::pick(locale, "投送项目已变化，请重新选择", "Cast item changed; please select again").into()));
        let original=current()?;let entry=pending.as_ref().map_or(original,|p|p.target.clone());
        let selection=super::cast_media::CastTrack::selection(self,&entry)?;
        if matches!(device.protocol,CastProtocol::Dlna) && device.av_transport_url.is_none(){return Err(CoreError::invalid_arg(crate::i18n::pick(locale, "DLNA 设备缺少 AVTransport", "DLNA device is missing AVTransport")));}
        if matches!(device.protocol,CastProtocol::Chromecast) && device.host.is_none(){return Err(CoreError::invalid_arg(crate::i18n::pick(locale, "Chromecast 设备缺少主机地址", "Chromecast device is missing host address")));}
        let position=if self.app.playback().is_managed_cast(){start.unwrap_or_else(||self.app.playback().snapshot().clock.position)}else{self.app.playback().stop_local_for_cast(anchor)?};
        self.zones.release_cast_outputs(true).await?;
        current()?;
        let zone=match device.protocol {
            CastProtocol::Dlna=>ActiveAudioZone::Dlna{device:device.clone()},
            CastProtocol::Chromecast=>ActiveAudioZone::Chromecast{name:device.friendly_name.clone(),host:device.host.clone().unwrap(),port:device.port.unwrap_or(twilight_bridge::CAST_DEFAULT_PORT),usn:(!device.usn.is_empty()).then(||device.usn.clone())}
        };
        self.app.playback().cast_claim(anchor);
        *self.zones.cast_clock.lock()=super::cast_transport::State::selected(anchor,device.clone());
        self.zones.cast_selected_only.store(true,std::sync::atomic::Ordering::Release);
        *self.zones.active_zone.write()=zone.clone();
        let track=tokio::select!{
            biased;
            _=changes.wait_for(|n|*n!=generation)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "投送准备已取消", "Cast preparation cancelled").into())),
            t=super::cast_media::CastTrack::resolve(self,&entry,selection)=>t?,
        };
        current()?;
        let prepared=tokio::select!{
            biased;
            _=changes.wait_for(|n|*n!=generation)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "投送准备已取消", "Cast preparation cancelled").into())),
            p=track.prepare(self)=>p?,
        };
        current()?;
        let chrome=if matches!(device.protocol,CastProtocol::Chromecast){
            let client=twilight_bridge::ChromecastClient::connect(device.host.as_deref().unwrap(),device.port.unwrap_or(twilight_bridge::CAST_DEFAULT_PORT)).await?;
            client.launch_default_receiver().await?;Some(client)
        }else{None};
        current()?;
        // Ensure embedded HTTP/TLS server is listening (MediaOnly if Full is not running).
        // Always pass TLS identity so in-place MediaOnly -> Full promotion preserves TLS `approval-v2`
        // while plain HTTP `/media/{token}` Cast grants work identically via `0x16` ClientHello peek.
        if self.remote_listener_snapshot().await.is_none() {
            let tls = RemoteTlsIdentity::load_or_generate(
                &self.app.paths().data_dir.join("remote-tls.json"),
                &self.config.remote_server_name,
            )?;
            self.start_remote_server(RemoteHttpServerConfig {
                bind_addr: (
                    self.config.desktop_remote_bind_ip,
                    self.app.settings().snapshot().remote_control_port,
                )
                    .into(),
                server_name: self.config.remote_server_name.clone(),
                mode: RemoteServerMode::MediaOnly,
                tls: Some(tls),
                trust_store_path: None,
                static_root: None,
                initial_pin: None,
            })
            .await?;
        }

        let mut cc_slot=if chrome.is_some(){Some(self.zones.chromecast.lock().await)}else{None};
        let (url,content) = {
            let slot=self.zones.remote_server.lock().await;
            let srv=slot.as_ref().ok_or_else(||CoreError::Conflict(crate::i18n::pick(locale, "局域网媒体代理未就绪", "LAN media proxy is not ready").into()))?;
            current()?;
            let host=if srv.local_addr().ip().is_loopback(){match srv.local_addr().ip(){IpAddr::V6(ip)=>format!("[{ip}]"),ip=>ip.to_string()}}else{discover_lan_ipv4_addresses().first().map_or_else(||"127.0.0.1".into(),ToString::to_string)};
            let (lease,token,content)=prepared.grant(srv.media_grants(),device.clone(),&track.title)?;
            // Publish token ownership on this exact listener before it may be replaced.
            if let (Some(slot),Some(client))=(cc_slot.as_mut(),chrome){**slot=Some(client);}
            *self.zones.cast_lease.lock()=Some(lease);
            self.zones.cast_selected_only.store(false,std::sync::atomic::Ordering::Release);
            *self.zones.active_zone.write()=zone.clone();
            (format!("http://{host}:{}/media/{token}",srv.local_addr().port()),content)
        };
        // A lost LOAD acknowledgement isn't evidence the renderer rejected the URL.
        match device.protocol{
            CastProtocol::Dlna=>{
                self.zones.dlna.set_media(&device,&url,&track.title,Some(&track.artist),Some(&track.album),Some(&content)).await?;
                if autoplay{self.zones.dlna.play(&device).await?;}
                if position>0.{self.zones.dlna.seek(&device,position).await?;}
            }
            CastProtocol::Chromecast=>{cc_slot.as_deref().and_then(|s|s.as_ref()).unwrap().load_media_with_state(&url,&content,&track.title,&track.artist,&track.album,position,autoplay).await?;}
        }
        drop(cc_slot);
        // A selection can change during a receiver round-trip. Do not report
        // success or implicitly retarget the new occurrence.
        if let Err(stale)=current(){self.zones.release_remote_zone_transports().await?;return Err(stale);}
        let sample=self.cast_sample(&device).await?;
        if let Some(step)=pending.as_ref(){
            if let Err(e)=self.app.playback().commit_chrome_step(step){self.zones.release_remote_zone_transports().await?;return Err(e);}
            self.app.playback().cast_claim(occurrence);
            *self.zones.cast_clock.lock()=super::cast_transport::State::selected(occurrence,device.clone());
        }
        self.accept_receiver_sample(occurrence,&sample);
        if let Some(l)=self.zones.cast_lease.lock().as_mut(){l.ready=true;}
        self.start_cast_observer(generation);
        self.refresh_remote_snapshot().await;
        Ok(zone)
    })}

    /// Only acknowledged STOP releases the file/token. Full Remote Control is independent.
    pub async fn disconnect_cast(&self) -> CoreResult<()> {
        self.cast_user_epoch.fetch_add(1,std::sync::atomic::Ordering::AcqRel);
        self.zones.next_cast_intent();
        let _lane=self.zones.cast_lane.lock().await;
        let selected=self.zones.cast_clock.lock().selected.clone();
        if self.zones.cast_clock.lock().fault.is_none() && self.zones.cast_lease.lock().as_ref().is_some_and(|l|l.ready) && let Some((id,dev))=selected {
            if let Ok(sample)=self.cast_sample(&dev).await{self.accept_receiver_sample(&id,&sample);}
        }
        if let Err(e)=self.zones.release_remote_zone_transports().await{self.zones.cast_clock.lock().fault=Some(e.to_string());return Err(e)}
        *self.zones.active_zone.write()=ActiveAudioZone::Local;
        self.refresh_remote_snapshot().await;
        let is_media_only = self
            .remote_listener_snapshot()
            .await
            .is_some_and(|s| !s.full_control);
        if is_media_only {
            self.stop_remote_server().await;
        }
        self.broadcast_core_state().await;
        Ok(())
    }

    /// Pushes updated multi-zone & sync-group `core_state` event to connected LAN Remote SSE clients.
    pub async fn broadcast_core_state(&self) {
        let zones = Box::pin(self.list_zones()).await;
        let groups = Box::pin(self.list_sync_groups_detailed()).await;
        let mut payload = json!({
            "zonesRevision": zones.revision,
            "zones": zones.zones,
            "groups": groups,
            "activeZone": self.zones.active_zone(),
        });
        if let Ok(snapshot) = self.remote_protocol_snapshot_async().await {
            payload["kind"] = "state".into();
            payload["epoch"] = snapshot["epoch"].clone();
            payload["sequence"] = snapshot["sequence"].clone();
            payload["snapshot"] = snapshot;
        }
        if let Some(ref srv) = *self.zones.remote_server.lock().await {
            srv.update_core_state(payload);
        }
    }
}
