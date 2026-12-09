//! Comprehensive unit & real-socket loopback integration suite for `twilight-bridge`:
//! - M0 compatibility (`BridgePeerInfo`)
//! - Encrypted `twilight-bridge://` TLSv1.2+ sender/receiver handshake, cert pinning, token auth,
//!   v1 28B & v2 40B DoP/Native-DSD/768kHz8ch framing, credit flow control, NTP probes
//! - Clock synchronization (low-RTT envelope OLS, WASAPI 2% jump reject, closed-loop PI resampler)
//! - Multi-room `SyncGroupEngine`, `GroupCatalog v1`, latency compensation, 1ms skew guard, 2-phase AutoMix
//! - SSDP / UPnP XML / SOAP 1.1 DLNA loopback server, mDNS DNS-SD compression parser,
//!   Cast v2 Protobuf + loopback TLS mock Chromecast `:8009`
//! - Dual-protocol single-socket HTTP + TLS LAN Remote server, RFC1918 filter, 6-digit Web PIN,
//!   `approval-v2` commit-reveal mobile pairing, 8-SSE limit, ETag-fenced `/media/{token}` byte ranges.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use parking_lot::Mutex;
use rustls_pki_types::ServerName;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use twilight_bridge::{
    BRIDGE_MAX_CHANNELS, BRIDGE_PACKET_LIMIT, BridgeAudioFormat, BridgeAudioPacket,
    BridgeAutoMixPlan, BridgeClockMonitor, BridgeClockSample, BridgeEngineHost, BridgeOutputClock,
    BridgePacket, BridgePeerInfo, BridgeReceiverFacts, BridgeReceiverServer, BridgeReceiverSink,
    BridgeSender, BridgeSourceTimeline, BridgeTimedStartFacts, BridgeTimelineController, BridgeUri,
    BridgeWireFormat, CAST_DEFAULT_RECEIVER_APP_ID, CastMessage, ChromecastClient, DlnaClient,
    GroupCatalog, MemberObservation, NativeBridgeReceiver, PlayerRemoteCommand, RemoteHttpServer,
    RemoteHttpServerConfig, RemoteServerMode, RemoteTlsIdentity, SyncCorrectionAction,
    SyncGroupDescriptor, SyncGroupEngine, SyncGroupMember, SyncGroupMemberOutput, SyncGroupPhase,
    bridge_auto_mix_source_frame, bridge_capture_device, build_didl_lite_metadata,
    build_mdns_ptr_query, build_ssdp_msearch, build_twilight_core_mdns_response,
    decode_cast_message, encode_bridge_frame, encode_cast_message, file_source_version,
    format_upnp_time, generate_bridge_token, is_private_or_local_ip, is_private_or_local_ip_str,
    monotonic_ms, parse_byte_range, parse_mdns_cast_response, parse_mdns_core_response,
    parse_ssdp_response, parse_upnp_device_description, parse_upnp_time, pinned_client_config,
    remote_pairing_code, sha256_hex, valid_sync_group_id,
};

struct MockAudioSink {
    credit_frames: AtomicU64,
    received_packets: Mutex<Vec<BridgeAudioPacket>>,
    prepared_adaptive: Mutex<Option<(bool, u32, u32)>>,
    armed: Mutex<Option<(f64, u64, u64)>>,
    corrections: Mutex<Vec<(f64, u64)>>,
}

impl MockAudioSink {
    fn new(credit_frames: u64) -> Self {
        Self {
            credit_frames: AtomicU64::new(credit_frames),
            received_packets: Mutex::new(Vec::new()),
            prepared_adaptive: Mutex::new(None),
            armed: Mutex::new(None),
            corrections: Mutex::new(Vec::new()),
        }
    }

    fn build_facts(&self) -> BridgeReceiverFacts {
        let cap = self.credit_frames.load(Ordering::Acquire);
        BridgeReceiverFacts {
            sample_rate: 48_000,
            channels: 2,
            wire_format: BridgeWireFormat::Float32Le,
            channel_mask: 0,
            actual_channel_mask: Some(3),
            buffered_frames: 0,
            capacity_frames: cap,
            prebuffer_frames: 1024,
            consumed_frames: 0,
            underruns: 0,
            started: true,
            failed: false,
            backend: "wasapi".into(),
            device_name: "Mock DAC".into(),
            actual_sample_rate: 48_000,
            actual_bit_depth: 32,
            actual_channels: 2,
            actual_output_format: "float32".into(),
            exclusive: false,
            clock: Some(BridgeOutputClock {
                supported: true,
                valid: true,
                running: true,
                source: "wasapi-audio-clock".into(),
                stream_generation: 1,
                epoch: 1,
                position_frames: 48_000,
                sampled_at_ms: monotonic_ms(),
                read_at_ms: monotonic_ms(),
                sample_rate: 48_000,
                callback_requested_frames: 480,
            }),
            timed_start: Some(BridgeTimedStartFacts {
                supported: true,
                state: "prepared".into(),
                ..BridgeTimedStartFacts::default()
            }),
            adaptive_supported: true,
            adaptive: None,
        }
    }
}

impl BridgeReceiverSink for MockAudioSink {
    fn open_stream(
        &self,
        _format: BridgeAudioFormat,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        Ok(self.build_facts())
    }

    fn start(&self) -> twilight_bridge::BridgeResult<()> {
        Ok(())
    }

    fn write_audio(
        &self,
        packet: &BridgeAudioPacket,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        self.received_packets.lock().push(packet.clone());
        Ok(self.build_facts())
    }

    fn facts(&self) -> BridgeReceiverFacts {
        self.build_facts()
    }

    fn prepare_timed(&self, adaptive: bool) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        *self.prepared_adaptive.lock() = Some((adaptive, 48_000, 2));
        Ok(self.build_facts())
    }

    fn set_timed_correction(
        &self,
        ppm: f64,
        expected_generation: u64,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        self.corrections.lock().push((ppm, expected_generation));
        Ok(self.build_facts())
    }

    fn arm_timed(
        &self,
        start_at_receiver_ms: f64,
        expected_generation: u64,
        media_frame: u64,
    ) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        *self.armed.lock() = Some((start_at_receiver_ms, expected_generation, media_frame));
        Ok(self.build_facts())
    }

    fn cancel_timed(&self) -> twilight_bridge::BridgeResult<BridgeReceiverFacts> {
        Ok(self.build_facts())
    }

    fn end_timed(&self) -> twilight_bridge::BridgeResult<()> {
        Ok(())
    }

    fn flush(&self) {}
}

#[test]
fn m0_bridge_peer_info_preserved() {
    let info = BridgePeerInfo {
        peer_id: "peer-abc".into(),
        display_name: "Living Room".into(),
        protocol_version: 2,
    };
    let json = serde_json::to_string(&info).unwrap();
    let decoded: BridgePeerInfo = serde_json::from_str(&json).unwrap();
    assert_eq!(info, decoded);

    let std_fmt = BridgeAudioFormat::new(48_000, 2, BridgeWireFormat::Float32Le, 0).unwrap();
    assert_eq!(bridge_capture_device(&std_fmt), "48000/2");
    let dop_fmt = BridgeAudioFormat::new(176_400, 2, BridgeWireFormat::DopInt24Le, 0).unwrap();
    assert_eq!(bridge_capture_device(&dop_fmt), "176400/2/2/0");
    let dsd_fmt = BridgeAudioFormat::new(24_576_000, 2, BridgeWireFormat::DsdInt8Lsb1, 0).unwrap();
    assert_eq!(bridge_capture_device(&dsd_fmt), "24576000/2/3/0");
}

