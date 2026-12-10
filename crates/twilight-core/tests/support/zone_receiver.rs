//! Only used by tests and offscreen visual-test probes. No sound device or LAN listener.
use parking_lot::Mutex;
use std::{
    net::{Ipv4Addr, SocketAddr},
    path::Path,
    sync::Arc,
};
use twilight_bridge::{
    BridgeAdaptiveFacts, BridgeAudioFormat, BridgeAudioPacket, BridgeOutputClock,
    BridgeReceiverFacts, BridgeReceiverServer, BridgeReceiverSink, BridgeResult,
    BridgeTimedStartFacts, BridgeWireFormat, RemoteTlsIdentity, generate_bridge_token,
    monotonic_ms,
};
use twilight_core::twilight_bridge;
#[derive(Default)]
pub struct State {
    pub received: u64,
    pub prepared: bool,
    pub session_opened: bool,
    pub arm: Option<f64>,
    pub cancels: usize,
    pub arms: usize,
    pub prepares: usize,
    pub lifetime_frames: u64,
    pub transitions: Vec<(u64, i8)>,
    pub silent_after_start: u64,
    pub stereo_overlap: u64,
    pub last_nonzero: Option<u64>,
    pub flushes: usize,
    pub ordinary_start: Option<f64>,
    pub peak: f32,
    pub mixed_sign: i8,

