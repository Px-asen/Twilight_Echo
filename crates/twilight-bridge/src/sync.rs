//! Multi-room clock-synced playback (`SyncGroupEngine`), persistent `GroupCatalog v1`,
//! collective 2-phase AutoMix (`SyncGroupAutoMix`), and quadratic `bridge_auto_mix_source_frame`.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tae::AutoMixMode;

use crate::clock::{
    BridgeClockMonitor, BridgeOutputClock, BridgeSyncSeed, BridgeTimelineController,
    SyncCorrectionAction,
};
use crate::error::{BridgeError, BridgeResult};
use crate::wire::{BoxFuture, monotonic_ms};

/// Persistent `audio-sync-groups.json` schema version.
pub const GROUP_CATALOG_VERSION: u32 = 1;
/// Maximum allowed manual per-speaker downstream compensation delay (ms).
pub const SYNC_GROUP_MAX_DOWNSTREAM_DELAY_MS: f64 = 250.0;
/// Polling cadence while awaiting member timed-prepare readiness (ms).
pub const SYNC_GROUP_POLL_INTERVAL_MS: u64 = 20;
/// Timeout ceiling while awaiting member readiness (`timed-prepare` -> ready, ms).
pub const SYNC_GROUP_PREPARE_TIMEOUT_MS: u64 = 2_500;
/// Steady-state PI drift correction & skew monitoring interval (ms).
pub const SYNC_GROUP_TICK_INTERVAL_MS: u64 = 100;
/// Continuous multi-room skew failure threshold (ms above observation range).
pub const SYNC_GROUP_SKEW_TOLERANCE_MS: f64 = 1.0;
/// Duration skew must persist continuously before emergency group pause (ms).
pub const SYNC_GROUP_SKEW_HOLD_MS: f64 = 500.0;
/// Scheduling lead headroom above maximum member delay `max(D_i)` (ms).
pub const SYNC_GROUP_LEAD_MS: f64 = 120.0;

/// Validates a canonical Sync Group identifier (`group-<36-char UUID>`).
#[must_use]
pub fn valid_sync_group_id(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("group-") else {
        return false;
    };
    rest.len() == 36
        && rest
            .bytes()
            .all(|b| matches!(b, b'a'..=b'f' | b'0'..=b'9' | b'-'))
}

/// Validates a zone member delay (`0.0 ..= 250.0 ms`).
pub fn sanitize_downstream_delay_ms(delay_ms: f64) -> BridgeResult<f64> {
    if !delay_ms.is_finite() || delay_ms < 0.0 || delay_ms > SYNC_GROUP_MAX_DOWNSTREAM_DELAY_MS {
        return Err(BridgeError::InvalidArgument(format!(
            "downstreamDelayMs must be within 0..={SYNC_GROUP_MAX_DOWNSTREAM_DELAY_MS}, got {delay_ms}"
        )));
    }
    Ok(delay_ms)
}

/// Descriptor for one member speaker/bridge zone within a Sync Group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupMember {
    pub zone_id: String,
    pub downstream_delay_ms: f64,
}

/// Persistent Sync Group definition (`GroupCatalog` entry).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupDescriptor {
    pub id: String,
    pub name: String,
    pub members: Vec<SyncGroupMember>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_mix_mode: Option<AutoMixMode>,
}

impl SyncGroupDescriptor {
    /// Validates structural invariants (`group-<uuid>` id, non-empty name, `>= 2` unique members).
    pub fn validate(&self) -> BridgeResult<()> {
        if !valid_sync_group_id(&self.id) {
            return Err(BridgeError::InvalidArgument(format!(
                "invalid sync group id: {}",
                self.id
            )));
        }
        if self.name.trim().is_empty() || self.name.len() > 120 {
            return Err(BridgeError::InvalidArgument(
                "sync group name must be 1..=120 chars".into(),
            ));
        }
        if self.members.len() < 2 {
            return Err(BridgeError::InvalidArgument(
                "sync group requires at least 2 members".into(),
            ));
        }
        let mut seen = HashSet::new();
        for member in &self.members {
            if member.zone_id.trim().is_empty() {
                return Err(BridgeError::InvalidArgument("empty zoneId in group".into()));
            }
            if !seen.insert(member.zone_id.clone()) {
                return Err(BridgeError::InvalidArgument(format!(
                    "duplicate member zoneId: {}",
                    member.zone_id
                )));
            }
            sanitize_downstream_delay_ms(member.downstream_delay_ms)?;
        }
        Ok(())
    }
}

/// Persistent catalog stored in `audio-sync-groups.json` (`version = 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupCatalog {
    pub version: u32,
    pub groups: Vec<SyncGroupDescriptor>,
}