#[test]
fn bridge_uri_and_v1_v2_packet_framing_roundtrip() {
    let token = generate_bridge_token().unwrap();
    let fp = sha256_hex(b"dummy-cert-der");
    let raw_uri = format!("twilight-bridge://[::1]:45123?token={token}&fp={fp}");
    let uri = BridgeUri::parse(&raw_uri).unwrap();
    assert_eq!(uri.host, "::1");
    assert_eq!(uri.port, 45123);
    assert_eq!(uri.to_uri_string(), raw_uri);

    // Reject bad channel/format/limit bounds; validate DoP512 (3B/sample) & DSD512 (24.576MHz)
    assert!(
        BridgeAudioFormat::new(
            48_000,
            BRIDGE_MAX_CHANNELS + 1,
            BridgeWireFormat::Float32Le,
            0
        )
        .is_err()
    );
    assert_eq!(BridgeWireFormat::DopInt24Le.bytes_per_sample(), 3);
    assert!(BridgeAudioFormat::new(768_000, 8, BridgeWireFormat::Float32Le, 0).is_ok());
    assert!(BridgeAudioFormat::new(1_536_000, 2, BridgeWireFormat::DopInt24Le, 0).is_ok());
    assert!(BridgeAudioFormat::new(24_576_000, 8, BridgeWireFormat::DsdInt8Ner8, 0).is_ok());

    // v1 28B header
    let v1_pkt = BridgeAudioPacket {
        epoch: 7,
        generation: 3.0,
        sample_rate: 96_000,
        channels: 2,
        frames: 256,
        credit: 1,
        wire_format: BridgeWireFormat::Float32Le,
        channel_mask: 0,
        is_v2: false,
        payload: Bytes::from(vec![0x5a_u8; 256 * 2 * 4]),
    };
    let raw_v1 = encode_bridge_frame(&BridgePacket::Audio(v1_pkt.clone())).unwrap();
    assert_eq!(raw_v1[4], 1); // kind = PcmV1
    let body_len = u32::from_be_bytes([raw_v1[0], raw_v1[1], raw_v1[2], raw_v1[3]]) as usize;
    assert_eq!(body_len, 1 + 28 + 256 * 2 * 4);
    let dec_v1 =
        BridgeAudioPacket::decode_body(twilight_bridge::BridgePacketKind::PcmV1, &raw_v1[5..])
            .unwrap();
    assert_eq!(dec_v1, v1_pkt);

    // v2 40B header for DoP24 (3B/sample up to DoP512), DSD64..DSD512, and 768kHz/8ch
    for (wf, sr, ch) in [
        (BridgeWireFormat::DopInt24Le, 176_400, 2),
        (BridgeWireFormat::DopInt24Le, 1_536_000, 2),
        (BridgeWireFormat::DsdInt8Lsb1, 2_822_400, 2),
        (BridgeWireFormat::DsdInt8Msb1, 24_576_000, 6),
        (BridgeWireFormat::Float32Le, 768_000, 8),
    ] {
        let frames = 128_u32;
        let payload_len = frames as usize * ch as usize * wf.bytes_per_sample();
        let pkt = BridgeAudioPacket {
            epoch: 2,
            generation: 5.0,
            sample_rate: sr,
            channels: ch,
            frames,
            credit: 2,
            wire_format: wf,
            channel_mask: 0,
            is_v2: true,
            payload: Bytes::from(vec![0x7f_u8; payload_len]),
        };
        let encoded = encode_bridge_frame(&BridgePacket::Audio(pkt.clone())).unwrap();
        assert_eq!(encoded[4], 2); // kind = AudioV2
        let decoded = BridgeAudioPacket::decode_body(
            twilight_bridge::BridgePacketKind::AudioV2,
            &encoded[5..],
        )
        .unwrap();
        assert_eq!(decoded, pkt);
    }

    // Oversized packet rejected
    let huge = BridgeAudioPacket {
        epoch: 1,
        generation: 1.0,
        sample_rate: 768_000,
        channels: 8,
        frames: 2049,
        credit: 3,
        wire_format: BridgeWireFormat::Float32Le,
        channel_mask: 0,
        is_v2: true,
        payload: Bytes::from(vec![0u8; 2049 * 8 * 4]),
    };
    assert!(2049 * 8 * 4 + 40 > BRIDGE_PACKET_LIMIT);
    assert!(encode_bridge_frame(&BridgePacket::Audio(huge)).is_err());
}

#[tokio::test]
async fn loopback_tls_bridge_pinning_auth_and_audio_streaming() {
    let identity = RemoteTlsIdentity::generate("Twilight Receiver Test").unwrap();
    let token = generate_bridge_token().unwrap();
    let sink = Arc::new(MockAudioSink::new(8192));

    let mut server = BridgeReceiverServer::start(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        identity,
        "Studio DAC",
        token.clone(),
        Arc::clone(&sink) as Arc<dyn BridgeReceiverSink>,
    )
    .await
    .unwrap();
    let uri = server.uri_for_host("127.0.0.1");

    // 1. Wrong fingerprint must fail TLS pinning.
    let mut bad_fp_uri = uri.clone();
    bad_fp_uri.fingerprint = "0".repeat(64);
    assert!(BridgeSender::connect(&bad_fp_uri, "BadPin").await.is_err());

    // 2. Wrong token must fail constant-time token verification.
    let mut bad_tok_uri = uri.clone();
    bad_tok_uri.token = "a".repeat(48);
    assert!(BridgeSender::connect(&bad_tok_uri, "BadTok").await.is_err());

    // 3. Valid connection negotiates pull credit, streams v1 PCM & v2 DSD64, clock-probe & timed RPC.
    let mut sender = BridgeSender::connect(&uri, "Living Room Core")
        .await
        .unwrap();
    assert_eq!(sender.peer_name(), "Studio DAC");
    assert!(sender.facts().clock.as_ref().is_some_and(|c| c.supported));

    let v1 = BridgeAudioPacket {
        epoch: 1,
        generation: 1.0,
        sample_rate: 48_000,
        channels: 2,
        frames: 512,
        credit: 0,
        wire_format: BridgeWireFormat::Float32Le,
        channel_mask: 0,
        is_v2: false,
        payload: Bytes::from(vec![0x11_u8; 512 * 2 * 4]),
    };
    sender.send_audio(v1.clone()).await.unwrap();

    let v2_dsd = BridgeAudioPacket {
        epoch: 1,
        generation: 2.0,
        sample_rate: 2_822_400,
        channels: 2,
        frames: 256,
        credit: 0,
        wire_format: BridgeWireFormat::DsdInt8Lsb1,
        channel_mask: 0,
        is_v2: true,
        payload: Bytes::from(vec![0x96_u8; 256 * 2]),
    };
    sender.send_audio(v2_dsd.clone()).await.unwrap();

    let sample = sender.ping_clock().await.unwrap();
    assert!(sample.core_recv_ms >= sample.core_send_ms);
    assert!(sample.receiver_send_ms >= sample.receiver_recv_ms);

    sender.prepare_timed(true).await.unwrap();
    sender.set_timed_correction(12.5, 1, 1).await.unwrap();
    sender
        .arm_timed(monotonic_ms() + 100.0, 1, 1, 0)
        .await
        .unwrap();

    tokio::time::sleep(Duration::from_millis(50)).await;
    {
        let pkts = sink.received_packets.lock();
        assert_eq!(pkts.len(), 2);
        assert_eq!(pkts[0].payload, v1.payload);
        assert_eq!(pkts[1].wire_format, BridgeWireFormat::DsdInt8Lsb1);
        assert_eq!(pkts[1].payload, v2_dsd.payload);
        assert_eq!(*sink.prepared_adaptive.lock(), Some((true, 48_000, 2)));
        assert!(sink.armed.lock().is_some());
        assert_eq!(*sink.corrections.lock(), vec![(12.5, 1)]);
    }

    sender.close().await;
    server.shutdown().await;
}

#[test]
fn native_engine_bridge_pull_and_receiver_clock_json_parity() {
    let engine = tae::Engine::new().unwrap();
    let pulled = BridgeEngineHost::pull_pcm_timeline(&engine, 512, 2, 16 * 1024).unwrap();
    assert!(pulled.is_none_or(|p| p.pcm_info.frames == 0));
    let _ = BridgeEngineHost::set_auto_mix_mode(&engine, "natural");

    // Verify exact `BridgeReceiver.cpp:382-422` JSON shape parses non-None `clock` + `timedStart`
    let cpp_json = r#"{
        "sampleRate": 176400,
        "channels": 2,
        "wireFormat": "dop-int24-le",
        "channelMask": 0,
        "actualChannelMask": 3,
        "bufferedFrames": 0,
        "capacityFrames": 176400,
        "prebufferFrames": 4410,
        "consumedFrames": 0,
        "underruns": 0,
        "started": false,
        "failed": false,
        "backend": "wasapi",
        "deviceName": "Mock WASAPI",
        "actualSampleRate": 176400,
        "actualBitDepth": 24,
        "actualChannels": 2,
        "actualOutputFormat": "dop-int24-le",
        "exclusive": true,
        "clock": {
            "supported": true,
            "valid": true,
            "running": true,
            "source": "wasapi-audio-clock",
            "streamGeneration": 4,
            "epoch": 2,
            "positionFrames": 88200,
            "sampledAtMs": 1234.5,
            "readAtMs": 1234.6,
            "sampleRate": 176400,
            "callbackRequestedFrames": 441
        },
        "timedStart": {
            "supported": true,
            "state": "prepared",
            "error": "",
            "ended": false,
            "targetAtMs": 0,
            "mediaFrame": 0,
            "deviceStartFrame": null,
            "deviceStartAtMs": null,
            "presentedMediaFrames": null
        },
        "adaptiveSupported": true,
        "adaptive": null
    }"#;
    let parsed: BridgeReceiverFacts = serde_json::from_str(cpp_json).unwrap();
    assert_eq!(parsed.wire_format, BridgeWireFormat::DopInt24Le);
    let clk = parsed.clock.as_ref().expect("BridgeOutputClock must parse");
    assert!(clk.supported && clk.valid && clk.running);
    assert_eq!(clk.source, "wasapi-audio-clock");
    assert_eq!(clk.stream_generation, 4);
    assert_eq!(clk.position_frames, 88_200);
    assert!((clk.sampled_at_ms - 1234.5).abs() < 1e-6);

    // If a WASAPI default output device is present on this runner, verify live DLL `facts()` deserialization!
    if let Ok(rx) = NativeBridgeReceiver::open_pcm("wasapi", "default", 48_000, 2) {
        let live_facts = rx
            .facts()
            .expect("TAE_GetBridgeReceiverInfo JSON must parse");
        assert!(
            live_facts.clock.is_some(),
            "live DLL must emit clock object"
        );
        assert!(live_facts.timed_start.is_some());
    }
}

