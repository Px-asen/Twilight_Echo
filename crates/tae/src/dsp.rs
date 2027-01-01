//! Unified DSP Graph orchestrator, scene resolution, OPRA merge, and equal-loudness A/B audition.

use crate::error::{TaeError, TaeResult};
use crate::ffi::Engine;
use crate::types::{
    AudioProcessingSettings, DitherMode, DspGraphConfig, DspGraphStatus, DspNode, DspNodeType,
    DsdMode, EqBand, LoudnessAnalysisOptions, OutputStageConfig, PlaybackInfo, ResampleFilter, ResamplerQuality,
    TargetSampleRate, TargetSampleRateMode,
};
use crate::vst3::Vst3CatalogService;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Equal-loudness calibration target tolerance matching `DspAuditionManager`.
pub const AUDITION_TOLERANCE_LU: f64 = 0.1;
/// Hard true-peak ceiling enforced during equal-loudness A/B calibration (`-0.99 dBTP`).
pub const AUDITION_MAX_TRUE_PEAK_DB: f64 = -0.99;
/// Maximum closed-loop calibration passes per audition session.
pub const AUDITION_MAX_PASSES: usize = 4;

/// Rule criteria matching Electron `DspSceneRule` (`src/shared/dspGraph.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspSceneRule {
    #[serde(default)]
    pub device_ids: Vec<String>,
    #[serde(default)]
    pub backends: Vec<String>,
    #[serde(default)]
    pub channel_layouts: Vec<String>,
    #[serde(default)]
    pub source_kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sample_rate: Option<u32>,
}

impl DspSceneRule {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.device_ids.is_empty()
            && self.backends.is_empty()
            && self.channel_layouts.is_empty()
            && self.source_kinds.is_empty()
            && self.min_sample_rate.is_none()
            && self.max_sample_rate.is_none()
    }
}

/// Runtime context evaluated against [`DspSceneRule`] & legacy scene matchers.
#[derive(Debug, Clone, Default)]
pub struct DspSceneContext<'a> {
    pub device_id: Option<&'a str>,
    pub backend: Option<&'a str>,
    pub channel_layout: Option<&'a str>,
    pub source_kind: Option<&'a str>,
    pub sample_rate_hz: Option<u32>,
    pub genre: Option<&'a str>,
}

/// Named DSP scene preset bindable to devices, genres, or pinned manually.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspScene {
    /// Keep unedited source metadata (plugin references, scene rules, platform settings).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub priority: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_match: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre_match: Option<String>,
    pub graph: DspGraphConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equalizer_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossfeed_enabled: Option<bool>,
}

impl DspScene {
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.extra
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.extra.insert("enabled".into(), Value::Bool(enabled));
    }

    #[must_use]
    pub fn rules(&self) -> DspSceneRule {
        self.extra
            .get("rules")
            .and_then(|v| serde_json::from_value::<DspSceneRule>(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn set_rules(&mut self, rules: &DspSceneRule) {
        if let Ok(val) = serde_json::to_value(rules) {
            self.extra.insert("rules".into(), val);
        }
    }
}

/// Open/Headphone AutoEQ / OPRA parametric EQ compensation profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpraProfile {
    pub id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub preamp_db: f64,
    #[serde(default)]
    pub bands: Vec<EqBand>,
}

/// Active audition branch selection (`DryReference` A vs `ProcessedCalibrated` B).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AuditionBranch {
    #[default]
    A,
    B,
}

/// Calibration diagnostics & live state exposed by [`DspAuditionManager`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AuditionStatus {
    pub active: bool,
    pub branch: AuditionBranch,
    pub calibrated: bool,
    pub passes_used: usize,
    pub reference_lufs: f64,
    pub reference_true_peak_db: f64,
    pub wet_lufs: f64,
    pub wet_true_peak_db: f64,
    pub compensation_gain_db: f64,
    pub residual_error_lu: f64,
    pub crossfade_ms: u32,
    #[serde(default)]
    pub source: String,
}

/// The complete graph and processing settings. UI projections are deliberately not writable graphs.
#[derive(Debug, Clone, PartialEq)]
pub struct RackState {
    pub scene_id: Option<String>,
    pub processing: AudioProcessingSettings,
    pub graph: DspGraphConfig,
}

impl DspGraphConfig {
    /// Seed a missing EQ from the editable settings, never from the OPRA overlay.
    pub fn ensure_equalizer(&mut self, processing: &AudioProcessingSettings) -> &mut DspNode {
        let index = self.nodes.iter().position(|n| n.node_type == DspNodeType::Equalizer)
            .unwrap_or_else(|| {
                let mut serial = 1;
                while self.nodes.iter().any(|n| n.id == format!("equalizer-{serial}")) {
                    serial += 1;
                }
                // ABI v1 plugins must stay at the end of the rack.
                let index = self.nodes.iter().position(|n| {
                    n.node_type == DspNodeType::NativePlugin
                        && n.extra.get("pluginAbiVersion").and_then(Value::as_u64) == Some(1)
                }).unwrap_or(self.nodes.len());
                self.nodes.insert(index, DspNode {
                    id: format!("equalizer-{serial}"),
                    node_type: DspNodeType::Equalizer,
                    enabled: true,
                    bypassed: false,
                    params: Map::from_iter([
                        ("mode".into(), processing.eq_mode.clone().into()),
                        ("preampDb".into(), processing.eq_preamp.into()),
                        ("bands".into(), serde_json::json!(processing.eq_bands)),
                    ]),
                    label: None,
                    extra: Map::new(),
                });
                index
            });
        &mut self.nodes[index]
    }
}

impl RackState {
    /// Explicit EQ enable or curve application, not a passive settings restore.
    pub fn enable_equalizer(&mut self) -> &mut DspNode {
        self.processing.dsp_enabled = true;
        self.processing.direct_mode = false;
        self.processing.eq_enabled = true;
        self.graph.enabled = true;
        self.graph.bypass_all = false;
        let node = self.graph.ensure_equalizer(&self.processing);
        node.enabled = true;
        node.bypassed = false;
        node
    }

    /// Commit an explicitly selected preset or imported curve without replacing
    /// the node's identity, position or unrelated parameters.
    pub fn apply_equalizer_curve(&mut self, asset_id: Option<String>) {
        let mode = self.processing.eq_mode.clone();
        let preamp = self.processing.eq_preamp;
        let bands = serde_json::json!(self.processing.eq_bands);
        let params = &mut self.enable_equalizer().params;
        params.insert("mode".into(), mode.into());
        params.insert("preampDb".into(), preamp.into());
        params.insert("bands".into(), bands);
        if let Some(id) = asset_id {
            params.insert("correctionAssetId".into(), id.into());
        } else {
            params.remove("correctionAssetId");
        }
    }
}

struct OrchestratorState {
    submitted_revision: u64,
    direct_restore_rate: Option<f64>,
    compensation: Option<OpraProfile>,
    processing: AudioProcessingSettings,
    graph: DspGraphConfig,
    ir_assets: BTreeMap<String, PathBuf>,
    scenes: Vec<DspScene>,
    pinned_scene_id: Option<String>,
    active_scene_id: Option<String>,
    active_scene_dirty: bool,
    scene_waiting_for_pcm: bool,
    ack_timeout: Duration,
}

/// Coordinates [`Engine::apply_dsp_state`], revision ACKs, scenes, OPRA merge, and VST3 resolution.
pub struct DspOrchestrator {
    engine: Engine,
    vst3_catalog: Arc<Vst3CatalogService>,
    revision: AtomicU64,
    state: Mutex<OrchestratorState>,
}

impl DspOrchestrator {
    /// Creates a DSP orchestrator bound to `engine` and `vst3_catalog`.
    #[must_use]
    pub fn new(engine: Engine, vst3_catalog: Arc<Vst3CatalogService>) -> Self {
        Self {
            engine,
            vst3_catalog,
            revision: AtomicU64::new(1),
            state: Mutex::new(OrchestratorState {
                submitted_revision: 0,
                direct_restore_rate: None,
                compensation: None,
                processing: AudioProcessingSettings::default(),
                graph: DspGraphConfig::default(),
                ir_assets: BTreeMap::new(),
                scenes: Vec::new(),
                pinned_scene_id: None,
                active_scene_id: None,
                active_scene_dirty: false,
                scene_waiting_for_pcm: false,
                ack_timeout: Duration::from_millis(500),
            }),
        }
    }

    /// Initialize the saved overlay on a newly constructed engine before its first restore.
    pub fn set_profile_for_initial_restore(&self, profile:Option<OpraProfile>){self.state.lock().compensation=profile;}

    /// Sets the active `sceneId` included in `TAE_ApplyDspState`.
    pub fn set_active_scene_id(&self, scene_id: Option<String>) {
        self.state.lock().active_scene_id = scene_id;
    }

    /// Registers an impulse-response asset ID mapped to a local `.wav`/`.flac` path.
    pub fn register_ir_asset(&self, asset_id: impl Into<String>, path: impl Into<PathBuf>) {
        self.state
            .lock()
            .ir_assets
            .insert(asset_id.into(), path.into());
    }

    /// Replaces registered DSP scenes.
    pub fn set_scenes(&self, scenes: Vec<DspScene>) {
        self.state.lock().scenes = scenes;
    }

    /// Pins (or clears with `None`) a specific scene ID over automatic device/genre matching.
    pub fn pin_scene(&self, scene_id: Option<String>) {
        self.state.lock().pinned_scene_id = scene_id;
    }

    /// Returns the currently pinned scene ID, if any.
    #[must_use]
    pub fn pinned_scene_id(&self) -> Option<String> {
        self.state.lock().pinned_scene_id.clone()
    }