impl Default for GroupCatalog {
    fn default() -> Self {
        Self {
            version: GROUP_CATALOG_VERSION,
            groups: Vec::new(),
        }
    }
}

impl GroupCatalog {
    /// Creates an empty version 1 catalog.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads and validates `audio-sync-groups.json`, returning an empty catalog if absent.
    pub fn load_or_empty(path: &Path) -> BridgeResult<Self> {
        if !path.exists() {
            return Ok(Self::new());
        }
        let raw = fs::read_to_string(path)?;
        let catalog: Self = serde_json::from_str(&raw)?;
        if catalog.version != GROUP_CATALOG_VERSION {
            return Err(BridgeError::InvalidArgument(format!(
                "unsupported GroupCatalog version {}",
                catalog.version
            )));
        }
        for g in &catalog.groups {
            g.validate()?;
        }
        Ok(catalog)
    }

    /// Atomically persists catalog via sibling `.tmp` file rename.
    pub fn save_atomic(&self, path: &Path) -> BridgeResult<()> {
        if self.version != GROUP_CATALOG_VERSION {
            return Err(BridgeError::InvalidArgument(
                "invalid catalog version".into(),
            ));
        }
        for g in &self.groups {
            g.validate()?;
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Adds or updates a validated Sync Group descriptor.
    pub fn upsert(&mut self, group: SyncGroupDescriptor) -> BridgeResult<()> {
        group.validate()?;
        if let Some(existing) = self.groups.iter_mut().find(|g| g.id == group.id) {
            *existing = group;
        } else {
            self.groups.push(group);
        }
        Ok(())
    }

    /// Removes a Sync Group by ID. Returns true if present.
    pub fn remove(&mut self, group_id: &str) -> bool {
        let before = self.groups.len();
        self.groups.retain(|g| g.id != group_id);
        self.groups.len() != before
    }
}

/// Phase lifecycle of a coordinated multi-room playback group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncGroupPhase {
    Paused,
    Preparing,
    Armed,
    Playing,
    Rebuffering,
    Completed,
    Failed,
}

/// Per-member coordination scheduling state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupMemberTiming {
    pub id: String,
    pub dsp_delay_ms: f64,
    pub downstream_delay_ms: f64,
    pub start_at_core_ms: Option<f64>,
}

/// Observable coordination snapshot matching `SyncGroupEngineState` (`coreSyncGroups.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupEngineState {
    pub phase: SyncGroupPhase,
    pub error: Option<String>,
    pub epoch: u64,
    pub audible_at_core_ms: Option<f64>,
    /// Position on the source timeline reported by the lead receiver, in seconds.
    #[serde(default)] pub source_position:Option<f64>,
    pub estimated_skew_ms: Option<f64>,
    pub observation_range_ms: Option<f64>,
    pub members: Vec<SyncGroupMemberTiming>,
}

/// Private Core source timeline state (`bridgeSourceTimeline.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeSourceTimeline {
    pub generation: u64,
    pub frames: u64,
    pub sample_rate: u32,
    pub position_frames: u64,
    pub transition_frame: u64,
    pub transition_serial: u64,
    pub entry_id: String,
    pub advance_ready: bool,
    pub epoch: u64,
}

impl BridgeSourceTimeline {
    /// Validates invariants (`sampleRate 44_100..=192_000`, `transitionFrame <= frames`).
    pub fn validate(&self) -> BridgeResult<()> {
        if self.sample_rate < 44_100 || self.sample_rate > 192_000 {
            return Err(BridgeError::InvalidArgument(format!(
                "invalid timeline sampleRate: {}",
                self.sample_rate
            )));
        }
        if self.transition_frame > self.frames || self.entry_id.is_empty() {
            return Err(BridgeError::InvalidArgument(
                "invalid bridge source timeline".into(),
            ));
        }
        Ok(())
    }
}

/// Shared AutoMix plan agreed upon across all group members (`bridgeAutoMix.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeAutoMixPlan {
    pub version: u32,
    pub rule_version: String,
    pub mode: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub current_identity: String,
    pub next_identity: String,
    pub current_entry_id: String,
    pub next_entry_id: String,
    pub current_source_start_seconds: f64,
    pub current_source_end_seconds: f64,
    pub next_source_start_seconds: f64,
    pub next_source_end_seconds: f64,
    pub current_start_frame: f64,
    pub current_end_frame: f64,
    pub next_start_frame: f64,
    pub next_end_frame: f64,
    pub output_frames: f64,
    pub current_rate: f64,
    pub next_rate: f64,
    pub next_gain: f64,
    pub effect: i32,
    pub kind: i32,
    pub bpm: f64,
    pub confidence: f64,
    pub score: f64,
    pub low_clash: f64,
    pub vocal_clash: f64,
}

