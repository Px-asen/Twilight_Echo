//! Twilight Audio Bridge multi-device discovery, encrypted PCM/DoP/DSD streaming,
//! clock synchronization, multi-room Sync Groups, DLNA/Chromecast Cast, and LAN Remote Control.

use serde::{Deserialize, Serialize};

pub mod cast;
pub mod cast_media;
pub mod clock;
pub mod error;
pub mod remote;
pub mod sync;
pub mod tls;
pub mod wire;

pub use cast::{
    CAST_DEFAULT_PORT, CAST_DEFAULT_RECEIVER_APP_ID, CAST_DISCOVERY_WINDOW_MS,
    CAST_HEARTBEAT_INTERVAL_SECS, CastDeviceInfo, CastMessage, CastProtocol, ChromecastClient,
    DLNA_SOAP_TIMEOUT_SECS, DlnaClient, DlnaPlaybackState, MDNS_MULTICAST_ADDR, MdnsCastRecord,
    MdnsCoreRecord, PreparedCastSegment, SSDP_MULTICAST_ADDR, SoapEnvelope, SsdpResponse,
    UpnpDeviceDescription, build_av_transport_soap, build_didl_lite_metadata, build_mdns_ptr_query,
    build_rendering_control_soap, build_soap_envelope, build_ssdp_msearch,
    build_twilight_core_mdns_response, decode_cast_message, discover_chromecasts,
    encode_cast_message, escape_xml, extract_xml_tag, format_upnp_time, parse_mdns_cast_response,
    parse_mdns_core_response, parse_ssdp_response, parse_upnp_device_description, parse_upnp_time,
    prepare_cue_wav_segment,
};
pub use clock::{
    BRIDGE_CLOCK_DRIFT_JUMP_THRESHOLD, BRIDGE_CLOCK_DRIFT_SAMPLES, BRIDGE_CLOCK_DRIFT_WINDOW_MS,
    BRIDGE_CLOCK_ENVELOPE_MAX_SPREAD_MS, BRIDGE_CLOCK_MAX_RTT_MS, BRIDGE_CLOCK_MAX_SAMPLES,
    BRIDGE_CLOCK_MIN_ENVELOPE_SAMPLES, BRIDGE_CLOCK_MIN_ENVELOPE_SPAN_MS, BRIDGE_CLOCK_WINDOW_MS,
    BRIDGE_SYNC_DEADZONE_PPM, BRIDGE_SYNC_KI, BRIDGE_SYNC_KP, BRIDGE_SYNC_LPF_TAU_S,
    BRIDGE_SYNC_MAX_PPM, BRIDGE_SYNC_MAX_SLEW_PPM_PER_S, BRIDGE_SYNC_REARM_MIN_MS,
    BridgeClockExchange, BridgeClockMonitor, BridgeClockSample, BridgeClockStatus,
    BridgeOutputClock, BridgeSyncSeed, BridgeSyncStatus, BridgeTimelineController,
    SyncCorrectionAction,
};
pub use error::{BridgeError, BridgeResult};
pub use remote::{
    CoreDiscoveryAdvertiser, MediaGrantTarget, MediaStreamGrant, MediaStreamGrantStore,
    PairClaimResponse, PairRequestTicket, PairTicketState, PlayerRemoteCommand,
    REMOTE_COMMAND_WINDOW_MS, REMOTE_CORE_RPC_BODY_BYTES, REMOTE_JSON_BODY_MAX_BYTES,
    REMOTE_MAX_COMMANDS_PER_WINDOW, REMOTE_MAX_PENDING_REQUESTS, REMOTE_MAX_SSE_CLIENTS,
    REMOTE_MAX_TRUSTED_DEVICES, REMOTE_MEDIA_TOKEN_TTL_MS, REMOTE_PAIR_MAX_ATTEMPTS,
    REMOTE_PAIR_TICKET_TTL_MS, REMOTE_PAIR_WINDOW_MS, REMOTE_PIN_LENGTH, REMOTE_SSE_HEARTBEAT_MS,
    REMOTE_STREAM_RANGE_BYTES, REMOTE_TOKEN_BYTES, RemoteAuthSession, RemoteBrowseHandler,
    RemoteBrowseRequest, RemoteBrowseView, RemoteCommandHandler, RemoteConfirmDeviceHandler,
    RemoteCoreRpcHandler, RemoteDevicePairing, RemoteHttpServer, RemoteHttpServerConfig,
    RemotePairingRequest, RemoteServerMode, RemoteTrustDocument, RemoteTrustedDevice,
    RemoteTrustedDeviceRecord, SlidingWindowRateLimiter, file_source_version, generate_remote_pin,
    guess_audio_content_type, is_private_or_local_ip, is_private_or_local_ip_str, parse_byte_range,
    random_base64url, validate_core_discovery_txt,
};
pub use sync::{
    BridgeAutoMixPlan, BridgeSourceTimeline, GROUP_CATALOG_VERSION, GroupCatalog,
    MemberObservation, SYNC_GROUP_LEAD_MS, SYNC_GROUP_MAX_DOWNSTREAM_DELAY_MS,
    SYNC_GROUP_POLL_INTERVAL_MS, SYNC_GROUP_PREPARE_TIMEOUT_MS, SYNC_GROUP_SKEW_HOLD_MS,
    SYNC_GROUP_SKEW_TOLERANCE_MS, SYNC_GROUP_TICK_INTERVAL_MS, SyncGroupDescriptor,
    SyncGroupEngine, SyncGroupEngineState, SyncGroupMember, SyncGroupMemberOutput,
    SyncGroupMemberTiming, SyncGroupPhase, bridge_auto_mix_source_frame,
    sanitize_downstream_delay_ms, valid_sync_group_id,
};
pub use tls::{
    RemoteTlsIdentity, certificate_fingerprint, constant_time_eq_str, decode_sha256_hex,
    insecure_lan_client_config, pinned_client_config, remote_pairing_code, sha256_hex,
};
pub use wire::{
    BRIDGE_CREDIT_POLL_INTERVAL_MS, BRIDGE_HEADER_V1_BYTES, BRIDGE_HEADER_V2_BYTES,
    BRIDGE_LIVENESS_TIMEOUT_MS, BRIDGE_MAX_CHANNEL_MASK, BRIDGE_MAX_CHANNELS,
    BRIDGE_MAX_DOP_SAMPLE_RATE, BRIDGE_MAX_DSD_SAMPLE_RATE, BRIDGE_MAX_INBOUND_BUFFER_BYTES,
    BRIDGE_MAX_PCM_SAMPLE_RATE, BRIDGE_MAX_PULL_FRAMES, BRIDGE_MAX_STREAM_SAMPLE_RATE,
    BRIDGE_MAX_WRITE_BUFFER_BYTES, BRIDGE_MIN_SAMPLE_RATE, BRIDGE_PACKET_LIMIT, BRIDGE_TOKEN_BYTES,
    BoxFuture, BridgeAdaptiveFacts, BridgeAudioFormat, BridgeAudioPacket, BridgeControlMessage,
    BridgeEngineHost, BridgePacket, BridgePacketKind, BridgeReceiverFacts, BridgeReceiverServer,
    BridgeReceiverSink, BridgeSender, BridgeTimedStartFacts, BridgeUri, BridgeWireFormat,
    NativeBridgeReceiver, NativeReceiverSink, PulledBridgeAudio, bridge_capture_device,
    encode_bridge_frame, generate_bridge_token, monotonic_ms, read_bridge_frame,
    validate_bridge_token, write_bridge_frame,
};

/// M0-compatible discovered Audio Bridge peer summary preserved across M2+ crates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgePeerInfo {
    pub peer_id: String,
    pub display_name: String,
    pub protocol_version: u32,
}