    /// Replaces registered scenes & pinned scene ID, returning `true` if either changed.
    /// Marks `active_scene_dirty` if the currently active/pinned scene's DSP graph or EQ/crossfeed
    /// flags changed.
    pub fn sync_scenes(&self, scenes: Vec<DspScene>, pinned_scene_id: Option<String>) -> bool {
        let mut st = self.state.lock();
        let changed = st.scenes != scenes || st.pinned_scene_id != pinned_scene_id;
        let active_id = st
            .active_scene_id
            .as_deref()
            .or(st.pinned_scene_id.as_deref())
            .or(pinned_scene_id.as_deref());
        if let Some(aid) = active_id {
            let old_scene = st.scenes.iter().find(|s| s.id == aid);
            let new_scene = scenes.iter().find(|s| s.id == aid);
            let active_changed = match (old_scene, new_scene) {
                (Some(old_s), Some(new_s)) => {
                    old_s.graph != new_s.graph
                        || old_s.equalizer_enabled != new_s.equalizer_enabled
                        || old_s.crossfeed_enabled != new_s.crossfeed_enabled
                }
                (None, Some(_)) => true,
                _ => false,
            };
            if active_changed {
                st.active_scene_dirty = true;
            }
        }
        st.scenes = scenes;
        st.pinned_scene_id = pinned_scene_id;
        changed
    }

    /// Consumes and returns whether the active scene's graph/toggles changed since last apply.
    #[must_use]
    pub fn take_active_scene_dirty(&self) -> bool {
        let mut st = self.state.lock();
        std::mem::take(&mut st.active_scene_dirty)
    }

    /// Reconcile the live rack, not the saved scene template, after a route or track change.
    pub fn sync_scene_transport(&self, info: &PlaybackInfo) -> TaeResult<()> {
        let mut st = self.state.lock();
        let id = st.active_scene_id.as_ref().or(st.pinned_scene_id.as_ref());
        let scene = id.and_then(|id| st.scenes.iter().find(|s| &s.id == id));
        let wait = scene_uses_dsp(&st.processing, &st.graph, scene)
            && needs_dsd_pcm_fallback(info, st.processing.dsd_output_mode);
        if wait != st.scene_waiting_for_pcm {
            let mut rack = Self::snapshot_locked(&st);
            self.apply_locked(&mut st, &mut rack.processing, &mut rack.graph, false)?;
        }
        Ok(())
    }

    /// Resolves the active scene given optional device stable ID and track genre.
    #[must_use]
    pub fn resolve_scene(
        &self,
        device_stable_id: Option<&str>,
        genre: Option<&str>,
    ) -> Option<DspScene> {
        self.resolve_scene_for_context(&DspSceneContext {
            device_id: device_stable_id,
            genre,
            ..Default::default()
        })
    }

    /// Resolves the active scene evaluating `pinned_scene_id`, `enabled`, `DspSceneRule`,
    /// legacy `device_match`/`genre_match`, and descending `priority`.
    #[must_use]
    pub fn resolve_scene_for_context(&self, ctx: &DspSceneContext<'_>) -> Option<DspScene> {
        let st = self.state.lock();
        if let Some(pinned) = &st.pinned_scene_id
            && let Some(found) = st.scenes.iter().find(|s| &s.id == pinned)
        {
            return Some(found.clone());
        }
        let matches_list = |patterns: &[String], actual: Option<&str>| -> bool {
            if patterns.is_empty() {
                return true;
            }
            let Some(actual) = actual.map(str::trim).filter(|s| !s.is_empty()) else {
                return false;
            };
            let actual_lc = actual.to_ascii_lowercase();
            patterns.iter().any(|pat| {
                let p = pat.trim().to_ascii_lowercase();
                !p.is_empty() && (actual_lc == p || actual_lc.contains(&p))
            })
        };
        let mut candidates: Vec<&DspScene> = st
            .scenes
            .iter()
            .filter(|scene| {
                if !scene.is_enabled() {
                    return false;
                }
                let rules = scene.rules();
                let dev_ok = match (&scene.device_match, ctx.device_id) {
                    (Some(pat), Some(actual)) => {
                        actual.eq_ignore_ascii_case(pat) || actual.contains(pat.as_str())
                    }
                    (Some(_), None) => false,
                    (None, _) => true,
                };
                let genre_ok = match (&scene.genre_match, ctx.genre) {
                    (Some(pat), Some(actual)) => actual
                        .to_ascii_lowercase()
                        .contains(&pat.to_ascii_lowercase()),
                    (Some(_), None) => false,
                    (None, _) => true,
                };
                let rate_ok = match (rules.min_sample_rate, rules.max_sample_rate, ctx.sample_rate_hz) {
                    (None, None, _) => true,
                    (_, _, None) => false,
                    (min_r, max_r, Some(hz)) => {
                        min_r.is_none_or(|m| hz >= m) && max_r.is_none_or(|m| hz <= m)
                    }
                };
                dev_ok
                    && genre_ok
                    && matches_list(&rules.device_ids, ctx.device_id)
                    && matches_list(&rules.backends, ctx.backend)
                    && matches_list(&rules.channel_layouts, ctx.channel_layout)
                    && matches_list(&rules.source_kinds, ctx.source_kind)
                    && rate_ok
            })
            .collect();
        candidates.sort_by_key(|a| std::cmp::Reverse(a.priority));
        candidates.first().map(|s| (*s).clone())
    }

    /// Direct mode holds hardware playback at unity and remembers the last requested rate.
    pub fn request_playback_rate(&self, rate: f64) -> TaeResult<f64> {
        let mut st = self.state.lock();
        let effective = if st.processing.direct_mode { 1. } else { rate };
        self.engine.set_playback_rate(effective)?;
        let acknowledged = self.engine.playback_info()?.playback_rate;
        if st.processing.direct_mode {
            st.direct_restore_rate = Some(rate);
        }
        Ok(acknowledged)
    }

    /// Current processing snapshot.
    #[must_use]
    pub fn processing(&self) -> AudioProcessingSettings {
        self.state.lock().processing.clone()
    }

    /// Current unified graph snapshot.
    #[must_use]
    pub fn graph(&self) -> DspGraphConfig {
        self.state.lock().graph.clone()
    }

    /// Applies unified DSP graph & processing atomically, returning the native [`DspGraphStatus`] ACK.
    pub fn apply_state(
        &self,
        mut processing: AudioProcessingSettings,
        mut graph: DspGraphConfig,
        wait_ack: bool,
    ) -> TaeResult<DspGraphStatus> {
        let mut st = self.state.lock();
        self.apply_locked(&mut st, &mut processing, &mut graph, wait_ack)
    }

    fn apply_locked(
        &self,
        st: &mut OrchestratorState,
        processing: &mut AudioProcessingSettings,
        graph: &mut DspGraphConfig,
        wait_ack: bool,
    ) -> TaeResult<DspGraphStatus> {
        normalize_and_materialize_graph(graph, &st.ir_assets, &self.vst3_catalog);
        sync_processing_and_direct_mode(processing, graph);
        let rev = self.revision.fetch_add(1, Ordering::AcqRel);
        let scene_id = st
            .active_scene_id
            .as_deref()
            .or(st.pinned_scene_id.as_deref());
        let change = processing.direct_mode != st.processing.direct_mode;
        let previous = if change {
            Some(self.engine.playback_info()?.playback_rate)
        } else {
            None
        };
        if let Some(previous) = previous {
            self.engine.set_playback_rate(if processing.direct_mode {
                1.
            } else {
                st.direct_restore_rate.unwrap_or(previous)
            })?;
        }
        let applied = (|| -> TaeResult<(DspGraphStatus, bool)> {
            let (effective, overlay) = compensated_payload(processing, graph, st.compensation.as_ref());
            let scene = scene_id.and_then(|id| st.scenes.iter().find(|s| s.id == id));
            let info = self.engine.playback_info()?;
            let (effective_graph, requires_pcm, _) =
                project_scene_graph(&effective, overlay.as_ref().unwrap_or(graph), scene, &info);
            let effective = if requires_pcm {
                let mut bypass = effective;
                bypass.dsp_enabled = false;
                effective_processing_for_payload(&bypass)
            } else {
                effective
            };
            self.engine.apply_dsp_state(rev, &effective, &effective_graph, "replace", scene_id)?;
            let status = if wait_ack {
                self.engine.wait_dsp_revision(rev, st.ack_timeout)?
            } else {
                self.engine.dsp_graph_status()?
            };
            Ok((status, requires_pcm))
        })();
        let (status, requires_pcm) = match applied {
            Ok(status) => status,
            Err(e) => {
                if let Some(previous) = previous {
                    self.engine.set_playback_rate(previous)?;
                }
                return Err(e);
            }
        };
        if let Some(previous) = previous {
            st.direct_restore_rate = processing.direct_mode.then_some(previous);
        }
        st.submitted_revision = rev;
        st.scene_waiting_for_pcm = requires_pcm;
        st.processing = processing.clone();
        st.graph = graph.clone();
        st.active_scene_dirty = false;
        Ok(status)
    }

    pub fn rack_state(&self) -> RackState {
        let st = self.state.lock();
        Self::snapshot_locked(&st)
    }

    /// Hold the rack lane while replacing the native engine and reapply the confirmed intent.
    pub fn recover_engine(&self, reset:impl FnOnce()->TaeResult<()>)->TaeResult<DspGraphStatus> {
        let mut st=self.state.lock();
        let mut processing=st.processing.clone();let mut graph=st.graph.clone();
        reset()?;
        self.apply_locked(&mut st,&mut processing,&mut graph,true)
    }