/// Computes the exact source frame position for `deck` (`0` = current, `1` = next) during a
/// collective AutoMix transition (`80%` constant rate hold followed by quadratic ramp to unity).
#[must_use]
pub fn bridge_auto_mix_source_frame(
    plan: &BridgeAutoMixPlan,
    deck: usize,
    output_frame: f64,
) -> f64 {
    let frame = output_frame.clamp(0.0, plan.output_frames);
    let rate = if deck == 0 {
        plan.current_rate
    } else {
        plan.next_rate
    };
    if (frame - plan.output_frames).abs() < 1e-12 {
        return if deck == 0 {
            plan.current_end_frame
        } else {
            plan.next_end_frame
        };
    }
    let hold = plan.output_frames * 0.8;
    let ramp = (frame - hold).max(0.0);
    let duration = plan.output_frames - hold;
    let consumed = frame * rate
        + if duration > 0.0 {
            (1.0 - rate) * ramp * ramp / (2.0 * duration)
        } else {
            0.0
        };
    (if deck == 0 {
        plan.current_start_frame
    } else {
        plan.next_start_frame
    }) + consumed
}

/// Snapshot observed from a Sync Group member output on each 20 ms / 100 ms tick.
#[derive(Debug, Clone)]
pub struct MemberObservation {
    pub ready: bool,
    pub drained:bool,
    pub failed: bool,
    pub error: Option<String>,
    pub dsp_delay_ms: f64,
    pub sample_rate: u32,
    pub generation: u64,
    pub presented_media_frames: Option<f64>,
    pub device_start_at_ms: Option<f64>,
    pub output_clock: Option<BridgeOutputClock>,
    pub effective_ppm: f64,
    pub uncertainty_ms: f64,
    pub timeline: Option<BridgeSourceTimeline>,
}

/// Pluggable async adapter representing one synchronized output endpoint (Bridge peer or local DAC).
pub trait SyncGroupMemberOutput: Send + Sync {
    /// Stable zone identifier.
    fn zone_id(&self) -> &str;
    /// Configured speaker downstream delay (`0..=250 ms`).
    fn downstream_delay_ms(&self) -> f64;
    /// Applies the shared volume to this member, with its own trim.
    fn set_volume(&self,_volume:f32)->BridgeResult<()>{Err(BridgeError::SyncFault("成员不支持音量设置".into()))}
    /// Triggers adaptive dual-channel `float32-le` timed preparation.
    fn prepare_timed(&self, sample_rate: u32, channels: u32) -> BoxFuture<'_, BridgeResult<()>>;
    /// Polls readiness, clock, presented phase, and DSP pipeline latency.
    fn observe(&self) -> BoxFuture<'_, BridgeResult<MemberObservation>>;
    /// Arms timed start against the member's local clock (`start_at_local_ms`).
    fn arm_timed(
        &self,
        start_at_local_ms: f64,
        expected_generation: u64,
        media_frame: u64,
    ) -> BoxFuture<'_, BridgeResult<()>>;
    /// Applies adaptive rate correction in PPM.
    fn set_timed_correction(
        &self,
        ppm: f64,
        expected_generation: u64,
    ) -> BoxFuture<'_, BridgeResult<()>>;
    /// Immediately pauses output during error or skew shutdown.
    fn pause(&self) -> BoxFuture<'_, BridgeResult<()>>;
    /// Converts a Core timestamp (ms) into this member's clock domain.
    fn core_to_member_ms(&self, core_ms: f64) -> f64 {
        core_ms
    }
    /// Converts a member timestamp (ms) back to the Core monotonic clock domain.
    fn member_to_core_ms(&self, member_ms: f64) -> f64 {
        member_ms
    }
    /// Leader only (or fallback): selects collective AutoMix transition plan.
    fn select_automix(
        &self,
        _current_entry_id: &str,
        _next_entry_id: &str,
        _mode: &str,
    ) -> BoxFuture<'_, BridgeResult<Option<BridgeAutoMixPlan>>> {
        Box::pin(async { Ok(None) })
    }
    /// Phase 1 Follower bind: binds shared AutoMix selection parameters locally.
    fn bind_automix_selection(&self, _plan: &BridgeAutoMixPlan) -> BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Phase 2 preparation: decodes/resamples transition materials prior to submit.
    fn prepare_automix_materials(
        &self,
        _plan: &BridgeAutoMixPlan,
    ) -> BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Phase 2 commit: submits aligned AutoMix plan into live engine timeline.
    fn submit_automix(&self, _plan: &BridgeAutoMixPlan) -> BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Continuous gapless track advance trigger (`>= 0.75s` remaining on source).
    fn advance_gapless(
        &self,
        _current_entry_id: &str,
        _next_entry_id: &str,
    ) -> BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Cancels any active or prepared AutoMix plan on this member output.
    fn cancel_automix(&self) -> BoxFuture<'_, BridgeResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