    pub epoch: u64,
    pub ended: bool,
    pub media_frame: u64,
    pub ppm: f64,
    pub reject_arm: bool,
    pub reject_cancel: bool,
    pub stale_cancel_ack: bool,
}
pub struct MemoryReceiver {
    pub state: Mutex<State>,
    adaptive: bool,
    metered: bool,
}
impl MemoryReceiver {
    pub fn new(adaptive: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                epoch: 1,
                ..Default::default()
            }),
            adaptive,
            metered: false,
        })
    }
    pub fn metered(adaptive: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                epoch: 1,
                ..Default::default()
            }),
            adaptive,
            metered: true,
        })
    }
    fn view(&self, s: &State) -> BridgeReceiverFacts {
        let now = monotonic_ms();
        let consumed = s
            .arm
            .or(s.ordinary_start)
            .map_or(0, |a| ((now - a).max(0.) * 48.) as u64)
            .min(s.received);
        BridgeReceiverFacts {
            sample_rate: 48000,
            channels: 2,
            wire_format: BridgeWireFormat::Float32Le,
            channel_mask: 3,
            backend: "memory".into(),
            device_name: "Loopback test output".into(),
            buffered_frames: s.received - consumed,
            consumed_frames: consumed,
            started: s.arm.is_some() || s.ordinary_start.is_some(),
            capacity_frames: 24000,
            prebuffer_frames: 1024,
            adaptive_supported: self.adaptive && s.session_opened,
            adaptive: Some(BridgeAdaptiveFacts {
                input_credit_frames: 4096,
                effective_ppm: s.ppm,
                ..Default::default()
            }),
            clock: Some(BridgeOutputClock {
                supported: true,
                valid: true,
                running: s.arm.is_some(),
                stream_generation: s.epoch,
                epoch: 1,
                sample_rate: 48000,
                position_frames: consumed,
                sampled_at_ms: now,
                read_at_ms: now,
                source: "test-memory".into(),
                ..Default::default()
            }),
            timed_start: Some(BridgeTimedStartFacts {
                supported: self.adaptive && s.session_opened,
                state: if let Some(t) = s.arm {
                    if now >= t { "started" } else { "armed" }
                } else if s.prepared {
                    "prepared"
                } else {
                    "idle"
                }
                .into(),
                device_start_at_ms: s.arm,
                device_start_frame: s.arm.map(|_| 0),
                presented_media_frames: s.arm.map(|_| (s.media_frame + consumed) as f64),
                ended: s.ended,
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}
impl BridgeReceiverSink for MemoryReceiver {
    fn begin_session(&self) -> BridgeResult<BridgeReceiverFacts> {
        let mut s = self.state.lock();
        s.session_opened = true;
        Ok(self.view(&s))
    }
    fn open_stream(&self, _: BridgeAudioFormat) -> BridgeResult<BridgeReceiverFacts> {
        Ok(self.facts())
    }
    fn start(&self) -> BridgeResult<()> {
        Ok(())
    }
    fn write_audio(&self, p: &BridgeAudioPacket) -> BridgeResult<BridgeReceiverFacts> {
        assert_eq!(p.frames as usize * 8, p.payload.len());
        if !self.metered {
            assert!(p.payload.iter().all(|&v| v == 0));
        }
        let mut s = self.state.lock();
        s.lifetime_frames += u64::from(p.frames);
        if !s.prepared && s.ordinary_start.is_none() {
            s.ordinary_start = Some(monotonic_ms());
        }
        if self.metered {
            let mut peak = 0.0f32;
            let mut sign = 0;
            for v in p.payload.chunks_exact(4) {
                let n = f32::from_le_bytes(v.try_into().unwrap());
                if n.abs() > peak {
                    peak = n.abs();
                    sign = if n < 0.0 { -1 } else { 1 };
                }
            }
            let start = s.lifetime_frames - u64::from(p.frames);
            for (i, frame) in p.payload.chunks_exact(8).enumerate() {
                let v = f32::from_le_bytes(frame[..4].try_into().unwrap());
                if v.abs() > 0.006
                    && f32::from_le_bytes(frame[4..8].try_into().unwrap()).abs() > 0.006
                {
                    s.stereo_overlap += 1;
                }
                let sign = if v > 0.001 {
                    1
                } else if v < -0.001 {
                    -1
                } else {
                    0
                };
                if sign != 0 {
                    s.last_nonzero = Some(start + i as u64);
                }
                if sign == 0 {
                    if !s.transitions.is_empty() {
                        s.silent_after_start += 1;
                    }
                } else if s.transitions.last().is_none_or(|(_, prev)| *prev != sign)
                    && s.transitions.len() < 128
                {
                    s.transitions.push((start + i as u64, sign));
                }
            }
            s.peak = peak;
            s.mixed_sign = sign;
        }

        s.received += u64::from(p.frames);
        Ok(self.view(&s))
    }
    fn facts(&self) -> BridgeReceiverFacts {
        self.view(&self.state.lock())
    }
    fn prepare_timed(&self, adaptive: bool) -> BridgeResult<BridgeReceiverFacts> {
        assert!(adaptive);
        let mut s = self.state.lock();
        s.prepares += 1;
        s.ordinary_start = None;
        s.epoch += 1;
        s.received = 0;
        s.prepared = true;
        s.ended = false;
        s.media_frame = 0;
        s.arm = None;
        Ok(self.view(&s))
    }
    fn set_timed_correction(&self, ppm: f64, g: u64) -> BridgeResult<BridgeReceiverFacts> {
        let mut s = self.state.lock();
        assert_eq!(g, s.epoch);
        s.ppm = ppm;
        Ok(self.view(&s))
    }
    fn arm_timed(&self, at: f64, g: u64, frame: u64) -> BridgeResult<BridgeReceiverFacts> {
        let mut s = self.state.lock();
        assert_eq!(g, s.epoch);
        if s.reject_arm {
            return Err(twilight_bridge::BridgeError::SyncFault(
                "隔离接收端拒绝定时启动".into(),
            ));
        }
        assert!(s.received >= 1024);
        s.arms += 1;
        s.arm = Some(at);
        s.media_frame = frame;
        Ok(self.view(&s))
    }
    fn cancel_timed(&self) -> BridgeResult<BridgeReceiverFacts> {
        let mut s = self.state.lock();
        if s.reject_cancel {
            return Err(twilight_bridge::BridgeError::SyncFault(
                "接收端拒绝停止".into(),
            ));
        }
        if s.stale_cancel_ack {
            let mut f = self.view(&s);
            f.started = true;
            return Ok(f);
        }
        s.cancels += 1;
        s.arm = None;
        s.prepared = false;
        Ok(self.view(&s))
    }
    fn end_timed(&self) -> BridgeResult<()> {
        self.state.lock().ended = true;
        Ok(())
    }
    fn flush(&self) {
        let mut s = self.state.lock();
        s.flushes += 1;
        s.ended = false;
        s.media_frame = 0;
        s.received = 0;
        s.ordinary_start = None;
        s.peak = 0.;
        s.mixed_sign = 0;
        s.arm = None;
        s.prepared = false;
    }
}
pub fn silence(path: &Path) {
    let size = 48000u32 * 2 * 2 * 4;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(48000u32.to_le_bytes());
    out.extend(192000u32.to_le_bytes());
    out.extend(4u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.resize(44 + size as usize, 0);
    std::fs::write(path, out).unwrap();
}
pub async fn server(root: &Path, id: &str, sink: Arc<MemoryReceiver>) -> BridgeReceiverServer {
    BridgeReceiverServer::start(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        RemoteTlsIdentity::load_or_generate(&root.join(format!("{id}.json")), id).unwrap(),
        id,
        generate_bridge_token().unwrap(),
        sink,
    )
    .await
    .unwrap()
}