    /// The transport can skip a sample while a DSP transaction is waiting on acknowledgement.
    pub fn try_loudnorm_settings(&self) -> Option<Option<(f64, f64, f64, bool)>> {
        self.state.try_lock().map(|s| {
            let p=&s.processing;
            let node=s.graph.nodes.iter().find(|n|n.node_type==DspNodeType::ReplayGain);
            let selected=node.and_then(|n|n.params.get("mode")?.as_str())
                .map_or(p.volume_normalization==crate::ReplayGainMode::Loudnorm, |m|m=="loudnorm");
            let value=|key:&str,fallback|node.and_then(|n|n.params.get(key)?.as_f64()).unwrap_or(fallback);
            selected.then(||(value("targetLufs",p.loudnorm_target_lufs),value("truePeakCeilingDb",p.loudnorm_true_peak_ceiling_db),value("preampDb",p.replay_gain_preamp),p.dsp_enabled&&!p.direct_mode&&!s.graph.bypass_all&&node.is_none_or(|n|n.enabled&&!n.bypassed)))
        })
    }

    /// Poll a drawer without parking the UI behind a pending native ACK or settings write.
    pub fn try_rack_state(&self) -> Option<RackState> {
        self.state.try_lock().map(|st| Self::snapshot_locked(&st))
    }

    /// The graph backing the editor and the native acknowledgement come from the same revision.
    pub fn confirmed_rack(&self) -> TaeResult<(RackState, DspGraphStatus)> {
        let st = self.state.lock();
        let ack = self
            .engine
            .wait_dsp_revision(st.submitted_revision, st.ack_timeout)?;
        Ok((Self::snapshot_locked(&st), ack))
    }

    /// [`Self::confirmed_rack`] without waiting: `None` while another transaction holds the rack
    /// lane or the engine has not yet acknowledged the submitted revision (e.g. a slow output
    /// device is still opening), so a UI caller can fall back to waiting off-thread.
    pub fn try_confirmed_rack(&self) -> Option<TaeResult<(RackState, DspGraphStatus)>> {
        let st = self.state.try_lock()?;
        match self.engine.dsp_graph_status() {
            Ok(status) if crate::ffi::dsp_revision_confirmed(&status, st.submitted_revision) => {
                Some(Ok((Self::snapshot_locked(&st), status)))
            }
            Ok(_) => None,
            Err(e) => Some(Err(e)),
        }
    }

    fn snapshot_locked(st: &OrchestratorState) -> RackState {
        RackState {
            scene_id: st
                .active_scene_id
                .clone()
                .or_else(|| st.pinned_scene_id.clone()),
            processing: st.processing.clone(),
            graph: st.graph.clone(),
        }
    }

    /// Compare, acknowledge the exact replacement, and durably store it as one serialized edit.
    /// A rejected edit cannot overwrite a concurrent editor. Restore audio if ACK or storage fails.
    pub fn commit_rack(
        &self,
        base: &RackState,
        draft: RackState,
        persist: impl FnOnce(&RackState) -> TaeResult<()>,
    ) -> TaeResult<(RackState, DspGraphStatus)> {
        self.commit_rack_with_compensation(base,draft,None,persist)
    }
    /// Selects and edits a scene in the same ACK/storage transaction as its complete rack.
    /// The normal rack editor deliberately cannot change scene identity.
    pub fn commit_scene_rack(
        &self,
        base: &RackState,
        mut draft: RackState,
        scenes: Vec<DspScene>,
        pinned: Option<String>,
        persist: impl FnOnce(&RackState) -> TaeResult<()>,
    ) -> TaeResult<(RackState, DspGraphStatus)> {
        let mut st = self.state.lock();
        if Self::snapshot_locked(&st) != *base {
            return Err(TaeError::EngineOperation("效果链已由其他操作更改，请重新读取".into()));
        }
        if draft.scene_id.as_ref().is_some_and(|id| !scenes.iter().any(|s| &s.id == id))
            || pinned.as_ref().is_some_and(|id| !scenes.iter().any(|s| &s.id == id)) {
            return Err(TaeError::EngineOperation("所选 DSP 场景已不存在".into()));
        }
        self.engine.wait_dsp_revision(st.submitted_revision, st.ack_timeout)?;
        let previous_scenes = std::mem::replace(&mut st.scenes, scenes);
        let previous_pin = std::mem::replace(&mut st.pinned_scene_id, pinned);
        let previous_active = std::mem::replace(&mut st.active_scene_id, draft.scene_id.clone());
        let previous_dirty = st.active_scene_dirty;
        let result = self.apply_locked(&mut st, &mut draft.processing, &mut draft.graph, true)
            .and_then(|ack| { persist(&draft)?; Ok(ack) });
        match result {
            Ok(ack) => {
                if let Some(id)=&draft.scene_id && let Some(scene)=st.scenes.iter_mut().find(|s|&s.id==id) { scene.graph=draft.graph.clone(); }
                Ok((draft, ack))
            },
            Err(error) => {
                st.scenes = previous_scenes;
                st.pinned_scene_id = previous_pin;
                st.active_scene_id = previous_active;
                let mut restore = base.clone();
                let restored = self.apply_locked(&mut st, &mut restore.processing, &mut restore.graph, true);
                st.active_scene_dirty = previous_dirty;
                if let Err(restore_error) = restored {
                    return Err(TaeError::EngineOperation(format!("{error}；恢复原场景未得到确认：{restore_error}")));
                }
                Err(error)
            }
        }
    }
    /// None retains the current contribution. Some(None) removes it without touching manual EQ.
    pub fn commit_rack_with_compensation(
        &self,base:&RackState,mut draft:RackState,
        correction:Option<Option<OpraProfile>>,persist:impl FnOnce(&RackState)->TaeResult<()>,
    )->TaeResult<(RackState,DspGraphStatus)>{
        let mut st=self.state.lock();
        if base.processing != st.processing
            || base.graph != st.graph
            || base.scene_id.as_ref() != st.active_scene_id.as_ref().or(st.pinned_scene_id.as_ref())
            || draft.scene_id != base.scene_id
        {
            return Err(TaeError::EngineOperation(
                "效果链已由其他操作更改，请还原草稿后重试".into(),
            ));
        }
        self.engine
            .wait_dsp_revision(st.submitted_revision, st.ack_timeout)?;
        if matches!(&correction, Some(Some(profile)) if !profile.bands.is_empty()) {
            draft.enable_equalizer();
        } else {
            let previous = base.graph.nodes.iter().find(|n| n.node_type == DspNodeType::Equalizer);
            let current = draft.graph.nodes.iter_mut().find(|n| n.node_type == DspNodeType::Equalizer);
            let p = &mut draft.processing;
            match current {
                // Honor graph edits, including explicit removal. Mirror legacy-only edits
                // field by field so an untouched band retains its extension properties.
                Some(node) if previous == Some(&*node) => {
                    if p.eq_enabled != base.processing.eq_enabled {
                        node.enabled = p.eq_enabled;
                    }
                    if p.eq_mode != base.processing.eq_mode {
                        node.params.insert("mode".into(), p.eq_mode.clone().into());
                    }
                    if p.eq_preamp != base.processing.eq_preamp {
                        node.params.insert("preampDb".into(), p.eq_preamp.into());
                    }
                    if p.eq_bands != base.processing.eq_bands {
                        node.params.insert("bands".into(), serde_json::json!(p.eq_bands));
                    }
                }
                Some(node) => p.eq_enabled = node.enabled,
                None if previous.is_some() => p.eq_enabled = false,
                None if p.eq_enabled && draft.scene_id.is_none() => {
                    draft.graph.ensure_equalizer(p);
                }
                None => {}
            }
        }
        let previous_correction=st.compensation.clone();
        if let Some(profile)=correction {st.compensation=profile;}
        let result = self
            .apply_locked(&mut st, &mut draft.processing, &mut draft.graph, true)
            .and_then(|ack| {
                persist(&draft)?;
                Ok(ack)
            });
        match result {
            Ok(ack) => Ok((draft, ack)),
            Err(error) => {
                st.compensation=previous_correction;
                let mut previous = base.clone();
                if let Err(restore) =
                    self.apply_locked(&mut st, &mut previous.processing, &mut previous.graph, true)
                {
                    return Err(TaeError::EngineOperation(format!(
                        "{error}；恢复原效果链未得到确认：{restore}"
                    )));
                }
                Err(error)
            }
        }
    }

    /// Updates classic [`AudioProcessingSettings`] while preserving the active graph's
    /// `outputStage` and `stereoField` (`stereoImage`) configuration.
    pub fn apply_classic_processing(
        &self,
        next_processing: AudioProcessingSettings,
        wait_ack: bool,
    ) -> TaeResult<DspGraphStatus> {
        let mut graph = self.graph();
        let preserved_output_stage = graph.output_stage.clone();
        let preserved_stereo_nodes: Vec<DspNode> = graph
            .nodes
            .iter()
            .filter(|n| n.node_type == DspNodeType::StereoField)
            .cloned()
            .collect();

        // Update classic mirror nodes if present while preserving outputStage + stereoField nodes.
        if next_processing.eq_enabled {
            graph.ensure_equalizer(&next_processing);
        }
        for node in &mut graph.nodes {
            match node.node_type {
                DspNodeType::Equalizer => {
                    node.enabled = next_processing.eq_enabled;
                    node.params.insert("mode".into(), next_processing.eq_mode.clone().into());
                    node.params.insert("preampDb".into(), next_processing.eq_preamp.into());
                    if let Ok(bands_val) = serde_json::to_value(&next_processing.eq_bands) {
                        node.params.insert("bands".into(), bands_val);
                    }
                }
                DspNodeType::Crossfeed => {
                    node.enabled = next_processing.crossfeed_enabled;
                    node.params.insert(
                        "strength".into(),
                        Value::from(next_processing.crossfeed_strength),
                    );
                }
                DspNodeType::Convolver => {
                    node.enabled = next_processing.convolver_enabled;
                    if !next_processing.convolver_ir_path.is_empty() {
                        node.params.insert(
                            "impulseResponsePath".into(),
                            Value::String(next_processing.convolver_ir_path.clone()),
                        );
                    }
                    node.params
                        .insert("wet".into(), Value::from(next_processing.convolver_wet));
                }
                DspNodeType::Limiter => {
                    node.enabled = next_processing.true_peak_limiter_enabled;
                    node.params.insert(
                        "ceilingDb".into(),
                        Value::from(next_processing.true_peak_ceiling_db),
                    );
                }
                _ => {}
            }
        }
        // Re-ensure preserved stereoField nodes & outputStage remain intact.
        for stereo in preserved_stereo_nodes {
            if !graph.nodes.iter().any(|n| n.id == stereo.id) {
                graph.nodes.push(stereo);
            }
        }
        graph.output_stage = preserved_output_stage;
        self.apply_state(next_processing, graph, wait_ack)
    }