struct ManagedMember {
    output: Arc<dyn SyncGroupMemberOutput>,
    clock: BridgeClockMonitor,
    controller: BridgeTimelineController,
    sample_rate: u32,
    dsp_delay_ms: f64,
    start_at_core_ms: Option<f64>,
    generation: u64,
    last_timeline: Option<BridgeSourceTimeline>,
}

/// Multi-room synchronized coordinator running timed start, 100ms PI drift loop, skew guard,
/// continuous gapless promotion, and 2-phase collective AutoMix.
pub struct SyncGroupEngine {
    members: Vec<ManagedMember>,
    state: SyncGroupEngineState,
    sample_rate: u32,
    channels: u32,
    media_frame_origin: u64,
    source_time_offset_secs: f64,
    skew_breach_started_ms: Option<f64>,
    advancing_entry_id: Option<String>,
    submitted_automix: Option<BridgeAutoMixPlan>,
    submitted_automix_serial: u64,
}

impl SyncGroupEngine {
    /// Initializes a coordinator for `outputs` (`>= 2` dual-channel members).
    pub fn new(
        outputs: Vec<Arc<dyn SyncGroupMemberOutput>>,
        sample_rate: u32,
    ) -> BridgeResult<Self> {
        if outputs.len() < 2 {
            return Err(BridgeError::InvalidArgument(
                "SyncGroupEngine requires >= 2 outputs".into(),
            ));
        }
        let ref_rate = sample_rate.max(44_100);
        let mut members = Vec::with_capacity(outputs.len());
        let mut timing = Vec::with_capacity(outputs.len());
        for output in outputs {
            let downstream = sanitize_downstream_delay_ms(output.downstream_delay_ms())?;
            timing.push(SyncGroupMemberTiming {
                id: output.zone_id().to_string(),
                dsp_delay_ms: 0.0,
                downstream_delay_ms: downstream,
                start_at_core_ms: None,
            });
            members.push(ManagedMember {
                output,
                clock: BridgeClockMonitor::new(),
                controller: BridgeTimelineController::new(ref_rate),
                sample_rate: ref_rate,
                dsp_delay_ms: 0.0,
                start_at_core_ms: None,
                generation: 1,
                last_timeline: None,
            });
        }
        Ok(Self {
            members,
            state: SyncGroupEngineState {
                phase: SyncGroupPhase::Paused,
                error: None,
                epoch: 0,
                audible_at_core_ms: None,
                source_position: None,
                estimated_skew_ms: None,
                observation_range_ms: None,
                members: timing,
            },
            sample_rate: ref_rate,
            channels: 2,
            media_frame_origin: 0,
            source_time_offset_secs: 0.0,
            skew_breach_started_ms: None,
            advancing_entry_id: None,
            submitted_automix: None,
            submitted_automix_serial: 0,
        })
    }

    /// Sets or clears the active collective AutoMix plan on this engine.
    pub fn set_submitted_automix(&mut self, plan: Option<BridgeAutoMixPlan>) {
        self.submitted_automix_serial = if plan.is_some() {
            self.members
                .first()
                .and_then(|m| m.last_timeline.as_ref())
                .map_or(0, |t| t.transition_serial)
        } else {
            0
        };
        self.advancing_entry_id = plan.as_ref().map(|p| p.next_entry_id.clone());
        self.submitted_automix = plan;
    }

    /// Updates the cumulative capture-stream time offset (seconds) for the active track
    /// after a continuous gapless/AutoMix promotion.
    pub fn set_source_time_offset_secs(&mut self, offset_secs: f64) {
        self.source_time_offset_secs = if offset_secs.is_finite() {
            offset_secs.max(0.0)
        } else {
            0.0
        };
    }

    /// Returns current coordination state snapshot.
    #[must_use]
    pub fn state(&self) -> &SyncGroupEngineState {
        &self.state
    }

    pub async fn apply_volume(&mut self,volume:f32)->BridgeResult<()>{
        for member in &self.members{if let Err(e)=member.output.set_volume(volume){self.abort_with_pause(&e.to_string()).await;return Err(e);}}
        Ok(())
    }
    /// Accesses per-member `BridgeClockMonitor` by zone index for probe sample ingestion.
    pub fn clock_monitor_mut(&mut self, index: usize) -> Option<&mut BridgeClockMonitor> {
        self.members.get_mut(index).map(|m| &mut m.clock)
    }