#[test]
fn clock_monitor_envelope_ols_and_pi_controller_parity() {
    let mut mon = BridgeClockMonitor::new();
    let true_offset = 100.0_f64;

    // Reject RTT > 250ms
    assert!(
        mon.record_exchange(BridgeClockSample {
            core_send_ms: 0.0,
            receiver_recv_ms: 100.0,
            receiver_send_ms: 101.0,
            core_recv_ms: 300.0,
        })
        .is_none()
    );

    // Feed 10 low-RTT samples spanning 2.7s (step 300ms) -> locks low-RTT envelope OLS.
    for i in 0..10 {
        let t1 = f64::from(i) * 300.0;
        let t2 = t1 + true_offset + 0.15;
        let t3 = t2 + 0.05;
        let t4 = t1 + 0.35; // rtt = 0.30 ms
        mon.record_exchange(BridgeClockSample {
            core_send_ms: t1,
            receiver_recv_ms: t2,
            receiver_send_ms: t3,
            core_recv_ms: t4,
        })
        .unwrap();
    }

    let status = mon.status();
    assert!(status.valid);
    assert!(status.locked);
    assert!((status.offset_ms - true_offset).abs() < 0.2);

    // Feed device clock showing +50 ppm linear drift across 5 seconds.
    for i in 0_u32..=10 {
        let core_t = 3_000.0 + f64::from(i) * 500.0;
        let rx_host = core_t + true_offset;
        let drift_frames = (f64::from(i) * 24_000.0) * 50e-6;
        let pos_frames = u64::from(i) * 24_000 + drift_frames.round() as u64;
        mon.record_device_clock(&BridgeOutputClock {
            supported: true,
            valid: true,
            running: true,
            source: "wasapi-audio-clock".into(),
            stream_generation: 1,
            epoch: 1,
            position_frames: pos_frames,
            sampled_at_ms: rx_host,
            read_at_ms: rx_host,
            sample_rate: 48_000,
            callback_requested_frames: 480,
        });
    }
    assert!(
        (mon.device_core_drift_ppm() - 50.0).abs() < 2.0,
        "expected ~+50 ppm drift, got {}",
        mon.device_core_drift_ppm()
    );

    // Inject >2% discontinuity jump -> triggers drift reset cleanly.
    mon.record_device_clock(&BridgeOutputClock {
        supported: true,
        valid: true,
        running: true,
        source: "wasapi-audio-clock".into(),
        stream_generation: 1,
        epoch: 1,
        position_frames: 999_999,
        sampled_at_ms: 8_500.0 + true_offset,
        read_at_ms: 8_500.0 + true_offset,
        sample_rate: 48_000,
        callback_requested_frames: 480,
    });
    assert_eq!(mon.status().drift_resets, 1);

    // Closed-loop PI controller checks
    let mut ctrl = BridgeTimelineController::new(48_000);
    // Large excursion -> RearmRequired
    assert!(matches!(
        ctrl.update(55.0, 1.0, 48_000, 1_000.0),
        SyncCorrectionAction::RearmRequired { .. }
    ));

    // Normal error -> slew rate limited (+- 40 ppm/s * 0.1s = 4 ppm/step)
    let act = ctrl.update(6.0, 0.2, 48_000, 1_100.0);
    match act {
        SyncCorrectionAction::ApplyPpm { ppm } => {
            assert!(
                ppm > 0.0 && ppm <= 4.01,
                "expected slew-limited ppm <= 4.0, got {ppm}"
            );
        }
        other => panic!("expected ApplyPpm, got {other:?}"),
    }

    // Seed preservation across gapless cuts
    let seed = ctrl.export_seed();
    let mut next_ctrl = BridgeTimelineController::new(48_000);
    next_ctrl.import_seed(&seed);
    assert!(next_ctrl.status(true, seed.last_commanded_ppm).locked);
}

struct MockSyncMember {
    zone_id: String,
    downstream_delay_ms: f64,
    dsp_delay_ms: f64,
    prepared: Arc<Mutex<bool>>,
    armed_start_ms: Arc<Mutex<Option<f64>>>,
    paused: Arc<Mutex<bool>>,
    corrections: Arc<Mutex<Vec<f64>>>,
    bound_plan: Arc<Mutex<Option<BridgeAutoMixPlan>>>,
    submitted_plan: Arc<Mutex<Option<BridgeAutoMixPlan>>>,
    injected_skew_ms: Arc<Mutex<f64>>,
    base_time_ms: Arc<Mutex<Option<f64>>>,
}

impl MockSyncMember {
    fn new(zone_id: &str, downstream_delay_ms: f64, dsp_delay_ms: f64) -> Self {
        Self {
            zone_id: zone_id.to_string(),
            downstream_delay_ms,
            dsp_delay_ms,
            prepared: Arc::new(Mutex::new(false)),
            armed_start_ms: Arc::new(Mutex::new(None)),
            paused: Arc::new(Mutex::new(false)),
            corrections: Arc::new(Mutex::new(Vec::new())),
            bound_plan: Arc::new(Mutex::new(None)),
            submitted_plan: Arc::new(Mutex::new(None)),
            injected_skew_ms: Arc::new(Mutex::new(0.0)),
            base_time_ms: Arc::new(Mutex::new(None)),
        }
    }
}

impl SyncGroupMemberOutput for MockSyncMember {
    fn zone_id(&self) -> &str {
        &self.zone_id
    }

    fn downstream_delay_ms(&self) -> f64 {
        self.downstream_delay_ms
    }

    fn prepare_timed(
        &self,
        _sample_rate: u32,
        _channels: u32,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let prep = Arc::clone(&self.prepared);
        Box::pin(async move {
            *prep.lock() = true;
            Ok(())
        })
    }

    fn observe(
        &self,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<MemberObservation>> {
        let ready = *self.prepared.lock();
        let dsp_delay_ms = self.dsp_delay_ms;
        let start = *self.armed_start_ms.lock();
        let skew = *self.injected_skew_ms.lock();
        let mut base = self.base_time_ms.lock();
        let now = monotonic_ms();
        let dev_start = start.map(|s| {
            let b = *base.get_or_insert(now);
            let _ = b;
            s + skew
        });
        let presented = start.map(|_| 4_800.0);
        Box::pin(async move {
            Ok(MemberObservation {
                drained:false,
                ready,
                failed: false,
                error: None,
                dsp_delay_ms,
                sample_rate: 48_000,
                generation: 1,
                presented_media_frames: presented,
                device_start_at_ms: dev_start,
                output_clock: None,
                effective_ppm: 0.0,
                uncertainty_ms: 0.1,
                timeline: Some(BridgeSourceTimeline {
                    generation: 1,
                    frames: 96_000,
                    sample_rate: 48_000,
                    position_frames: 4_800,
                    transition_frame: 0,
                    transition_serial: 0,
                    entry_id: "track-1".into(),
                    advance_ready: false,
                    epoch: 1,
                }),
            })
        })
    }

    fn arm_timed(
        &self,
        start_at_local_ms: f64,
        _expected_generation: u64,
        _media_frame: u64,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let armed = Arc::clone(&self.armed_start_ms);
        Box::pin(async move {
            *armed.lock() = Some(start_at_local_ms);
            Ok(())
        })
    }

    fn set_timed_correction(
        &self,
        ppm: f64,
        _expected_generation: u64,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let c = Arc::clone(&self.corrections);
        Box::pin(async move {
            c.lock().push(ppm);
            Ok(())
        })
    }

    fn pause(&self) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let p = Arc::clone(&self.paused);
        Box::pin(async move {
            *p.lock() = true;
            Ok(())
        })
    }