    /// Merges an OPRA headphone compensation curve into the current graph's `equalizer` node
    /// without clobbering `outputStage` or unrelated nodes.
    pub fn apply_opra_profile(
        &self,
        opra: &OpraProfile,
        replace_existing_opra_only: bool,
        wait_ack: bool,
    ) -> TaeResult<DspGraphStatus> {
        let mut graph = self.graph();
        let mut processing = self.processing();
        merge_opra_equalizer(&mut graph, opra, replace_existing_opra_only);
        graph.enabled = true;
        processing.eq_enabled = true;
        processing.dsp_enabled = true;
        self.apply_state(processing, graph, wait_ack)
    }
}

/// Enforces built-in singleton node rules, resolves convolver IR asset IDs, and materializes VST3 nodes.
pub fn normalize_and_materialize_graph(
    graph: &mut DspGraphConfig,
    ir_assets: &BTreeMap<String, PathBuf>,
    vst3_catalog: &Vst3CatalogService,
) {
    let mut seen_singletons: HashSet<DspNodeType> = HashSet::new();
    let mut normalized_nodes = Vec::with_capacity(graph.nodes.len());

    // Keep last occurrence for singletons if duplicates exist by iterating backwards, or preserve
    // first occurrence in pipeline order. Here we deduplicate keeping first occurrence cleanly.
    for mut node in std::mem::take(&mut graph.nodes) {
        if !node.node_type.allows_multiple() && !seen_singletons.insert(node.node_type) {
            continue;
        }
        if node.node_type == DspNodeType::Convolver {
            materialize_convolver_node(&mut node, ir_assets);
        } else if node.node_type == DspNodeType::Vst3Plugin {
            vst3_catalog.materialize_dsp_node(&mut node);
        }
        normalized_nodes.push(node);
    }
    graph.nodes = normalized_nodes;
}

fn materialize_convolver_node(node: &mut DspNode, ir_assets: &BTreeMap<String, PathBuf>) {
    let existing_path = node
        .params
        .get("impulseResponsePath")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if existing_path.is_empty() {
        if let Some(asset_id) = node
            .params
            .get("impulseResponseAssetId")
            .or_else(|| node.params.get("impulseAssetId"))
            .and_then(Value::as_str)
        {
            if let Some(resolved) = ir_assets.get(asset_id.trim()) {
                node.params.insert(
                    "impulseResponsePath".into(),
                    Value::String(resolved.to_string_lossy().into_owned()),
                );
            }
        }
    }
}

/// Match the source orchestrator's effectiveProcessingForPayload: bypass runtime effects
/// without erasing the user's stored settings, including transition duration.
fn compensated_payload(processing:&AudioProcessingSettings, graph:&DspGraphConfig, profile:Option<&OpraProfile>)->(AudioProcessingSettings,Option<DspGraphConfig>){
    let mut effective=effective_processing_for_payload(processing);
    let Some(profile)=profile.filter(|p|!p.bands.is_empty() && effective.dsp_enabled && effective.eq_enabled && !effective.direct_mode) else{return (effective,None);};
    let node=graph.nodes.iter().find(|n|n.node_type==DspNodeType::Equalizer);
    if node.is_some_and(|n|!n.enabled||n.bypassed){return (effective,None);}
    let manual_bands=node.and_then(|n|n.params.get("bands")).and_then(|v|serde_json::from_value::<Vec<EqBand>>(v.clone()).ok()).unwrap_or_else(||effective.eq_bands.clone());
    let manual_pre=node.and_then(|n|n.params.get("preampDb")).and_then(|v|v.as_f64()).unwrap_or(effective.eq_preamp);
    effective.eq_mode="parametric".into();effective.eq_preamp=(manual_pre+profile.preamp_db).clamp(-24.,24.);
    effective.eq_bands=profile.bands.iter().chain(&manual_bands).take(32).cloned().collect();
    let overlay=node.map(|_|{let mut overlay=graph.clone();let n=overlay.nodes.iter_mut().find(|n|n.node_type==DspNodeType::Equalizer).unwrap();
       n.params.insert("mode".into(),"parametric".into());n.params.insert("preampDb".into(),effective.eq_preamp.into());n.params.insert("bands".into(),serde_json::json!(effective.eq_bands));overlay});
    (effective,overlay)
}

pub fn effective_processing_for_payload(processing:&AudioProcessingSettings)->AudioProcessingSettings {
    let mut effective=processing.clone();
    if !processing.dsp_enabled || processing.direct_mode {
        effective.dsp_enabled=false;
        effective.eq_enabled=false;
        effective.volume_normalization=crate::ReplayGainMode::Off;
        effective.convolver_enabled=false;
        effective.crossfeed_enabled=false;
        effective.crossfeed_strength=0.;
        effective.crossfade_seconds=0.;
    }
    effective
}

fn sync_processing_and_direct_mode(
    processing: &mut AudioProcessingSettings,
    graph: &mut DspGraphConfig,
) {
    if processing.direct_mode || !processing.dsp_enabled {
        // Direct mode / master bypass disables DSP via `processing.dspEnabled = false`
        // (`DspChain.cpp:465,1127`) while preserving `processing.fftEnabled`.
        graph.bypass_all = true;
        processing.dsp_enabled = false;
        return;
    }
    if graph.bypass_all {
        processing.dsp_enabled = false;
    }
}

/// The engine also sets `is_dsd` for PCM modulated to DSD *after* processing.
/// A multibit source in that path still has a PCM rack. Zero means unknown.
fn dsd_source(info: &PlaybackInfo) -> bool {
    (info.is_dsd || info.output_info.is_dsd) && info.source_bit_depth <= 1
}

fn transport(info: &PlaybackInfo) -> &str {
    if info.dsd_mode.is_empty() { &info.output_info.dsd_mode } else { &info.dsd_mode }
}

pub fn dsd_passthrough(info: &PlaybackInfo) -> bool {
    dsd_source(info) && matches!(transport(info), "native" | "dop")
}

/// `is_dsd` survives conversion. Only a confirmed PCM path or an explicit PCM
/// selection permits a scene to run without interrupting a DSD transport.
pub fn needs_dsd_pcm_fallback(info: &PlaybackInfo, requested: DsdMode) -> bool {
    dsd_source(info) && requested != DsdMode::Pcm && transport(info) != "pcm"
}

fn scene_uses_dsp(
    processing: &AudioProcessingSettings,
    graph: &DspGraphConfig,
    scene: Option<&DspScene>,
) -> bool {
    if scene.is_none() || processing.direct_mode || !processing.dsp_enabled {
        return false;
    }
    let o = &graph.output_stage;
    graph.nodes.iter().any(|n| n.enabled && n.node_type != DspNodeType::LoudnessMeter)
        || (o.headroom_enabled && o.headroom_gain_db.abs() > 0.0001)
        || o.target_sample_rate_mode != TargetSampleRateMode::Device
        || o.target_sample_rate != TargetSampleRate::Device
        || o.resampler_quality != ResamplerQuality::Native
        || o.dither != DitherMode::Off
}

/// Effective graph, whether a switch to PCM needs confirmation, and whether
/// the active DSD scene uses the PCM path. No permission is written on fallback.
pub fn project_scene_graph(
    processing: &AudioProcessingSettings,
    graph: &DspGraphConfig,
    scene: Option<&DspScene>,
    info: &PlaybackInfo,
) -> (DspGraphConfig, bool, bool) {
    let candidate = dsd_source(info) && scene_uses_dsp(processing, graph, scene);
    let required = candidate && needs_dsd_pcm_fallback(info, processing.dsd_output_mode);
    let projected = if required || processing.direct_mode || !processing.dsp_enabled {
        DspGraphConfig { version: graph.version, enabled: true, ..Default::default() }
    } else {
        graph.clone()
    };
    (projected, required, candidate && !required)
}

/// Non-destructively merges OPRA bands into the active `equalizer` node (creating one if absent).
pub fn merge_opra_equalizer(
    graph: &mut DspGraphConfig,
    opra: &OpraProfile,
    replace_opra_only: bool,
) {
    if let Some(eq) = graph
        .nodes
        .iter_mut()
        .find(|n| n.node_type == DspNodeType::Equalizer)
    {
        eq.enabled = true;
        eq.params
            .insert("opraProfileId".into(), Value::String(opra.id.clone()));
        eq.params
            .insert("preampDb".into(), Value::from(opra.preamp_db));

        let mut merged_bands: Vec<Value> = if replace_opra_only {
            eq.params
                .get("bands")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|b| !b.get("opra").and_then(Value::as_bool).unwrap_or(false))
                .collect()
        } else {
            Vec::new()
        };

        for band in &opra.bands {
            if let Ok(mut val) = serde_json::to_value(band) {
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("opra".into(), Value::Bool(true));
                }
                merged_bands.push(val);
            }
        }
        eq.params.insert("bands".into(), Value::Array(merged_bands));
    } else {
        let mut params = Map::new();
        params.insert("opraProfileId".into(), Value::String(opra.id.clone()));
        params.insert("preampDb".into(), Value::from(opra.preamp_db));
        let bands: Vec<Value> = opra
            .bands
            .iter()
            .filter_map(|b| {
                let mut v = serde_json::to_value(b).ok()?;
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("opra".into(), Value::Bool(true));
                }
                Some(v)
            })
            .collect();
        params.insert("bands".into(), Value::Array(bands));
        graph.nodes.insert(
            0,
            DspNode {
                extra: Default::default(),
                id: "equalizer-opra".into(),
                node_type: DspNodeType::Equalizer,
                enabled: true,
                bypassed: false,
                params,
                label: Some(if opra.model.is_empty() {
                    "OPRA Equalizer".into()
                } else {
                    format!("OPRA: {}", opra.model)
                }),
            },
        );
    }
}