    /// Executes coordinated startup:
    /// `timed-prepare -> 20ms poll (2500ms timeout) -> compute D_i & audibleAtCoreMs -> timed-arm -> Playing`.
    pub async fn start_coordinated(
        &mut self,
        media_frame: u64,
    ) -> BridgeResult<&SyncGroupEngineState> {
        self.state.epoch = self.state.epoch.saturating_add(1);
        self.state.phase = SyncGroupPhase::Preparing;
        self.state.error = None;
        self.media_frame_origin = media_frame;
        self.source_time_offset_secs = 0.0;
        self.submitted_automix = None;
        self.submitted_automix_serial = 0;
        self.advancing_entry_id = None;
        self.state.source_position = Some(media_frame as f64 / f64::from(self.sample_rate));
        self.skew_breach_started_ms = None;

        // 1. Trigger adaptive dual-channel preparation on all members in parallel.
        for m in &self.members {
            if let Err(e)=m.output.prepare_timed(self.sample_rate,self.channels).await{self.abort_with_pause(&e.to_string()).await;return Err(e);}
        }

        // 2. Poll readiness every 20 ms up to 2500 ms timeout.
        let deadline =
            tokio::time::Instant::now() + Duration::from_millis(SYNC_GROUP_PREPARE_TIMEOUT_MS);
        let latest_obs: Vec<MemberObservation> = loop {
            let mut batch = Vec::with_capacity(self.members.len());
            for m in &self.members {
                let obs=match m.output.observe().await{Ok(o)=>o,Err(e)=>{self.abort_with_pause(&e.to_string()).await;return Err(e);}};
                if obs.failed {
                    let msg = obs
                        .error
                        .unwrap_or_else(|| format!("member {} prepare failed", m.output.zone_id()));
                    self.abort_with_pause(&msg).await;
                    return Err(BridgeError::SyncFault(msg));
                }
                batch.push(obs);
            }
            if batch.iter().all(|o| o.ready) {
                break batch;
            }
            if tokio::time::Instant::now() >= deadline {
                let msg = "timed-prepare timeout after 2500ms".to_string();
                self.abort_with_pause(&msg).await;
                return Err(BridgeError::Timeout(msg));
            }
            tokio::time::sleep(Duration::from_millis(SYNC_GROUP_POLL_INTERVAL_MS)).await;
        };

        // 3. Compensate DSP pipeline latency + per-speaker downstream delay:
        //    D_i = dsp_delay_ms + downstream_delay_ms
        //    audible_at_core_ms = now + max(D_i) + SYNC_GROUP_LEAD_MS
        //    start_at_core_ms_i = audible_at_core_ms - D_i
        let now_ms = monotonic_ms();
        let mut max_delay = 0.0_f64;
        for (i, obs) in latest_obs.iter().enumerate() {
            let d = obs.dsp_delay_ms.max(0.0) + self.members[i].output.downstream_delay_ms();
            let member_rate = obs.sample_rate.max(44_100);
            self.members[i].dsp_delay_ms = obs.dsp_delay_ms.max(0.0);
            self.members[i].generation = obs.generation.max(1);
            self.members[i].sample_rate = member_rate;
            self.members[i].controller.reset(member_rate);
            self.members[i].last_timeline = obs.timeline.clone();
            if d > max_delay {
                max_delay = d;
            }
        }
        let audible_at_core_ms = now_ms + max_delay + SYNC_GROUP_LEAD_MS;
        self.state.audible_at_core_ms = Some(audible_at_core_ms);
        self.state.phase = SyncGroupPhase::Armed;

        // 4. Arm all members simultaneously in their respective local clock domains.
        let ref_rate = self.sample_rate.max(1);
        for (i, m) in self.members.iter_mut().enumerate() {
            let d_i = m.dsp_delay_ms + m.output.downstream_delay_ms();
            let start_core = audible_at_core_ms - d_i;
            m.start_at_core_ms = Some(start_core);
            self.state.members[i].dsp_delay_ms = m.dsp_delay_ms;
            self.state.members[i].start_at_core_ms = Some(start_core);

            let start_local = m
                .clock
                .core_to_receiver_ms(start_core)
                .unwrap_or_else(|| m.output.core_to_member_ms(start_core));
            let member_media_frame = if m.sample_rate != ref_rate {
                ((media_frame as f64) * f64::from(m.sample_rate) / f64::from(ref_rate)).round()
                    as u64
            } else {
                media_frame
            };
            if let Err(err) = m
                .output
                .arm_timed(start_local, m.generation, member_media_frame)
                .await
            {
                let msg = err.to_string();
                self.abort_with_pause(&msg).await;
                return Err(BridgeError::SyncFault(msg));
            }
        }

        self.state.phase = SyncGroupPhase::Playing;
        Ok(&self.state)
    }