    fn select_automix(
        &self,
        current_entry_id: &str,
        next_entry_id: &str,
        mode: &str,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<Option<BridgeAutoMixPlan>>>
    {
        let plan = BridgeAutoMixPlan {
            version: 1,
            rule_version: "twilight-rules-5".into(),
            mode: mode.to_string(),
            sample_rate: 48_000,
            channels: 2,
            current_identity: "cur-id".into(),
            next_identity: "nxt-id".into(),
            current_entry_id: current_entry_id.to_string(),
            next_entry_id: next_entry_id.to_string(),
            current_source_start_seconds: 180.0,
            current_source_end_seconds: 185.0,
            next_source_start_seconds: 0.0,
            next_source_end_seconds: 5.0,
            current_start_frame: 8_640_000.0,
            current_end_frame: 8_880_000.0,
            next_start_frame: 0.0,
            next_end_frame: 240_000.0,
            output_frames: 240_000.0,
            current_rate: 1.0,
            next_rate: 1.02,
            next_gain: 0.95,
            effect: 1,
            kind: 2,
            bpm: 120.0,
            confidence: 0.9,
            score: 0.85,
            low_clash: 0.1,
            vocal_clash: 0.05,
        };
        Box::pin(async move { Ok(Some(plan)) })
    }

    fn bind_automix_selection(
        &self,
        plan: &BridgeAutoMixPlan,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let b = Arc::clone(&self.bound_plan);
        let plan = plan.clone();
        Box::pin(async move {
            *b.lock() = Some(plan);
            Ok(())
        })
    }

    fn submit_automix(
        &self,
        plan: &BridgeAutoMixPlan,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let s = Arc::clone(&self.submitted_plan);
        let plan = plan.clone();
        Box::pin(async move {
            *s.lock() = Some(plan);
            Ok(())
        })
    }
}

#[tokio::test]
async fn sync_group_catalog_latency_compensation_skew_guard_and_automix() {
    // 1. Persistent GroupCatalog v1 atomic roundtrip
    let tmp = tempfile::tempdir().unwrap();
    let cat_path = tmp.path().join("audio-sync-groups.json");
    let group_id = format!("group-{}", uuid::Uuid::new_v4());
    assert!(valid_sync_group_id(&group_id));

    let mut catalog = GroupCatalog::new();
    catalog
        .upsert(SyncGroupDescriptor {
            id: group_id.clone(),
            name: "Whole Home".into(),
            members: vec![
                SyncGroupMember {
                    zone_id: "zone-a".into(),
                    downstream_delay_ms: 10.0,
                },
                SyncGroupMember {
                    zone_id: "zone-b".into(),
                    downstream_delay_ms: 45.0,
                },
            ],
            auto_mix_mode: Some(tae::AutoMixMode::SmartTransition),
        })
        .unwrap();
    catalog.save_atomic(&cat_path).unwrap();
    let loaded = GroupCatalog::load_or_empty(&cat_path).unwrap();
    assert_eq!(loaded, catalog);

    // 2. Latency-compensated coordinated startup (D_a = 10 + 15 = 25ms, D_b = 45 + 30 = 75ms)
    let m_a = Arc::new(MockSyncMember::new("zone-a", 10.0, 15.0));
    let m_b = Arc::new(MockSyncMember::new("zone-b", 45.0, 30.0));
    let mut engine = SyncGroupEngine::new(
        vec![
            Arc::clone(&m_a) as Arc<dyn SyncGroupMemberOutput>,
            Arc::clone(&m_b) as Arc<dyn SyncGroupMemberOutput>,
        ],
        48_000,
    )
    .unwrap();

    let state = engine.start_coordinated(0).await.unwrap();
    assert_eq!(state.phase, SyncGroupPhase::Playing);
    let start_a = state.members[0].start_at_core_ms.unwrap();
    let start_b = state.members[1].start_at_core_ms.unwrap();
    // Member B has 50ms larger total delay -> must start 50ms earlier than member A.
    assert!(((start_a - start_b) - 50.0).abs() < 1e-6);

    // 3. 2-Phase collective AutoMix + quadratic frame formula check
    let plan = engine
        .run_collective_automix("entry-1", "entry-2", "dj")
        .await
        .unwrap()
        .unwrap();
    assert!(m_b.bound_plan.lock().is_some());
    assert!(m_a.submitted_plan.lock().is_some());
    assert!(m_b.submitted_plan.lock().is_some());
    assert_eq!(
        bridge_auto_mix_source_frame(&plan, 1, 0.0),
        plan.next_start_frame
    );
    assert_eq!(
        bridge_auto_mix_source_frame(&plan, 1, plan.output_frames),
        plan.next_end_frame
    );
    // At 80% mark, next deck is strictly at hold boundary: start + 0.8 * output_frames * nextRate
    let mid_frame = bridge_auto_mix_source_frame(&plan, 1, plan.output_frames * 0.8);
    assert!((mid_frame - plan.output_frames * 0.8 * plan.next_rate).abs() < 1e-4);

    // 4. Persistent > 1.0ms skew for >= 500ms triggers emergency group pause
    *m_b.injected_skew_ms.lock() = 4.0;
    let base = monotonic_ms();
    assert!(engine.tick(base).await.is_ok()); // skew starts at t = 0
    assert!(engine.tick(base + 300.0).await.is_ok()); // < 500ms still holding
    assert!(engine.tick(base + 550.0).await.is_err()); // >= 500ms trips pause!
    assert_eq!(engine.state().phase, SyncGroupPhase::Failed);
    assert!(*m_a.paused.lock());
    assert!(*m_b.paused.lock());
}

#[tokio::test]
async fn ssdp_dlna_loopback_and_chromecast_protobuf_tls_loopback() {
    // 1. SSDP + UPnP XML + SOAP time/DIDL parsing
    let msearch = String::from_utf8(build_ssdp_msearch(
        "urn:schemas-upnp-org:device:MediaRenderer:1",
        2,
    ))
    .unwrap();
    assert!(msearch.contains("239.255.255.250:1900"));
    assert_eq!(format_upnp_time(3723.5), "1:02:03.5");
    assert_eq!(parse_upnp_time("1:02:03.5"), Some(3723.5));

    let didl = build_didl_lite_metadata(
        "A & B",
        Some("Artist <1>"),
        Some("Album"),
        "http://192.168.1.10:8080/media/tok",
        Some("audio/flac"),
    );
    assert!(didl.contains("A &amp; B"));
    assert!(didl.contains("Artist &lt;1&gt;"));

    let ssdp_raw = "HTTP/1.1 200 OK\r\nLOCATION: http://127.0.0.1:4000/desc.xml\r\nUSN: uuid:dlna-1\r\nST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";
    let ssdp = parse_ssdp_response(ssdp_raw).unwrap();
    assert_eq!(ssdp.usn, "uuid:dlna-1");

    // 2. Mock HTTP DLNA MediaRenderer loopback server
    let dlna_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dlna_addr = dlna_listener.local_addr().unwrap();
    let seen_actions = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_actions_bg = Arc::clone(&seen_actions);
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = dlna_listener.accept().await {
            let mut buf = [0u8; 8192];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let (status, body, ct) = if req.starts_with("GET /desc.xml") {
                (
                    200,
                    format!(
                        "<root><URLBase>http://{dlna_addr}</URLBase><device>\
                         <friendlyName>HiFi Renderer</friendlyName><manufacturer>Acme</manufacturer><modelName>DAC-1</modelName>\
                         <serviceList>\
                         <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/ctl/av</controlURL></service>\
                         <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/ctl/rc</controlURL></service>\
                         </serviceList></device></root>"
                    ),
                    "text/xml",
                )
            } else {
                for line in req.lines() {
                    if line.to_ascii_lowercase().starts_with("soapaction:") {
                        seen_actions_bg.lock().push(line.to_string());
                    }
                }
                let xml = if req.contains("GetTransportInfo") {
                    "<u:GetTransportInfoResponse><CurrentTransportState>PLAYING</CurrentTransportState></u:GetTransportInfoResponse>"
                } else if req.contains("GetPositionInfo") {
                    "<u:GetPositionInfoResponse><RelTime>0:00:42</RelTime><TrackDuration>0:03:20</TrackDuration></u:GetPositionInfoResponse>"
                } else {
                    "<s:Envelope><s:Body/></s:Envelope>"
                };
                (200, xml.to_string(), "text/xml")
            };
            let resp = format!(
                "HTTP/1.1 {status} OK\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let dlna = DlnaClient::new();
    let dev = dlna
        .fetch_device_description(&format!("http://{dlna_addr}/desc.xml"), "uuid:dlna-1")
        .await
        .unwrap();
    assert_eq!(dev.friendly_name, "HiFi Renderer");
    let upnp = parse_upnp_device_description(
        &format!("<root><URLBase>http://{dlna_addr}</URLBase><device><friendlyName>X</friendlyName></device></root>"),
        &format!("http://{dlna_addr}/desc.xml"),
    )
    .unwrap();
    assert_eq!(upnp.friendly_name, "X");

    dlna.load_and_play(
        &dev,
        "http://127.0.0.1:9999/media/abc",
        "Track",
        Some("Artist"),
        None,
        Some("audio/flac"),
    )
    .await
    .unwrap();
    dlna.seek(&dev, 42.0).await.unwrap();
    dlna.set_volume(&dev, 0.75).await.unwrap();
    let pstate = dlna.get_playback_state(&dev).await.unwrap();
    assert_eq!(pstate.state, "PLAYING");
    assert_eq!(pstate.position_seconds, 42.0);
    assert_eq!(pstate.duration_seconds, 200.0);
    assert!(!pstate.ended);
    dlna.stop(&dev).await.unwrap();

    // 3. mDNS builder/parser roundtrip for both _twilight-core and CastMessage protobuf
    let query = build_mdns_ptr_query("_googlecast._tcp.local");
    assert!(query.len() > 16);
    let _ = parse_mdns_cast_response(&query, "127.0.0.1");

    let core_pkt = build_twilight_core_mdns_response(
        "srv-12345678",
        "Desk Core",
        9443,
        "approval-v2",
        Ipv4Addr::new(192, 168, 1, 50),
    );
    let parsed_cores = parse_mdns_core_response(&core_pkt, "192.168.1.50");
    assert_eq!(parsed_cores.len(), 1);
    assert_eq!(parsed_cores[0].port, 9443);
    assert_eq!(parsed_cores[0].pairing_mode, "approval-v2");
    assert!(parsed_cores[0].bridge_enabled);

    let cast_msg = CastMessage {
        source_id: "sender-0".into(),
        destination_id: "receiver-0".into(),
        namespace: "urn:x-cast:com.google.cast.receiver".into(),
        payload_utf8: r#"{"type":"GET_STATUS","requestId":1}"#.into(),
    };
    let wire = encode_cast_message(&cast_msg);
    assert_eq!(decode_cast_message(&wire).unwrap(), cast_msg);

    // 4. Live loopback TLS mock Chromecast :8009 server
    let cast_id = RemoteTlsIdentity::generate("Mock Chromecast").unwrap();
    let cast_acceptor = TlsAcceptor::from(cast_id.server_config().unwrap());
    let cast_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cast_port = cast_listener.local_addr().unwrap().port();
    let cast_stopped_sid = Arc::new(Mutex::new(None::<String>));
    let stopped_sid_bg = Arc::clone(&cast_stopped_sid);

    tokio::spawn(async move {
        if let Ok((tcp, _)) = cast_listener.accept().await {
            let mut tls = cast_acceptor.accept(tcp).await.unwrap();
            let mut len_buf = [0u8; 4];
            while tls.read_exact(&mut len_buf).await.is_ok() {
                let len = u32::from_be_bytes(len_buf) as usize;
                let mut body = vec![0u8; len];
                if tls.read_exact(&mut body).await.is_err() {
                    break;
                }
                let msg = decode_cast_message(&body).unwrap();
                let val: serde_json::Value = serde_json::from_str(&msg.payload_utf8).unwrap();
                let typ = val["type"].as_str().unwrap_or("");
                let req_id = val["requestId"].as_u64().unwrap_or(0);
                let reply_payload = match typ {
                    "PING" => Some((msg.namespace.clone(), serde_json::json!({ "type": "PONG" }))),
                    "LAUNCH" => {
                        assert_eq!(val["appId"], CAST_DEFAULT_RECEIVER_APP_ID);
                        Some((
                            msg.namespace.clone(),
                            serde_json::json!({
                                "type": "RECEIVER_STATUS",
                                "requestId": req_id,
                                "status": {
                                    "applications": [{
                                        "appId": CAST_DEFAULT_RECEIVER_APP_ID,
                                        "sessionId": "cast-sess-42",
                                        "transportId": "web-transport-7"
                                    }]
                                }
                            }),
                        ))
                    }
                    "LOAD" | "PLAY" | "PAUSE" | "SEEK" | "GET_STATUS" => Some((
                        msg.namespace.clone(),
                        serde_json::json!({
                            "type": "MEDIA_STATUS",
                            "requestId": req_id,
                            "status": [{
                                "mediaSessionId": 77,
                                "playerState": "PLAYING"
                            }]
                        }),
                    )),
                    "STOP" => {
                        *stopped_sid_bg.lock() = val["sessionId"].as_str().map(String::from);
                        Some((
                            msg.namespace.clone(),
                            serde_json::json!({ "type": "RECEIVER_STATUS", "requestId": req_id }),
                        ))
                    }
                    _ => None,
                };
                if let Some((ns, payload)) = reply_payload {
                    let reply = encode_cast_message(&CastMessage {
                        source_id: msg.destination_id,
                        destination_id: msg.source_id,
                        namespace: ns,
                        payload_utf8: serde_json::to_string(&payload).unwrap(),
                    });
                    let _ = tls.write_all(&(reply.len() as u32).to_be_bytes()).await;
                    let _ = tls.write_all(&reply).await;
                    let _ = tls.flush().await;
                }
            }
        }
    });

    let mut cast = ChromecastClient::connect("127.0.0.1", cast_port)
        .await
        .unwrap();
    let (tid, sid) = cast.launch_default_receiver().await.unwrap();
    assert_eq!(tid, "web-transport-7");
    assert_eq!(sid, "cast-sess-42");
    cast.load_media(
        "http://127.0.0.1:9999/media/tok",
        "audio/flac",
        "Song",
        "Art",
        "Alb",
    )
    .await
    .unwrap();
    cast.pause().await.unwrap();
    cast.play().await.unwrap();
    cast.seek(15.5).await.unwrap();
    cast.set_volume(0.6).await.unwrap();
    cast.close().await;
    assert_eq!(cast_stopped_sid.lock().as_deref(), Some("cast-sess-42"));
}

#[tokio::test]
async fn lan_remote_dual_protocol_pairing_media_range_and_ip_filter() {
    // 1. RFC1918 / Loopback / ULA IP filter checks
    assert!(is_private_or_local_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
    assert!(is_private_or_local_ip(IpAddr::V4(Ipv4Addr::new(
        10, 0, 1, 2
    ))));
    assert!(is_private_or_local_ip(IpAddr::V4(Ipv4Addr::new(
        172, 16, 0, 1
    ))));
    assert!(is_private_or_local_ip(IpAddr::V4(Ipv4Addr::new(
        172, 31, 255, 254
    ))));
    assert!(is_private_or_local_ip(IpAddr::V4(Ipv4Addr::new(
        192, 168, 1, 99
    ))));
    assert!(is_private_or_local_ip_str("fd12:3456:789a::1"));
    assert!(is_private_or_local_ip_str("::ffff:192.168.0.5"));
    assert!(!is_private_or_local_ip(IpAddr::V4(Ipv4Addr::new(
        8, 8, 8, 8
    ))));
    assert!(!is_private_or_local_ip(IpAddr::V4(Ipv4Addr::new(
        172, 32, 0, 1
    ))));
    assert!(!is_private_or_local_ip(IpAddr::V6(Ipv6Addr::new(
        0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888
    ))));

    assert_eq!(parse_byte_range("bytes=0-9", 100), Some((0, 9)));
    assert_eq!(parse_byte_range("bytes=-10", 100), Some((90, 99)));
    assert_eq!(parse_byte_range("bytes=101-105", 100), None);

    // 2. Start dual-protocol server on 127.0.0.1:0 with TLS + trust store
    let tmp = tempfile::tempdir().unwrap();
    let media_file = tmp.path().join("track.flac");
    std::fs::write(&media_file, b"0123456789abcdef").unwrap();
    let trust_path = tmp.path().join("trusted-devices.json");
    let identity = RemoteTlsIdentity::generate("Twilight Core Remote").unwrap();
    let fp = identity.fingerprint.clone();

    let mut server = RemoteHttpServer::start(RemoteHttpServerConfig {
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        server_name: "Twilight Core".into(),
        mode: RemoteServerMode::Full,
        tls: Some(identity),
        trust_store_path: Some(trust_path.clone()),
        static_root: None,
        initial_pin: Some("123456".into()),
    })
    .await
    .unwrap();
    let port = server.local_addr().port();

    let last_cmd = Arc::new(Mutex::new(None::<PlayerRemoteCommand>));
    let last_cmd_cb = Arc::clone(&last_cmd);
    server.set_command_handler(Arc::new(move |cmd| {
        let out = Arc::clone(&last_cmd_cb);
        Box::pin(async move {
            *out.lock() = Some(cmd);
            Ok(())
        })
    }));
    server.set_core_rpc_handler(Arc::new(|env, principal, encrypted| {
        Box::pin(async move {
            Ok(serde_json::json!({
                "requestId": env["requestId"],
                "ok": true,
                "principal": principal,
                "encrypted": encrypted
            }))
        })
    }));

    // 3. Plain HTTP flow on port: /api/status, /api/pair wrong PIN rate limit, valid PIN, /api/command, and /media/{token} 206 Range
    let http = reqwest::Client::new();
    let base_http = format!("http://127.0.0.1:{port}");
    let status_json: serde_json::Value = http
        .get(format!("{base_http}/api/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status_json["pairingMode"], "approval-v2");
    assert_eq!(status_json["tls"], true);

    // Plain HTTP pairing request must be blocked with 403 tls_required
    let plain_req = http
        .post(format!("{base_http}/api/pair/requests"))
        .json(&serde_json::json!({ "deviceName": "Phone" }))
        .send()
        .await
        .unwrap();
    assert_eq!(plain_req.status().as_u16(), 403);

    // Web PIN login
    let pair_resp: serde_json::Value = http
        .post(format!("{base_http}/api/pair"))
        .json(&serde_json::json!({ "pin": "123456" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let web_tok = pair_resp["token"].as_str().unwrap().to_string();

    let cmd_res = http
        .post(format!("{base_http}/api/command"))
        .bearer_auth(&web_tok)
        .json(&serde_json::json!({ "action": "seek", "positionSeconds": 33.5 }))
        .send()
        .await
        .unwrap();
    assert_eq!(cmd_res.status().as_u16(), 200);
    assert_eq!(
        *last_cmd.lock(),
        Some(PlayerRemoteCommand::Seek {
            position_seconds: 33.5
        })
    );

    // Phone stream grant with ETag & byte range -> mutating file returns 409 source_changed
    let ver = file_source_version(&std::fs::metadata(&media_file).unwrap());
    let media_tok = server
        .media_grants()
        .issue_phone_stream(
            &media_file,
            "dev-1".into(),
            ver.clone(),
            Some("audio/flac".into()),
        )
        .unwrap();
    let media_resp = http
        .get(format!("{base_http}/media/{media_tok}"))
        .bearer_auth(&web_tok)
        .send()
        .await
        .unwrap();
    assert_eq!(media_resp.status().as_u16(), 401); // wrong principal

    // Issue normal cast media grant for HTTP range read
    let cast_tok = server
        .media_grants()
        .issue_file(&media_file, Some("audio/flac".into()), Some("Track".into()))
        .unwrap();
    let range_resp = http
        .get(format!("{base_http}/media/{cast_tok}"))
        .header("range", "bytes=4-7")
        .send()
        .await
        .unwrap();
    assert_eq!(range_resp.status().as_u16(), 206);
    assert_eq!(range_resp.bytes().await.unwrap().as_ref(), b"4567");

    // 4. TLS approval-v2 commit-reveal pairing on the EXACT SAME port via pinned TLS!
    let phone_nonce = "phone-secret-nonce-abc123";
    let commitment = URL_SAFE_NO_PAD.encode(Sha256::digest(phone_nonce.as_bytes()));
    let ticket: serde_json::Value = tls_http_post_json(
        port,
        &fp,
        "/api/pair/requests",
        None,
        &serde_json::json!({
            "deviceName": "XOS Phone",
            "commitment": commitment
        }),
    )
    .await;
    let request_id = ticket["requestId"].as_str().unwrap().to_string();
    let claim_secret = ticket["claimSecret"].as_str().unwrap().to_string();
    let server_nonce = ticket["serverNonce"].as_str().unwrap().to_string();
    let expected_code = remote_pairing_code(&fp, phone_nonce, &server_nonce);

    // Reveal phone nonce -> desktop sees matching 6-digit code
    let _reveal: serde_json::Value = tls_http_post_json(
        port,
        &fp,
        "/api/pair/reveal",
        None,
        &serde_json::json!({
            "requestId": request_id,
            "claimSecret": claim_secret,
            "nonce": phone_nonce
        }),
    )
    .await;
    let pending = server.pairing().pending_requests();
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending[0].verification_code.as_deref(),
        Some(expected_code.as_str())
    );

    // Desktop approves -> mobile claims 32-byte token -> trusted device persisted to disk -> calls /api/core/rpc over TLS!
    assert!(server.decide_pairing(&request_id, true));
    let claimed: serde_json::Value = tls_http_post_json(
        port,
        &fp,
        "/api/pair/claim",
        None,
        &serde_json::json!({
            "requestId": request_id,
            "claimSecret": claim_secret
        }),
    )
    .await;
    let mobile_token = claimed["token"].as_str().unwrap().to_string();
    assert!(trust_path.exists());

    let rpc_reply: serde_json::Value = tls_http_post_json(
        port,
        &fp,
        "/api/core/rpc",
        Some(&mobile_token),
        &serde_json::json!({
            "requestId": "rpc-1",
            "name": "playback.state"
        }),
    )
    .await;
    assert_eq!(rpc_reply["ok"], true);
    assert_eq!(rpc_reply["encrypted"], true);
    assert_eq!(rpc_reply["principal"].as_str(), Some(request_id.as_str()));

    // Verify phone-stream ETag mutating check over TLS
    let e_phone_tok = server
        .media_grants()
        .issue_phone_stream(
            &media_file,
            request_id.clone(),
            ver,
            Some("audio/flac".into()),
        )
        .unwrap();
    let ok_phone_status = tls_http_get_status(
        port,
        &fp,
        &format!("/media/{e_phone_tok}"),
        Some(&mobile_token),
        Some("bytes=0-3"),
    )
    .await;
    assert_eq!(ok_phone_status, 206);
    std::fs::write(&media_file, b"mutated-file-bytes-longer").unwrap();
    let changed_status = tls_http_get_status(
        port,
        &fp,
        &format!("/media/{e_phone_tok}"),
        Some(&mobile_token),
        Some("bytes=0-3"),
    )
    .await;
    assert_eq!(changed_status, 409);

    // Verify forget revokes mobile token cleanly
    let _forget: serde_json::Value = tls_http_post_json(
        port,
        &fp,
        "/api/pair/forget",
        Some(&mobile_token),
        &serde_json::json!({}),
    )
    .await;
    assert!(server.pairing().trusted_devices().is_empty());

    // Verify 8-client SSE cap (9th rejected with 429 too_many_event_connections)
    let mut sse_streams = Vec::new();
    for _ in 0..8 {
        let mut s = TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        let req = format!(
            "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {web_tok}\r\n\r\n"
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut peek_hdr = vec![0u8; 256];
        let n = s.read(&mut peek_hdr).await.unwrap();
        let hdr_str = String::from_utf8_lossy(&peek_hdr[..n]);
        assert!(
            hdr_str.contains("200 OK"),
            "expected SSE 200 OK, got {hdr_str}"
        );
        sse_streams.push(s);
    }
    let ninth = http
        .get(format!("{base_http}/api/events"))
        .bearer_auth(&web_tok)
        .send()
        .await
        .unwrap();
    assert_eq!(ninth.status().as_u16(), 429);
    drop(sse_streams);

    // Verify 60/min command rate limiter rejects excessive bursts (1 seek + 1 core rpc already consumed -> 58 remaining)
    for _ in 0..58 {
        let ok = http
            .post(format!("{base_http}/api/command"))
            .bearer_auth(&web_tok)
            .json(&serde_json::json!({ "action": "playPause" }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status().as_u16(), 200);
    }
    let blocked = http
        .post(format!("{base_http}/api/command"))
        .bearer_auth(&web_tok)
        .json(&serde_json::json!({ "action": "playPause" }))
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status().as_u16(), 429);

    // Verify 8-attempt PIN pairing rate limiter cleanly enforces lockout on 9th try
    for _ in 0..7 {
        let r = http
            .post(format!("{base_http}/api/pair"))
            .json(&serde_json::json!({ "pin": "000000" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 401);
    }
    let lockout: serde_json::Value = http
        .post(format!("{base_http}/api/pair"))
        .json(&serde_json::json!({ "pin": "123456" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(lockout["error"], "too_many_pair_attempts");

    server.shutdown().await;
}

async fn tls_http_post_json(
    port: u16,
    fp: &str,
    path: &str,
    bearer: Option<&str>,
    body: &serde_json::Value,
) -> serde_json::Value {
    let cfg = pinned_client_config(fp).unwrap();
    let connector = TlsConnector::from(cfg);
    let tcp = TcpStream::connect(format!("127.0.0.1:{port}"))
        .await
        .unwrap();
    let sni = ServerName::try_from("localhost").unwrap();
    let mut tls = connector.connect(sni, tcp).await.unwrap();

    let payload = serde_json::to_vec(body).unwrap();
    let auth = bearer
        .map(|b| format!("Authorization: Bearer {b}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    tls.write_all(req.as_bytes()).await.unwrap();
    tls.write_all(&payload).await.unwrap();
    tls.flush().await.unwrap();

    let mut raw = Vec::new();
    tls.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8(raw).unwrap();
    let (_, json_body) = text.split_once("\r\n\r\n").unwrap();
    serde_json::from_str(json_body).unwrap()
}

async fn tls_http_get_status(
    port: u16,
    fp: &str,
    path: &str,
    bearer: Option<&str>,
    range: Option<&str>,
) -> u16 {
    let cfg = pinned_client_config(fp).unwrap();
    let connector = TlsConnector::from(cfg);
    let tcp = TcpStream::connect(format!("127.0.0.1:{port}"))
        .await
        .unwrap();
    let sni = ServerName::try_from("localhost").unwrap();
    let mut tls = connector.connect(sni, tcp).await.unwrap();

    let auth = bearer
        .map(|b| format!("Authorization: Bearer {b}\r\n"))
        .unwrap_or_default();
    let rng = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}{rng}Connection: close\r\n\r\n"
    );
    tls.write_all(req.as_bytes()).await.unwrap();
    tls.flush().await.unwrap();

    let mut raw = Vec::new();
    tls.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw);
    let status_line = text.lines().next().unwrap_or("");
    status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

struct ConfigurableSyncMember {
    zone_id: String,
    sample_rate: u32,
    downstream_delay_ms: f64,
    dsp_delay_ms: f64,
    prepared: Arc<Mutex<bool>>,
    armed_start_ms: Arc<Mutex<Option<f64>>>,
    armed_media_frame: Arc<Mutex<Option<u64>>>,
    paused: Arc<Mutex<bool>>,
    cancel_automix_calls: Arc<Mutex<usize>>,
    presented_frames: Arc<Mutex<Option<f64>>>,
    timeline: Arc<Mutex<BridgeSourceTimeline>>,
    fail_bind: Arc<Mutex<bool>>,
    fail_prepare: Arc<Mutex<bool>>,
    fail_submit: Arc<Mutex<bool>>,
    override_next_entry: Arc<Mutex<Option<String>>>,
}

impl ConfigurableSyncMember {
    fn new(zone_id: &str, sample_rate: u32, downstream_delay_ms: f64, dsp_delay_ms: f64) -> Self {
        Self {
            zone_id: zone_id.to_string(),
            sample_rate,
            downstream_delay_ms,
            dsp_delay_ms,
            prepared: Arc::new(Mutex::new(false)),
            armed_start_ms: Arc::new(Mutex::new(None)),
            armed_media_frame: Arc::new(Mutex::new(None)),
            paused: Arc::new(Mutex::new(false)),
            cancel_automix_calls: Arc::new(Mutex::new(0)),
            presented_frames: Arc::new(Mutex::new(None)),
            timeline: Arc::new(Mutex::new(BridgeSourceTimeline {
                generation: 1,
                frames: 9_600_000,
                sample_rate,
                position_frames: 0,
                transition_frame: 0,
                transition_serial: 0,
                entry_id: "entry-1".into(),
                advance_ready: false,
                epoch: 1,
            })),
            fail_bind: Arc::new(Mutex::new(false)),
            fail_prepare: Arc::new(Mutex::new(false)),
            fail_submit: Arc::new(Mutex::new(false)),
            override_next_entry: Arc::new(Mutex::new(None)),
        }
    }
}

impl SyncGroupMemberOutput for ConfigurableSyncMember {
    fn zone_id(&self) -> &str {
        &self.zone_id
    }

    fn downstream_delay_ms(&self) -> f64 {
        self.downstream_delay_ms
    }

    fn prepare_timed(
        &self,
        _sample_rate: u32,
        _channels: u32,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let prep = Arc::clone(&self.prepared);
        Box::pin(async move {
            *prep.lock() = true;
            Ok(())
        })
    }

    fn observe(
        &self,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<MemberObservation>> {
        let ready = *self.prepared.lock();
        let dsp_delay_ms = self.dsp_delay_ms;
        let sample_rate = self.sample_rate;
        let dev_start = *self.armed_start_ms.lock();
        let presented = (*self.presented_frames.lock()).or_else(|| dev_start.map(|_| 0.0));
        let tl = self.timeline.lock().clone();
        Box::pin(async move {
            Ok(MemberObservation {
                drained: false,
                ready,
                failed: false,
                error: None,
                dsp_delay_ms,
                sample_rate,
                generation: 1,
                presented_media_frames: presented,
                device_start_at_ms: dev_start,
                output_clock: None,
                effective_ppm: 0.0,
                uncertainty_ms: 0.1,
                timeline: Some(tl),
            })
        })
    }

    fn arm_timed(
        &self,
        start_at_local_ms: f64,
        _expected_generation: u64,
        media_frame: u64,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let armed = Arc::clone(&self.armed_start_ms);
        let mf = Arc::clone(&self.armed_media_frame);
        Box::pin(async move {
            *armed.lock() = Some(start_at_local_ms);
            *mf.lock() = Some(media_frame);
            Ok(())
        })
    }

    fn set_timed_correction(
        &self,
        _ppm: f64,
        _expected_generation: u64,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        Box::pin(async { Ok(()) })
    }

    fn pause(&self) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let p = Arc::clone(&self.paused);
        Box::pin(async move {
            *p.lock() = true;
            Ok(())
        })
    }

    fn select_automix(
        &self,
        current_entry_id: &str,
        next_entry_id: &str,
        mode: &str,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<Option<BridgeAutoMixPlan>>>
    {
        let next = self
            .override_next_entry
            .lock()
            .clone()
            .unwrap_or_else(|| next_entry_id.to_string());
        let plan = BridgeAutoMixPlan {
            version: 1,
            rule_version: "twilight-rules-5".into(),
            mode: mode.to_string(),
            sample_rate: self.sample_rate,
            channels: 2,
            current_identity: "cur-id".into(),
            next_identity: "nxt-id".into(),
            current_entry_id: current_entry_id.to_string(),
            next_entry_id: next,
            current_source_start_seconds: 180.0,
            current_source_end_seconds: 185.0,
            next_source_start_seconds: 0.0,
            next_source_end_seconds: 5.0,
            current_start_frame: 8_640_000.0,
            current_end_frame: 8_870_400.0,
            next_start_frame: 0.0,
            next_end_frame: 244_800.0,
            output_frames: 240_000.0,
            current_rate: 0.96,
            next_rate: 1.02,
            next_gain: 0.95,
            effect: 1,
            kind: 2,
            bpm: 120.0,
            confidence: 0.9,
            score: 0.85,
            low_clash: 0.1,
            vocal_clash: 0.05,
        };
        Box::pin(async move { Ok(Some(plan)) })
    }

    fn bind_automix_selection(
        &self,
        _plan: &BridgeAutoMixPlan,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let fail = *self.fail_bind.lock();
        Box::pin(async move {
            if fail {
                return Err(twilight_bridge::BridgeError::SyncFault(
                    "bind failed".into(),
                ));
            }
            Ok(())
        })
    }

    fn prepare_automix_materials(
        &self,
        _plan: &BridgeAutoMixPlan,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let fail = *self.fail_prepare.lock();
        Box::pin(async move {
            if fail {
                return Err(twilight_bridge::BridgeError::SyncFault(
                    "prepare failed".into(),
                ));
            }
            Ok(())
        })
    }

    fn submit_automix(
        &self,
        _plan: &BridgeAutoMixPlan,
    ) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let fail = *self.fail_submit.lock();
        Box::pin(async move {
            if fail {
                return Err(twilight_bridge::BridgeError::SyncFault(
                    "submit failed".into(),
                ));
            }
            Ok(())
        })
    }

    fn cancel_automix(&self) -> twilight_bridge::BoxFuture<'_, twilight_bridge::BridgeResult<()>> {
        let c = Arc::clone(&self.cancel_automix_calls);
        Box::pin(async move {
            *c.lock() += 1;
            Ok(())
        })
    }
}

#[tokio::test]
async fn sync_group_engine_automix_tick_stretch_rollback_pause_and_heterogeneous_rates() {
    // 1. Heterogeneous sample rates (48_000 Hz + 44_100 Hz) start_coordinated scaling + tick
    let m_a = Arc::new(ConfigurableSyncMember::new("zone-a", 48_000, 5.0, 10.0));
    let m_b = Arc::new(ConfigurableSyncMember::new("zone-b", 44_100, 10.0, 15.0));
    let mut engine = SyncGroupEngine::new(
        vec![
            Arc::clone(&m_a) as Arc<dyn SyncGroupMemberOutput>,
            Arc::clone(&m_b) as Arc<dyn SyncGroupMemberOutput>,
        ],
        48_000,
    )
    .unwrap();

    // Start at 1.0s (48_000 frames in reference 48 kHz rate).
    engine.start_coordinated(48_000).await.unwrap();
    assert_eq!(*m_a.armed_media_frame.lock(), Some(48_000));
    assert_eq!(*m_b.armed_media_frame.lock(), Some(44_100));

    // Advance 0.5s on both heterogeneous clocks (72_000 @ 48k, 66_150 @ 44.1k).
    *m_a.presented_frames.lock() = Some(72_000.0);
    *m_b.presented_frames.lock() = Some(66_150.0);
    let st = engine.tick(monotonic_ms()).await.unwrap();
    assert!((st.source_position.unwrap() - 1.5).abs() < 1e-6);
    assert!(st.estimated_skew_ms.unwrap() < 0.05);

    // 2. Entry-ID validation in run_collective_automix cancels on mismatch
    *m_a.override_next_entry.lock() = Some("wrong-entry".into());
    let err = engine
        .run_collective_automix("entry-1", "entry-2", "dj")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("shared_source_binding_mismatch"));
    assert_eq!(*m_a.cancel_automix_calls.lock(), 1);
    assert_eq!(*m_b.cancel_automix_calls.lock(), 1);
    *m_a.override_next_entry.lock() = None;

    // 3. Partial bind failure cancels all members without pausing/failing group
    *m_b.fail_bind.lock() = true;
    assert!(
        engine
            .run_collective_automix("entry-1", "entry-2", "dj")
            .await
            .is_err()
    );
    assert_eq!(*m_a.cancel_automix_calls.lock(), 2);
    assert_eq!(*m_b.cancel_automix_calls.lock(), 2);
    assert_eq!(engine.state().phase, SyncGroupPhase::Playing);
    *m_b.fail_bind.lock() = false;

    // 4. Partial prepare failure cancels all members
    *m_b.fail_prepare.lock() = true;
    assert!(
        engine
            .run_collective_automix("entry-1", "entry-2", "dj")
            .await
            .is_err()
    );
    assert_eq!(*m_a.cancel_automix_calls.lock(), 3);
    assert_eq!(*m_b.cancel_automix_calls.lock(), 3);
    *m_b.fail_prepare.lock() = false;

    // 5. Full collective AutoMix commit -> tick() applies bridge_auto_mix_source_frame stretch
    let plan = engine
        .run_collective_automix("entry-1", "entry-2", "dj")
        .await
        .unwrap()
        .unwrap();
    assert!(engine.submitted_automix().is_some());

    // Simulate playback reaching 50% (120_000 frames) into the stretched 5s mix window.
    let out_frame = 120_000.0;
    *m_a.presented_frames.lock() = Some(plan.current_start_frame + out_frame);
    *m_b.presented_frames.lock() = Some(
        (plan.current_start_frame + out_frame) * 44_100.0 / 48_000.0,
    );
    let st_mix = engine.tick(monotonic_ms()).await.unwrap();
    let expected_stretched =
        bridge_auto_mix_source_frame(&plan, 0, out_frame) / f64::from(plan.sample_rate);
    let linear = (plan.current_start_frame + out_frame) / f64::from(plan.sample_rate);
    assert!(
        (expected_stretched - linear).abs() > 0.05,
        "test requires non-unity rate to distinguish stretched vs linear playhead"
    );
    assert!(
        (st_mix.source_position.unwrap() - expected_stretched).abs() < 1e-6,
        "expected {expected_stretched}, got {:?}",
        st_mix.source_position
    );

    // 6. pause() clears submitted_automix and calls cancel_automix on all members
    engine.pause().await.unwrap();
    assert!(engine.submitted_automix().is_none());
    assert_eq!(*m_a.cancel_automix_calls.lock(), 4);
    assert_eq!(*m_b.cancel_automix_calls.lock(), 4);
    assert_eq!(engine.state().phase, SyncGroupPhase::Paused);

    // 7. Partial submit failure aborts with pause + SyncGroupPhase::Failed
    *m_a.paused.lock() = false;
    *m_b.paused.lock() = false;
    engine.start_coordinated(0).await.unwrap();
    *m_b.fail_submit.lock() = true;
    let sub_err = engine
        .run_collective_automix("entry-1", "entry-2", "dj")
        .await
        .unwrap_err();
    assert!(sub_err.to_string().contains("partial submit"));
    assert_eq!(engine.state().phase, SyncGroupPhase::Failed);
    assert!(*m_a.paused.lock());
    assert!(*m_b.paused.lock());
    assert!(engine.submitted_automix().is_none());
}

#[path="support/chromecast_peer.rs"]mod chromecast_peer;
#[tokio::test]
async fn chromecast_rejections_cannot_ack_a_new_media_session(){
    use chromecast_peer::{Peer,Response};
    let peer=Peer::start().await;
    let mut cast=ChromecastClient::connect("127.0.0.1",peer.port).await.unwrap();
    cast.launch_default_receiver().await.unwrap();
    assert!(cast.get_status().await.is_ok());assert!(cast.pause().await.is_err());
    let old="http://127.0.0.1/media/old";let next="http://127.0.0.1/media/next";
    cast.load_media(old,"audio/wav","same","","").await.unwrap();
    for code in ["LOAD_FAILED","LOAD_CANCELLED","INVALID_REQUEST"]{
        peer.reply("LOAD",Response::Error(code));
        assert!(cast.load_media(next,"audio/wav","same","","").await.unwrap_err().to_string().contains(code));
    }
    for report in [Response::Empty,Response::Previous]{
        peer.reply("LOAD",report);
        assert!(cast.load_media(next,"audio/wav","same","","").await.is_err());
    }
    peer.reply("PAUSE",Response::Error("INVALID_REQUEST"));assert!(cast.pause().await.is_err());
    cast.pause().await.unwrap();assert_eq!(peer.last("PAUSE")["mediaSessionId"],1);
    cast.load_media_with_state(next,"audio/wav","same","","",9.,false).await.unwrap();
    peer.reply("GET_STATUS",Response::OtherSession);assert!(cast.get_status().await.is_err());
    cast.seek(12.5).await.unwrap();assert_eq!(peer.last("SEEK")["mediaSessionId"],2);
    assert_eq!(cast.get_status().await.unwrap()["status"][0]["currentTime"],12.5);
    peer.reply("STOP",Response::Error("INVALID_REQUEST"));assert!(cast.stop().await.is_err());
    cast.play().await.unwrap();assert_eq!(peer.last("PLAY")["mediaSessionId"],2);
    cast.stop().await.unwrap();assert_eq!(peer.last("STOP")["sessionId"],"receiver-test");assert!(cast.pause().await.is_err());cast.close().await;
}