/// Builds an audition-compatible `DspGraphConfig` satisfying `LoudnessAnalyzer.cpp`:
/// native sample rate / no resampler conversion / dither off / at most one `equalizer` node.
#[must_use]
pub fn sanitize_audition_equalizer_graph(
    source_graph: &DspGraphConfig,
    compensation_gain_db: f64,
) -> DspGraphConfig {
    let mut eq_node = source_graph
        .nodes
        .iter()
        .find(|n| n.node_type == DspNodeType::Equalizer && n.enabled && !n.bypassed)
        .cloned()
        .unwrap_or_else(|| DspNode {
            extra: Default::default(),
            id: "audition-eq".into(),
            node_type: DspNodeType::Equalizer,
            enabled: true,
            bypassed: false,
            params: Map::new(),
            label: Some("Audition Calibration".into()),
        });
    eq_node.enabled = true;
    eq_node.bypassed = false;
    let base_preamp = eq_node
        .params
        .get("preampDb")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    eq_node.params.insert(
        "preampDb".into(),
        Value::from(base_preamp + compensation_gain_db),
    );

    DspGraphConfig {
        version: source_graph.version.max(1),
        enabled: true,
        bypass_all: false,
        nodes: vec![eq_node],
        output_stage: OutputStageConfig {
            target_sample_rate: TargetSampleRate::Device,
            target_sample_rate_mode: TargetSampleRateMode::Device,
            resampler_quality: ResamplerQuality::Native,
            resampler_phase: ResampleFilter::Linear,
            dither: DitherMode::Off,
            headroom_enabled: false,
            headroom_gain_db: -3.0,
            safety_clamp: true,
            bypass_when_dsd: true,
        },
        audition_transition: false,
    }
}

fn wav_header_channels(path: &std::path::Path) -> Option<u16> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 12];
    f.read_exact(&mut header).ok()?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return None;
    }
    let mut chunk_hdr = [0u8; 8];
    for _ in 0..32 {
        if f.read_exact(&mut chunk_hdr).is_err() {
            break;
        }
        let size = u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]);
        if &chunk_hdr[0..4] == b"fmt " {
            if size < 4 {
                return None;
            }
            let mut fmt_head = [0u8; 4];
            f.read_exact(&mut fmt_head).ok()?;
            return Some(u16::from_le_bytes([fmt_head[2], fmt_head[3]]));
        }
        let skip = i64::from(size) + i64::from(size & 1);
        if f.seek(SeekFrom::Current(skip)).is_err() {
            break;
        }
    }
    None
}