    /// Executes one steady-state synchronization tick (`~100 ms`), running closed-loop PI control,
    /// enforcing `<= 1.0 ms` persistent skew tolerance over 500 ms, and coordinating gapless transitions.
    pub async fn tick(&mut self, now_ms: f64) -> BridgeResult<&SyncGroupEngineState> {
        if !matches!(
            self.state.phase,
            SyncGroupPhase::Playing | SyncGroupPhase::Rebuffering
        ) {
            return Ok(&self.state);
        }

        let Some(audible_at_core_ms) = self.state.audible_at_core_ms else {
            return Err(BridgeError::SyncFault("missing audible_at_core_ms".into()));
        };

        let mut phases_core_ms = Vec::with_capacity(self.members.len());
        let mut total_uncertainty = 0.0_f64;

        let mut all_drained = true;
        let ref_rate = self.sample_rate.max(1);
        for (i, m) in self.members.iter_mut().enumerate() {
            let obs = match m.output.observe().await {
                Ok(o) => o,
                Err(e) => {
                    self.abort_with_pause(&e.to_string()).await;
                    return Err(e);
                }
            };
            all_drained &= obs.drained;
            let member_rate = obs.sample_rate.max(44_100);
            let member_origin_frames = if member_rate != ref_rate {
                (self.media_frame_origin as f64) * f64::from(member_rate) / f64::from(ref_rate)
            } else {
                self.media_frame_origin as f64
            };
            if i == 0
                && let Some(frame) = obs.presented_media_frames
            {
                let raw_secs = frame.max(member_origin_frames) / f64::from(member_rate);
                let pos_secs = if let Some(ref plan) = self.submitted_automix {
                    let track_secs = (raw_secs - self.source_time_offset_secs).max(0.0);
                    let plan_frame = track_secs * f64::from(plan.sample_rate.max(1));
                    if plan_frame >= plan.current_start_frame {
                        self.source_time_offset_secs
                            + bridge_auto_mix_source_frame(
                                plan,
                                0,
                                plan_frame - plan.current_start_frame,
                            ) / f64::from(plan.sample_rate.max(1))
                    } else {
                        raw_secs
                    }
                } else {
                    raw_secs
                };
                self.state.source_position = Some(pos_secs);
            }
            if obs.failed {
                let msg = obs.error.unwrap_or_else(|| {
                    format!("member {} failed during playback", m.output.zone_id())
                });
                self.abort_with_pause(&msg).await;
                return Err(BridgeError::SyncFault(msg));
            }

            if let Some(clock) = obs.output_clock.as_ref() {
                m.clock.record_device_clock(clock);
            }

            let unc = m
                .clock
                .status()
                .valid
                .then(|| m.clock.uncertainty_ms())
                .unwrap_or(obs.uncertainty_ms);
            total_uncertainty += unc;

            // Compute member's estimated audible Core timestamp from presented media frames.
            if !obs.drained
                && let (Some(dev_start_ms), Some(presented_frames)) =
                    (obs.device_start_at_ms, obs.presented_media_frames)
            {
                let dev_start_core = m
                    .clock
                    .receiver_to_core_ms(dev_start_ms)
                    .unwrap_or_else(|| m.output.member_to_core_ms(dev_start_ms));
                let audio_offset_ms =
                    (presented_frames - member_origin_frames) * 1_000.0 / f64::from(member_rate);
                // Compensate downstream & DSP delay to compare *acoustic emission time*.
                let acoustic_start_core = dev_start_core
                    + obs.dsp_delay_ms
                    + m.output.downstream_delay_ms()
                    + audio_offset_ms;
                // Two credit reports need not arrive at the same instant. Compare each
                // presented media frame against its own receiver's device sample time.
                let expected_start =
                    audible_at_core_ms - obs.dsp_delay_ms - m.output.downstream_delay_ms();
                let phase_error_ms =
                    if let Some(c) = obs.output_clock.as_ref().filter(|c| c.valid && c.running) {
                        let sampled = m
                            .clock
                            .receiver_to_core_ms(c.sampled_at_ms)
                            .unwrap_or_else(|| m.output.member_to_core_ms(c.sampled_at_ms));
                        let elapsed = (sampled - expected_start).max(0.);
                        let error = elapsed - audio_offset_ms;
                        phases_core_ms.push(error);
                        error
                    } else if obs.output_clock.is_some() {
                        continue;
                    } else {
                        // Compatibility for adapters that already express their presentation in Core time.
                        phases_core_ms.push(acoustic_start_core);
                        audible_at_core_ms + audio_offset_ms - acoustic_start_core
                    };

                match m.controller.update(
                    phase_error_ms,
                    unc,
                    member_rate,
                    now_ms,
                ) {
                    SyncCorrectionAction::ApplyPpm { ppm } => {
                        if let Err(e)=m.output.set_timed_correction(ppm,m.generation).await{self.abort_with_pause(&e.to_string()).await;return Err(e);}
                    }
                    SyncCorrectionAction::Hold { .. } => {}
                    SyncCorrectionAction::RearmRequired { phase_error_ms, .. } => {
                        let msg = format!(
                            "member {} phase divergence ({phase_error_ms:.2} ms) triggered emergency pause",
                            m.output.zone_id()
                        );
                        self.abort_with_pause(&msg).await;
                        return Err(BridgeError::SyncFault(msg));
                    }
                }
            }

            if let Some(tl) = obs.timeline {
                m.last_timeline = Some(tl);
            }
        }

        if all_drained{self.pause().await?;self.state.phase=SyncGroupPhase::Completed;return Ok(&self.state);}

        if phases_core_ms.len() == self.members.len() {
            let min_p = phases_core_ms.iter().copied().fold(f64::INFINITY, f64::min);
            let max_p = phases_core_ms
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            let raw_skew = (max_p - min_p).max(0.0);
            let excess = (raw_skew - total_uncertainty).max(0.0);
            self.state.estimated_skew_ms = Some(raw_skew);
            self.state.observation_range_ms = Some(total_uncertainty);

            // Skew guard: if unexplained inter-speaker skew > 1.0 ms for >= 500 ms -> emergency pause.
            if excess > SYNC_GROUP_SKEW_TOLERANCE_MS {
                let start = *self.skew_breach_started_ms.get_or_insert(now_ms);
                if now_ms - start >= SYNC_GROUP_SKEW_HOLD_MS {
                    let msg = format!(
                        "inter-room skew {raw_skew:.2} ms (uncertainty {total_uncertainty:.2} ms) persisted >= {SYNC_GROUP_SKEW_HOLD_MS} ms"
                    );
                    self.abort_with_pause(&msg).await;
                    return Err(BridgeError::SyncFault(msg));
                }
            } else {
                self.skew_breach_started_ms = None;
            }
        }

        // Verify continuous gapless timeline coherence if timelines are present across all members.
        self.check_continuous_timelines().await?;

        Ok(&self.state)
    }

    async fn check_continuous_timelines(&mut self) -> BridgeResult<()> {
        let timelines: Vec<&BridgeSourceTimeline> = self
            .members
            .iter()
            .filter_map(|m| m.last_timeline.as_ref())
            .collect();
        if timelines.len() != self.members.len() {
            return Ok(());
        }
        let same_serial = timelines
            .windows(2)
            .all(|w| w[0].transition_serial == w[1].transition_serial);
        if !same_serial {
            return Ok(());
        }
        if timelines.windows(2).any(|w| w[0].entry_id != w[1].entry_id) {
            let msg = "sync group member entry_id diverged".to_string();
            self.abort_with_pause(&msg).await;
            return Err(BridgeError::SyncFault(msg));
        }
        if timelines[0].transition_serial > 0 {
            let min_tf = timelines
                .iter()
                .map(|t| t.transition_frame as f64 * 1_000.0 / f64::from(t.sample_rate))
                .fold(f64::INFINITY, f64::min);
            let max_tf = timelines
                .iter()
                .map(|t| t.transition_frame as f64 * 1_000.0 / f64::from(t.sample_rate))
                .fold(f64::NEG_INFINITY, f64::max);
            if (max_tf - min_tf) > SYNC_GROUP_SKEW_TOLERANCE_MS {
                let msg = format!(
                    "sync group track boundary diverged by {:.2} ms (> 1.0 ms)",
                    max_tf - min_tf
                );
                self.abort_with_pause(&msg).await;
                return Err(BridgeError::SyncFault(msg));
            }
            if let Some(plan) = self.submitted_automix.clone()
                && timelines[0].transition_serial > self.submitted_automix_serial
            {
                if timelines.iter().any(|t| t.entry_id != plan.next_entry_id) {
                    let msg = "sync group promoted to unexpected entry_id under AutoMix".to_string();
                    self.abort_with_pause(&msg).await;
                    return Err(BridgeError::SyncFault(msg));
                }
                let origin_secs =
                    self.media_frame_origin as f64 / f64::from(self.sample_rate.max(1));
                let expected_ms = (self.source_time_offset_secs - origin_secs
                    + (plan.current_start_frame + plan.output_frames)
                        / f64::from(plan.sample_rate.max(1)))
                    * 1_000.0;
                if (min_tf - expected_ms).abs() > SYNC_GROUP_SKEW_TOLERANCE_MS
                    || (max_tf - expected_ms).abs() > SYNC_GROUP_SKEW_TOLERANCE_MS
                {
                    let msg = format!(
                        "sync group AutoMix transition boundary diverged from shared plan (expected {expected_ms:.2} ms)"
                    );
                    self.abort_with_pause(&msg).await;
                    return Err(BridgeError::SyncFault(msg));
                }
            }
        }
        Ok(())
    }