/// Validates Electron-parity pre-flight eligibility for equal-loudness A/B audition.
pub fn validate_audition_preflight(
    source: &str,
    info: Option<&crate::types::PlaybackInfo>,
    processing: &AudioProcessingSettings,
    graph: &DspGraphConfig,
) -> Result<(), String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("当前没有活动曲目".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("rtsp://")
        || lower.starts_with("smb://")
        || lower.starts_with("webdav://")
        || lower.starts_with("ftp://")
        || lower.starts_with("sftp://")
    {
        return Err("仅本地 PCM 曲目支持等响度 A/B 对比".into());
    }
    let file_part = trimmed
        .split_once("?area=")
        .map_or(trimmed, |(base, _)| base);
    let path = std::path::Path::new(file_part);
    if !path.is_file() {
        return Err("仅本地存在的 PCM 音频文件支持等响度 A/B 对比".into());
    }
    if let Some(ext) = path.extension().and_then(|e| e.to_str())
        && matches!(ext.to_ascii_lowercase().as_str(), "dsf" | "dff" | "iso")
    {
        return Err("DSD 音频不支持实时等响度 A/B 校准".into());
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        && let Some(ch) = wav_header_channels(path)
        && (ch == 0 || ch > 2)
    {
        return Err(format!("仅支持单声道或立体声 PCM（当前为 {ch} 声道）"));
    }

    if processing.crossfade_seconds > 0.0 {
        return Err("启用交叉淡化时不支持等响度 A/B 校准".into());
    }

    let stage = &graph.output_stage;
    if stage.target_sample_rate != TargetSampleRate::Device
        || stage.target_sample_rate_mode != TargetSampleRateMode::Device
        || stage.resampler_quality != ResamplerQuality::Native
        || stage.dither != DitherMode::Off
    {
        return Err("输出级重采样或抖动开启时不支持等响度 A/B 对比，请先关闭".into());
    }

    let active_nodes: Vec<&DspNode> = graph
        .nodes
        .iter()
        .filter(|n| n.enabled && !n.bypassed && n.node_type != DspNodeType::LoudnessMeter)
        .collect();
    if active_nodes.len() > 1
        || active_nodes
            .iter()
            .any(|n| n.node_type != DspNodeType::Equalizer)
    {
        return Err("等响度 A/B 对比仅支持无处理或单个内置 EQ 节点".into());
    }

    if let Some(pinfo) = info
        && pinfo.state != crate::types::PlaybackState::Stopped
        && (pinfo.state == crate::types::PlaybackState::Playing
            || pinfo.source.trim().is_empty()
            || pinfo.source.trim() == trimmed)
    {
        if pinfo.state == crate::types::PlaybackState::Playing
            && !pinfo.source.trim().is_empty()
            && pinfo.source.trim() != trimmed
        {
            return Err("当前活动播放音源与试听目标不一致".into());
        }
        let fmt_lc = format!(
            "{} {}",
            pinfo.output_info.actual_output_format, pinfo.actual_output_format
        )
        .to_ascii_lowercase();
        if pinfo.output_info.is_dsd || fmt_lc.contains("dsd") || fmt_lc.contains("dop") {
            return Err("DSD / DoP 输出不支持等响度 A/B 校准".into());
        }
        if (pinfo.source_sample_rate > 0
            && pinfo.actual_sample_rate > 0
            && pinfo.source_sample_rate != pinfo.actual_sample_rate)
            || pinfo.output_info.resampled
            || pinfo.output_info.conversion_info.sample_rate_converted
        {
            return Err("请先播放同采样率的本地单/双声道 PCM（不支持重采样）".into());
        }
        let routing = if !pinfo.output_info.channel_routing_mode.is_empty() {
            pinfo.output_info.channel_routing_mode.as_str()
        } else {
            pinfo.channel_routing_mode.as_str()
        };
        if !routing.is_empty() && !routing.eq_ignore_ascii_case("auto") {
            return Err("非自动声道路由模式下不支持等响度 A/B 校准".into());
        }
        let ch = if pinfo.decoded_channels > 0 {
            pinfo.decoded_channels
        } else {
            pinfo.source_channels
        };
        if ch > 2
            || (pinfo.decoded_channels > 0
                && pinfo.actual_channels > 0
                && pinfo.actual_channels != pinfo.decoded_channels)
        {
            return Err("仅支持声道数一致的单/双声道本地 PCM".into());
        }
        if pinfo.playback_rate > 0.0 && (pinfo.playback_rate - 1.0).abs() > 1.0e-4 {
            return Err("变速播放时不支持等响度 A/B 校准".into());
        }
        if pinfo.crossfade_active || pinfo.crossfade_mix_active || pinfo.crossfade_seconds > 0.0 {
            return Err("交叉淡化进行中不支持等响度 A/B 校准".into());
        }
    }
    Ok(())
}

struct AuditionState {
    status: AuditionStatus,
    base_processing: AudioProcessingSettings,
    base_graph: DspGraphConfig,
    pre_audition_processing: Option<AudioProcessingSettings>,
    pre_audition_graph: Option<DspGraphConfig>,
}

/// Manages equal-loudness A/B audition with 4-pass calibration (`<= 0.1 LU`, `<= -0.99 dBTP`).
pub struct DspAuditionManager {
    orchestrator: Arc<DspOrchestrator>,
    analysis_engine: Engine,
    state: Mutex<AuditionState>,
}

impl DspAuditionManager {
    /// Creates an audition manager backed by `orchestrator` and `analysis_engine`.
    #[must_use]
    pub fn new(orchestrator: Arc<DspOrchestrator>, analysis_engine: Engine) -> Self {
        Self {
            orchestrator,
            analysis_engine,
            state: Mutex::new(AuditionState {
                status: AuditionStatus::default(),
                base_processing: AudioProcessingSettings::default(),
                base_graph: DspGraphConfig::default(),
                pre_audition_processing: None,
                pre_audition_graph: None,
            }),
        }
    }

    /// Current A/B audition status snapshot.
    #[must_use]
    pub fn status(&self) -> AuditionStatus {
        self.state.lock().status.clone()
    }

    /// Runs 4-pass equal-loudness calibration comparing dry reference vs processed EQ curve
    /// over `[start_seconds, end_seconds]` (`start <= 600`, `10 <= end - start <= 60`).
    pub fn measure_and_calibrate(
        &self,
        source: &str,
        start_seconds: f64,
        end_seconds: f64,
        candidate_processing: AudioProcessingSettings,
        candidate_graph: DspGraphConfig,
        crossfade_ms: u32,
    ) -> TaeResult<AuditionStatus> {
        let duration = end_seconds - start_seconds;
        if !(0.0..=600.0).contains(&start_seconds) || !(10.0..=60.0).contains(&duration) {
            return Err(TaeError::InvalidArgument);
        }
        let live_info = self.orchestrator.engine.playback_info().ok();
        validate_audition_preflight(
            source,
            live_info.as_ref(),
            &candidate_processing,
            &candidate_graph,
        )
        .map_err(TaeError::EngineOperation)?;

        {
            let mut st = self.state.lock();
            if !st.status.active || st.pre_audition_processing.is_none() {
                st.pre_audition_processing = Some(self.orchestrator.processing());
                st.pre_audition_graph = Some(self.orchestrator.graph());
            }
        }

        // Measure dry reference loudness on the target segment.
        let ref_opts = LoudnessAnalysisOptions {
            start_seconds: Some(start_seconds),
            end_seconds: Some(end_seconds),
            ..Default::default()
        };
        let reference = self.analysis_engine.analyze_loudness(source, &ref_opts)?;
        if let Some(err) = reference
            .error
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Err(TaeError::EngineOperation(err.to_string()));
        }
        if !reference.available || !reference.integrated_lufs.is_finite() {
            return Err(TaeError::EngineOperation(
                "dry reference loudness measurement unavailable".into(),
            ));
        }

        let mut compensation_gain_db = 0.0_f64;
        let mut last_wet_lufs = reference.integrated_lufs;
        let mut last_wet_peak = reference.true_peak_db;
        let mut calibrated = false;
        let mut passes_used = 0;

        for pass in 1..=AUDITION_MAX_PASSES {
            passes_used = pass;
            let test_graph =
                sanitize_audition_equalizer_graph(&candidate_graph, compensation_gain_db);
            let wet_opts = LoudnessAnalysisOptions {
                start_seconds: Some(start_seconds),
                end_seconds: Some(end_seconds),
                processed_graph: Some(test_graph),
                ..Default::default()
            };
            let wet = self.analysis_engine.analyze_loudness(source, &wet_opts)?;
            if let Some(err) = wet
                .error
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Err(TaeError::EngineOperation(err.to_string()));
            }
            if !wet.available || !wet.integrated_lufs.is_finite() {
                return Err(TaeError::EngineOperation(
                    "wet loudness measurement unavailable".into(),
                ));
            }
            last_wet_lufs = wet.integrated_lufs;
            last_wet_peak = wet.true_peak_db;

            let err_lu = reference.integrated_lufs - wet.integrated_lufs;
            let peak_ok = wet.true_peak_db <= AUDITION_MAX_TRUE_PEAK_DB;
            let lufs_ok = err_lu.abs() <= AUDITION_TOLERANCE_LU;

            if lufs_ok && peak_ok {
                calibrated = true;
                break;
            }

            // Adjust gain to match LUFS while never allowing predicted true peak > -0.99 dBTP.
            let max_gain_step_for_peak = AUDITION_MAX_TRUE_PEAK_DB - wet.true_peak_db;
            let step = err_lu.min(max_gain_step_for_peak);
            compensation_gain_db = (compensation_gain_db + step).clamp(-24.0, 24.0);
            if !peak_ok && max_gain_step_for_peak >= 0.0 {
                break;
            }
        }

        let status = AuditionStatus {
            active: true,
            branch: AuditionBranch::B,
            calibrated,
            passes_used,
            reference_lufs: reference.integrated_lufs,
            reference_true_peak_db: reference.true_peak_db,
            wet_lufs: last_wet_lufs,
            wet_true_peak_db: last_wet_peak,
            compensation_gain_db,
            residual_error_lu: (reference.integrated_lufs - last_wet_lufs).abs(),
            crossfade_ms: crossfade_ms.clamp(0, 500),
            source: source.to_string(),
        };

        {
            let mut st = self.state.lock();
            st.status = status.clone();
            st.base_processing = candidate_processing;
            st.base_graph = candidate_graph;
        }

        // Start on calibrated branch B immediately.
        self.select(AuditionBranch::B)?;
        Ok(status)
    }

    /// Switches live playback between dry branch `A` and equal-loudness calibrated branch `B`.
    pub fn select(&self, branch: AuditionBranch) -> TaeResult<AuditionStatus> {
        let (mut processing, mut graph, mut status) = {
            let mut st = self.state.lock();
            if !st.status.active {
                return Err(TaeError::InvalidArgument);
            }
            st.status.branch = branch;
            (
                st.base_processing.clone(),
                st.base_graph.clone(),
                st.status.clone(),
            )
        };

        match branch {
            AuditionBranch::A => {
                graph.bypass_all = true;
                graph.audition_transition = true;
                processing.dsp_enabled = false;
            }
            AuditionBranch::B => {
                graph.bypass_all = false;
                graph.audition_transition = true;
                processing.dsp_enabled = true;
                if status.compensation_gain_db.abs() > 1.0e-6 {
                    if let Some(eq) = graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.node_type == DspNodeType::Equalizer)
                    {
                        let base = eq
                            .params
                            .get("preampDb")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                        eq.params.insert(
                            "preampDb".into(),
                            Value::from(base + status.compensation_gain_db),
                        );
                    }
                }
            }
        }

        self.orchestrator.apply_state(processing, graph, false)?;
        status.branch = branch;
        Ok(status)
    }

    /// Ends the A/B audition session, restoring pre-audition DSP state when `keep_processed == false`.
    pub fn end(&self, keep_processed: bool) -> TaeResult<AuditionStatus> {
        let (processing, mut graph) = {
            let mut st = self.state.lock();
            st.status.active = false;
            let pre_proc = st.pre_audition_processing.take();
            let pre_graph = st.pre_audition_graph.take();
            if keep_processed {
                (st.base_processing.clone(), st.base_graph.clone())
            } else {
                (
                    pre_proc.unwrap_or_else(|| st.base_processing.clone()),
                    pre_graph.unwrap_or_else(|| st.base_graph.clone()),
                )
            }
        };
        graph.audition_transition = false;
        self.orchestrator.apply_state(processing, graph, false)?;
        Ok(self.status())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_mode_bypasses_dsp_while_preserving_fft_enabled() {
        let mut proc_cfg = AudioProcessingSettings {
            direct_mode: true,
            fft_enabled: true,
            eq_enabled: true,
            ..Default::default()
        };
        let mut graph = DspGraphConfig {
            enabled: true,
            bypass_all: false,
            ..Default::default()
        };
        sync_processing_and_direct_mode(&mut proc_cfg, &mut graph);
        assert!(graph.bypass_all);
        assert!(!proc_cfg.dsp_enabled);
        assert!(proc_cfg.fft_enabled);
    }

    #[test]
    fn singleton_nodes_deduplicate_while_plugin_nodes_preserve_multiples() {
        let mut graph = DspGraphConfig {
            version: 1,
            enabled: true,
            bypass_all: false,
            nodes: vec![
                DspNode {
                    extra: Default::default(),
                    id: "eq-1".into(),
                    node_type: DspNodeType::Equalizer,
                    enabled: true,
                    bypassed: false,
                    params: Map::new(),
                    label: None,
                },
                DspNode {
                    extra: Default::default(),
                    id: "eq-dup".into(),
                    node_type: DspNodeType::Equalizer,
                    enabled: true,
                    bypassed: false,
                    params: Map::new(),
                    label: None,
                },
                DspNode {
                    extra: Default::default(),
                    id: "vst-1".into(),
                    node_type: DspNodeType::Vst3Plugin,
                    enabled: true,
                    bypassed: false,
                    params: Map::new(),
                    label: None,
                },
                DspNode {
                    extra: Default::default(),
                    id: "vst-2".into(),
                    node_type: DspNodeType::Vst3Plugin,
                    enabled: true,
                    bypassed: false,
                    params: Map::new(),
                    label: None,
                },
            ],
            ..Default::default()
        };
        let catalog = Vst3CatalogService::default();
        normalize_and_materialize_graph(&mut graph, &BTreeMap::new(), &catalog);
        assert_eq!(graph.nodes.len(), 3);
        assert_eq!(graph.nodes[0].id, "eq-1");
        assert_eq!(graph.nodes[1].id, "vst-1");
        assert_eq!(graph.nodes[2].id, "vst-2");
    }

    #[test]
    fn opra_merge_keeps_user_bands_when_replace_opra_only_is_true() {
        let mut graph = DspGraphConfig {
            version: 1,
            enabled: true,
            nodes: vec![DspNode {
                extra: Default::default(),
                id: "eq".into(),
                node_type: DspNodeType::Equalizer,
                enabled: true,
                bypassed: false,
                params: serde_json::from_value(serde_json::json!({
                    "bands": [
                        { "frequency": 60.0, "gainDb": 2.0, "q": 1.0, "filterType": "lowshelf", "enabled": true },
                        { "frequency": 3000.0, "gainDb": -3.0, "q": 2.0, "filterType": "peaking", "enabled": true, "opra": true }
                    ]
                }))
                .unwrap(),
                label: None,
            }],
            ..Default::default()
        };

        let opra = OpraProfile {
            id: "hd600".into(),
            model: "Sennheiser HD 600".into(),
            preamp_db: -4.5,
            bands: vec![EqBand {
                frequency: 4200.0,
                gain: -2.5,
                q: 2.2,
                filter_type: "peak".into(),
                enabled: true,
                channel_mask: None,
            }],
        };

        merge_opra_equalizer(&mut graph, &opra, true);
        let bands = graph.nodes[0]
            .params
            .get("bands")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(bands.len(), 2);
        assert_eq!(bands[0]["frequency"], 60.0);
        assert_eq!(bands[1]["frequency"], 4200.0);
        assert_eq!(bands[1]["opra"], true);
    }

    #[test]
    fn scene_commit_acknowledges_identity_and_restores_it_when_storage_fails() {
        let engine=Engine::new().unwrap();
        let orch=DspOrchestrator::new(engine.clone(),Arc::new(Vst3CatalogService::default()));
        let base=orch.rack_state();
        let scene: DspScene=serde_json::from_value(serde_json::json!({"id":"scene-b","name":"B","graph":{"version":2,"nodes":[{"id":"meter","type":"meter","enabled":true,"params":{}}]}})).unwrap();
        let mut draft=base.clone();draft.scene_id=Some(scene.id.clone());draft.graph=scene.graph.clone();
        let failed=orch.commit_scene_rack(&base,draft.clone(),vec![scene.clone()],Some(scene.id.clone()),|_|Err(TaeError::EngineOperation("disk full".into())));
        assert!(failed.unwrap_err().to_string().contains("disk full"));
        assert_eq!(orch.rack_state(),base);assert_eq!(orch.pinned_scene_id(),None);
        assert_eq!(engine.dsp_graph_status().unwrap().active_scene_id,None);
        let (accepted,ack)=orch.commit_scene_rack(&base,draft.clone(),vec![scene.clone()],Some(scene.id.clone()),|_|{
            assert_eq!(engine.dsp_graph_status()?.active_scene_id.as_deref(),Some("scene-b"));Ok(())
        }).unwrap();
        assert_eq!(ack.active_scene_id.as_deref(),Some("scene-b"));assert_eq!(accepted.scene_id.as_deref(),Some("scene-b"));
        let stale=orch.commit_scene_rack(&base,draft,vec![scene],None,|_|panic!("stale edit must not persist"));
        assert!(stale.is_err());assert_eq!(orch.pinned_scene_id().as_deref(),Some("scene-b"));assert_eq!(orch.rack_state(),accepted);
    }

    #[test]
    fn dsd_scene_only_requires_confirmation_when_switching_transport() {
        let mut scene: DspScene = serde_json::from_value(serde_json::json!({
            "id":"dsd-scene", "name":"DSD", "graph":{"version":2,"nodes":[
                {"id":"eq","type":"equalizer","params":{"bands":[{"frequency":58,"gain":-8.0}]}}
            ]}
        })).unwrap();
        let mut processing = AudioProcessingSettings::default();
        let mut info = PlaybackInfo { is_dsd: true, ..Default::default() };
        for mode in ["native", "dop", "unsupported", ""] {
            info.dsd_mode = mode.into();
            let (graph, required, applied) = project_scene_graph(&processing, &scene.graph, Some(&scene), &info);
            assert!(required && !applied && graph.nodes.is_empty(), "{mode}");
        }
        info.dsd_mode = "pcm".into();
        let project = |p: &AudioProcessingSettings, i: &PlaybackInfo, s: &DspScene| {
            project_scene_graph(p, &s.graph, Some(s), i)
        };
        assert_eq!(project(&processing, &info, &scene), (scene.graph.clone(), false, true));
        info.dsd_mode = "dop".into();
        processing.dsd_output_mode = DsdMode::Pcm;
        assert_eq!(project(&processing, &info, &scene), (scene.graph.clone(), false, true));
        scene.extra.insert("allowDsdPcmFallback".into(), true.into());
        processing.dsd_output_mode = DsdMode::Auto;
        assert!(project(&processing, &info, &scene).1, "old consent cannot override live DoP");
        info.source_bit_depth = 24;
        assert_eq!(project(&processing, &info, &scene), (scene.graph.clone(), false, false));
        assert!(!dsd_passthrough(&info), "PCM modulation happens after the rack");
        info.source_bit_depth = 1;
        info.is_dsd = false;
        info.dsd_mode = "pcm".into();
        assert_eq!(project(&processing, &info, &scene), (scene.graph.clone(), false, false));
        info.is_dsd = true;
        processing.direct_mode = true;
        assert!(project(&processing, &info, &scene).0.nodes.is_empty());
        processing.direct_mode = false;
        processing.dsp_enabled = false;
        assert!(project(&processing, &info, &scene).0.nodes.is_empty());
        assert_eq!(scene.graph.nodes.len(), 1);
    }

    #[test]
    fn resolves_scenes_by_device_genre_priority_and_pinning() {
        let engine = Engine::new().unwrap();
        let orch = DspOrchestrator::new(engine, Arc::new(Vst3CatalogService::default()));
        orch.set_scenes(vec![
            DspScene {
                extra: Default::default(),
                id: "jazz-generic".into(),
                name: "Jazz".into(),
                priority: 5,
                device_match: None,
                genre_match: Some("jazz".into()),
                graph: DspGraphConfig::default(),
                equalizer_enabled: None,
                crossfeed_enabled: None,
            },
            DspScene {
                extra: Default::default(),
                id: "hd600-jazz".into(),
                name: "HD600 + Jazz".into(),
                priority: 20,
                device_match: Some("hd600".into()),
                genre_match: Some("jazz".into()),
                graph: DspGraphConfig::default(),
                equalizer_enabled: None,
                crossfeed_enabled: None,
            },
        ]);
        let best = orch
            .resolve_scene(Some("wasapi:hd600-dac"), Some("Vocal Jazz"))
            .unwrap();
        assert_eq!(best.id, "hd600-jazz");
        orch.pin_scene(Some("jazz-generic".into()));
        let pinned = orch
            .resolve_scene(Some("wasapi:hd600-dac"), Some("Rock"))
            .unwrap();
        assert_eq!(pinned.id, "jazz-generic");
    }

    #[test]
    fn resolves_scene_rules_by_device_backend_layout_source_kind_and_sample_rate() {
        let engine = Engine::new().unwrap();
        let orch = DspOrchestrator::new(engine, Arc::new(Vst3CatalogService::default()));
        let mut s1 = DspScene {
            extra: Default::default(),
            id: "pcm-hi-res".into(),
            name: "PCM Hi-Res".into(),
            priority: 20,
            device_match: None,
            genre_match: None,
            graph: DspGraphConfig::default(),
            equalizer_enabled: None,
            crossfeed_enabled: None,
        };
        s1.set_rules(&DspSceneRule {
            device_ids: vec!["dac-1".into()],
            backends: vec!["asio".into()],
            channel_layouts: vec!["stereo".into()],
            source_kinds: vec!["pcm".into()],
            min_sample_rate: Some(88_200),
            max_sample_rate: Some(192_000),
        });
        let mut s2 = DspScene {
            extra: Default::default(),
            id: "fallback".into(),
            name: "Fallback".into(),
            priority: 1,
            device_match: None,
            genre_match: None,
            graph: DspGraphConfig::default(),
            equalizer_enabled: None,
            crossfeed_enabled: None,
        };
        s2.set_rules(&DspSceneRule::default());
        orch.set_scenes(vec![s2, s1]);

        let matched = orch
            .resolve_scene_for_context(&DspSceneContext {
                device_id: Some("asio:dac-1"),
                backend: Some("asio"),
                channel_layout: Some("stereo"),
                source_kind: Some("pcm"),
                sample_rate_hz: Some(96_000),
                genre: None,
            })
            .unwrap();
        assert_eq!(matched.id, "pcm-hi-res");

        let dsd_fallback = orch
            .resolve_scene_for_context(&DspSceneContext {
                device_id: Some("asio:dac-1"),
                backend: Some("asio"),
                channel_layout: Some("stereo"),
                source_kind: Some("dsd"),
                sample_rate_hz: Some(2_822_400),
                genre: None,
            })
            .unwrap();
        assert_eq!(dsd_fallback.id, "fallback");
    }

    #[test]
    fn all_17_dsp_node_types_roundtrip_json() {
        let all = [
            DspNodeType::ChannelMatrix,
            DspNodeType::ChannelStrip,
            DspNodeType::BassManagement,
            DspNodeType::Equalizer,
            DspNodeType::DynamicEq,
            DspNodeType::MultibandCompressor,
            DspNodeType::Convolver,
            DspNodeType::Crossfeed,
            DspNodeType::StereoField,
            DspNodeType::LoudnessContour,
            DspNodeType::ReplayGain,
            DspNodeType::Compressor,
            DspNodeType::Gate,
            DspNodeType::Limiter,
            DspNodeType::LoudnessMeter,
            DspNodeType::NativePlugin,
            DspNodeType::Vst3Plugin,
        ];
        assert_eq!(all.len(), 17);
        for t in all {
            let s = serde_json::to_string(&t).unwrap();
            let back: DspNodeType = serde_json::from_str(&s).unwrap();
            assert_eq!(back, t);
            assert_eq!(format!("\"{}\"", t.as_str()), s);
        }
    }

    #[test]
    fn audition_preflight_rejects_convolver_resampled_6ch_crossfade_and_restores_state() {
        fn write_pcm_wav(path: &std::path::Path, channels: u16, sample_rate: u32, seconds: u32) {
            let total_frames = sample_rate * seconds;
            let data_bytes = total_frames * u32::from(channels) * 2;
            let mut buf = Vec::with_capacity(44 + data_bytes as usize);
            buf.extend_from_slice(b"RIFF");
            buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
            buf.extend_from_slice(b"WAVE");
            buf.extend_from_slice(b"fmt ");
            buf.extend_from_slice(&16u32.to_le_bytes());
            buf.extend_from_slice(&1u16.to_le_bytes());
            buf.extend_from_slice(&channels.to_le_bytes());
            buf.extend_from_slice(&sample_rate.to_le_bytes());
            buf.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
            buf.extend_from_slice(&(channels * 2).to_le_bytes());
            buf.extend_from_slice(&16u16.to_le_bytes());
            buf.extend_from_slice(b"data");
            buf.extend_from_slice(&data_bytes.to_le_bytes());
            for i in 0..(total_frames * u32::from(channels)) {
                let t = i as f64 / f64::from(sample_rate);
                let s = ((2.0 * std::f64::consts::PI * 220.0 * t).sin() * 10_000.0) as i16;
                buf.extend_from_slice(&s.to_le_bytes());
            }
            std::fs::write(path, buf).unwrap();
        }

        let dir = std::env::temp_dir().join(format!("tae_aud_preflight_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav2 = dir.join("stereo.wav");
        let wav6 = dir.join("surround6ch.wav");
        write_pcm_wav(&wav2, 2, 48_000, 12);
        write_pcm_wav(&wav6, 6, 48_000, 12);

        let engine = Engine::new().unwrap();
        let orch = Arc::new(DspOrchestrator::new(
            engine,
            Arc::new(Vst3CatalogService::default()),
        ));
        let pre_proc = AudioProcessingSettings {
            dsp_enabled: true,
            eq_enabled: true,
            ..Default::default()
        };
        let eq_node = DspNode {
            extra: Default::default(),
            id: "eq-1".into(),
            node_type: DspNodeType::Equalizer,
            enabled: true,
            bypassed: false,
            params: serde_json::from_value(serde_json::json!({
                "mode": "parametric",
                "preampDb": -1.5,
                "bands": [{ "frequency": 1000.0, "gain": 3.0, "q": 1.0, "filterType": "peak", "enabled": true }]
            }))
            .unwrap(),
            label: None,
        };
        let pre_graph = DspGraphConfig {
            version: 2,
            enabled: true,
            bypass_all: false,
            nodes: vec![eq_node.clone()],
            output_stage: OutputStageConfig::default(),
            audition_transition: false,
        };
        orch.apply_state(pre_proc.clone(), pre_graph.clone(), true)
            .unwrap();

        let analysis = Engine::new().unwrap();
        let audition = DspAuditionManager::new(Arc::clone(&orch), analysis);
        let wav2_str = wav2.to_string_lossy().into_owned();
        let wav6_str = wav6.to_string_lossy().into_owned();

        // 1. Convolver node enabled -> rejected
        let mut conv_graph = pre_graph.clone();
        conv_graph.nodes.push(DspNode {
            extra: Default::default(),
            id: "conv-1".into(),
            node_type: DspNodeType::Convolver,
            enabled: true,
            bypassed: false,
            params: Map::new(),
            label: None,
        });
        assert!(
            audition
                .measure_and_calibrate(&wav2_str, 0.0, 11.0, pre_proc.clone(), conv_graph, 60)
                .is_err()
        );

        // 2. Resampled / dithered OutputStage -> rejected
        let mut resamp_graph = pre_graph.clone();
        resamp_graph.output_stage.target_sample_rate = TargetSampleRate::Hz(96_000);
        resamp_graph.output_stage.target_sample_rate_mode = TargetSampleRateMode::Fixed;
        resamp_graph.output_stage.resampler_quality = ResamplerQuality::SoxrVhq;
        resamp_graph.output_stage.dither = DitherMode::Tpdf;
        assert!(
            audition
                .measure_and_calibrate(&wav2_str, 0.0, 11.0, pre_proc.clone(), resamp_graph, 60)
                .is_err()
        );

        // 3. 6-channel WAV -> rejected
        assert!(
            audition
                .measure_and_calibrate(&wav6_str, 0.0, 11.0, pre_proc.clone(), pre_graph.clone(), 60)
                .is_err()
        );

        // 4. Active crossfade -> rejected
        let xfade_proc = AudioProcessingSettings {
            crossfade_seconds: 3.0,
            ..pre_proc.clone()
        };
        assert!(
            audition
                .measure_and_calibrate(&wav2_str, 0.0, 11.0, xfade_proc, pre_graph.clone(), 60)
                .is_err()
        );

        // 5. Valid EQ-only calibration + end(false) restores true pre-audition DSP state
        let mut cand_graph = pre_graph.clone();
        cand_graph.nodes[0]
            .params
            .insert("preampDb".into(), serde_json::json!(2.0));
        let st = audition
            .measure_and_calibrate(&wav2_str, 0.0, 11.0, pre_proc.clone(), cand_graph, 60)
            .unwrap();
        assert!(st.active);
        let _ = audition.select(AuditionBranch::A).unwrap();
        assert!(!orch.processing().dsp_enabled);
        let ended = audition.end(false).unwrap();
        assert!(!ended.active);
        assert!(orch.processing().dsp_enabled);
        assert!(!orch.graph().bypass_all);
        assert_eq!(
            orch.graph().nodes[0].params.get("preampDb").and_then(Value::as_f64),
            Some(-1.5)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_pre_activation_audition_does_not_poison_retry_snapshot_and_sync_scenes_marks_dirty() {
        fn write_pcm_wav(path: &std::path::Path, channels: u16, sample_rate: u32, seconds: u32) {
            let total_frames = sample_rate * seconds;
            let data_bytes = total_frames * u32::from(channels) * 2;
            let mut buf = Vec::with_capacity(44 + data_bytes as usize);
            buf.extend_from_slice(b"RIFF");
            buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
            buf.extend_from_slice(b"WAVE");
            buf.extend_from_slice(b"fmt ");
            buf.extend_from_slice(&16u32.to_le_bytes());
            buf.extend_from_slice(&1u16.to_le_bytes());
            buf.extend_from_slice(&channels.to_le_bytes());
            buf.extend_from_slice(&sample_rate.to_le_bytes());
            buf.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
            buf.extend_from_slice(&(channels * 2).to_le_bytes());
            buf.extend_from_slice(&16u16.to_le_bytes());
            buf.extend_from_slice(b"data");
            buf.extend_from_slice(&data_bytes.to_le_bytes());
            for i in 0..(total_frames * u32::from(channels)) {
                let t = i as f64 / f64::from(sample_rate);
                let s = ((2.0 * std::f64::consts::PI * 220.0 * t).sin() * 10_000.0) as i16;
                buf.extend_from_slice(&s.to_le_bytes());
            }
            std::fs::write(path, buf).unwrap();
        }

        let dir = std::env::temp_dir().join(format!("tae_aud_retry_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let empty_wav = dir.join("corrupt.flac");
        let valid_wav = dir.join("valid.wav");
        // Non-WAV `.flac` with corrupt bytes passes validate_audition_preflight path/extension
        // checks and fails inside native `analyze_loudness` after line 1020.
        std::fs::write(&empty_wav, b"NOT-A-REAL-FLAC-STREAM").unwrap();
        write_pcm_wav(&valid_wav, 2, 48_000, 12);

        let engine = Engine::new().unwrap();
        let orch = Arc::new(DspOrchestrator::new(
            engine,
            Arc::new(Vst3CatalogService::default()),
        ));
        let proc1 = AudioProcessingSettings {
            dsp_enabled: true,
            eq_enabled: true,
            ..Default::default()
        };
        let make_eq_graph = |preamp_db: f64| DspGraphConfig {
            version: 2,
            enabled: true,
            bypass_all: false,
            nodes: vec![DspNode {
                extra: Default::default(),
                id: "eq-1".into(),
                node_type: DspNodeType::Equalizer,
                enabled: true,
                bypassed: false,
                params: serde_json::from_value(serde_json::json!({
                    "mode": "parametric",
                    "preampDb": preamp_db,
                    "bands": [{ "frequency": 1000.0, "gain": 3.0, "q": 1.0, "filterType": "peak", "enabled": true }]
                }))
                .unwrap(),
                label: None,
            }],
            output_stage: OutputStageConfig::default(),
            audition_transition: false,
        };
        orch.apply_state(proc1.clone(), make_eq_graph(-1.0), true)
            .unwrap();

        let analysis = Engine::new().unwrap();
        let audition = DspAuditionManager::new(Arc::clone(&orch), analysis);
        // Attempt 1 fails during loudness measurement after preflight passes.
        assert!(
            audition
                .measure_and_calibrate(
                    &empty_wav.to_string_lossy(),
                    0.0,
                    11.0,
                    proc1.clone(),
                    make_eq_graph(1.0),
                    60,
                )
                .is_err()
        );
        assert!(!audition.status().active);

        // User edits EQ preamp to +2.5 dB before retrying calibration.
        orch.apply_state(proc1.clone(), make_eq_graph(2.5), true)
            .unwrap();
        let st = audition
            .measure_and_calibrate(
                &valid_wav.to_string_lossy(),
                0.0,
                11.0,
                proc1,
                make_eq_graph(3.5),
                60,
            )
            .unwrap();
        assert!(st.active);
        audition.end(false).unwrap();
        assert_eq!(
            orch.graph().nodes[0].params.get("preampDb").and_then(Value::as_f64),
            Some(2.5)
        );

        // Verify sync_scenes marks active_scene_dirty when active scene graph changes.
        let mut sc = DspScene {
            extra: Default::default(),
            id: "sc-active".into(),
            name: "Active".into(),
            priority: 10,
            device_match: None,
            genre_match: None,
            graph: make_eq_graph(0.0),
            equalizer_enabled: None,
            crossfeed_enabled: None,
        };
        orch.set_active_scene_id(Some("sc-active".into()));
        assert!(orch.sync_scenes(vec![sc.clone()], None));
        assert!(orch.take_active_scene_dirty());
        assert!(!orch.take_active_scene_dirty());
        sc.graph = make_eq_graph(-4.0);
        assert!(orch.sync_scenes(vec![sc], None));
        assert!(orch.take_active_scene_dirty());
        assert!(!orch.take_active_scene_dirty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