    /// Triggers coordinated gapless promotion across all members (`>= 0.75s` before track EOF).
    pub async fn advance_gapless(
        &mut self,
        current_entry_id: &str,
        next_entry_id: &str,
    ) -> BridgeResult<()> {
        for m in &self.members {
            m.output
                .advance_gapless(current_entry_id, next_entry_id)
                .await?;
        }
        self.advancing_entry_id = Some(next_entry_id.to_string());
        Ok(())
    }

    /// Executes 2-phase collective AutoMix across leader (`members[0]`) and all follower outputs:
    /// Phase 1: `leader.select -> followers.bind`
    /// Phase 2: `parallel prepareMaterials -> synchronized submit`.
    pub async fn run_collective_automix(
        &mut self,
        current_entry_id: &str,
        next_entry_id: &str,
        mode: &str,
    ) -> BridgeResult<Option<BridgeAutoMixPlan>> {
        if self.members.len() < 2 {
            return Ok(None);
        }
        let leader = &self.members[0].output;
        let Some(plan) = leader
            .select_automix(current_entry_id, next_entry_id, mode)
            .await?
        else {
            return Ok(None);
        };
        if plan.current_entry_id != current_entry_id || plan.next_entry_id != next_entry_id {
            for m in &self.members {
                let _ = m.output.cancel_automix().await;
            }
            return Err(BridgeError::SyncFault(
                "shared_source_binding_mismatch".into(),
            ));
        }

        // Phase 1: Bind leader's exact plan onto every follower output.
        for follower in &self.members[1..] {
            if let Err(e) = follower.output.bind_automix_selection(&plan).await {
                for m in &self.members {
                    let _ = m.output.cancel_automix().await;
                }
                return Err(e);
            }
        }

        // Phase 2: Prepare materials across all members, then submit together.
        for m in &self.members {
            if let Err(e) = m.output.prepare_automix_materials(&plan).await {
                for m in &self.members {
                    let _ = m.output.cancel_automix().await;
                }
                return Err(e);
            }
        }
        for m in &self.members {
            if let Err(e) = m.output.submit_automix(&plan).await {
                for m in &self.members {
                    let _ = m.output.cancel_automix().await;
                }
                let msg = format!(
                    "collective AutoMix partial submit failure on {}: {e}",
                    m.output.zone_id()
                );
                self.abort_with_pause(&msg).await;
                return Err(BridgeError::SyncFault(msg));
            }
        }

        // Preserve controller integrator/filter seeds across upcoming gapless transition.
        let _seeds: Vec<BridgeSyncSeed> = self
            .members
            .iter()
            .map(|m| m.controller.export_seed())
            .collect();
        self.set_submitted_automix(Some(plan.clone()));
        Ok(Some(plan))
    }

    /// Returns currently committed collective AutoMix plan if active.
    #[must_use]
    pub fn submitted_automix(&self) -> Option<&BridgeAutoMixPlan> {
        self.submitted_automix.as_ref()
    }

    /// Pauses all member outputs and stops coordination cleanly.
    pub async fn pause(&mut self) -> BridgeResult<()> {
        self.submitted_automix = None;
        self.submitted_automix_serial = 0;
        self.advancing_entry_id = None;
        for m in &self.members {
            let _ = m.output.cancel_automix().await;
        }
        let mut failed = Vec::new();
        for m in &self.members {
            if let Err(e) = m.output.pause().await {
                failed.push(format!("{}: {e}", m.output.zone_id()));
            }
        }
        if !failed.is_empty() {
            let reason = format!("部分输出桥未确认暂停：{}", failed.join("；"));
            self.state.phase = SyncGroupPhase::Failed;
            self.state.error = Some(reason.clone());
            return Err(BridgeError::SyncFault(reason));
        }
        self.state.error = None;
        self.state.phase = SyncGroupPhase::Paused;
        Ok(())
    }

    async fn abort_with_pause(&mut self, reason: &str) {
        self.submitted_automix = None;
        self.submitted_automix_serial = 0;
        self.advancing_entry_id = None;
        for m in &self.members {
            let _ = m.output.cancel_automix().await;
            let _ = m.output.pause().await;
        }
        self.state.phase = SyncGroupPhase::Failed;
        self.state.error = Some(reason.to_string());
    }
}
