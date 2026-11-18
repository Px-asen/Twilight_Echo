//! Unified DSP Graph orchestrator, scene resolution, OPRA merge, and equal-loudness A/B audition.

use crate::error::{TaeError, TaeResult};
use crate::ffi::Engine;
use crate::types::{
    AudioProcessingSettings, DitherMode, DspGraphConfig, DspGraphStatus, DspNode, DspNodeType,
    EqBand, LoudnessAnalysisOptions, OutputStageConfig, ResampleFilter, ResamplerQuality,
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

/// Named DSP scene preset bindable to devices, genres, or pinned manually.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspScene {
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

struct OrchestratorState {
    processing: AudioProcessingSettings,
    graph: DspGraphConfig,
    ir_assets: BTreeMap<String, PathBuf>,
    scenes: Vec<DspScene>,
    pinned_scene_id: Option<String>,
    active_scene_id: Option<String>,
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
                processing: AudioProcessingSettings::default(),
                graph: DspGraphConfig::default(),
                ir_assets: BTreeMap::new(),
                scenes: Vec::new(),
                pinned_scene_id: None,
                active_scene_id: None,
                ack_timeout: Duration::from_millis(500),
            }),
        }
    }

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

    /// Resolves the active scene given optional device stable ID and track genre.
    #[must_use]
    pub fn resolve_scene(
        &self,
        device_stable_id: Option<&str>,
        genre: Option<&str>,
    ) -> Option<DspScene> {
        let st = self.state.lock();
        if let Some(pinned) = &st.pinned_scene_id {
            if let Some(found) = st.scenes.iter().find(|s| &s.id == pinned) {
                return Some(found.clone());
            }
        }
        let mut candidates: Vec<&DspScene> = st
            .scenes
            .iter()
            .filter(|scene| {
                let dev_ok = match (&scene.device_match, device_stable_id) {
                    (Some(pat), Some(actual)) => {
                        actual.eq_ignore_ascii_case(pat) || actual.contains(pat.as_str())
                    }
                    (Some(_), None) => false,
                    (None, _) => true,
                };
                let genre_ok = match (&scene.genre_match, genre) {
                    (Some(pat), Some(actual)) => actual
                        .to_ascii_lowercase()
                        .contains(&pat.to_ascii_lowercase()),
                    (Some(_), None) => false,
                    (None, _) => true,
                };
                dev_ok && genre_ok
            })
            .collect();
        candidates.sort_by_key(|a| std::cmp::Reverse(a.priority));
        candidates.first().map(|s| (*s).clone())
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
        let (ir_assets, ack_timeout, scene_id) = {
            let st = self.state.lock();
            (
                st.ir_assets.clone(),
                st.ack_timeout,
                st.active_scene_id
                    .clone()
                    .or_else(|| st.pinned_scene_id.clone()),
            )
        };

        normalize_and_materialize_graph(&mut graph, &ir_assets, &self.vst3_catalog);
        sync_processing_and_direct_mode(&mut processing, &mut graph);

        let rev = self.revision.fetch_add(1, Ordering::AcqRel);
        self.engine
            .apply_dsp_state(rev, &processing, &graph, "replace", scene_id.as_deref())?;

        {
            let mut st = self.state.lock();
            st.processing = processing;
            st.graph = graph;
        }

        if wait_ack {
            self.engine.wait_dsp_revision(rev, ack_timeout)
        } else {
            self.engine.dsp_graph_status()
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
        for node in &mut graph.nodes {
            match node.node_type {
                DspNodeType::Equalizer => {
                    node.enabled = next_processing.eq_enabled;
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

struct AuditionState {
    status: AuditionStatus,
    base_processing: AudioProcessingSettings,
    base_graph: DspGraphConfig,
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

        // Measure dry reference loudness on the target segment.
        let ref_opts = LoudnessAnalysisOptions {
            start_seconds: Some(start_seconds),
            end_seconds: Some(end_seconds),
            ..Default::default()
        };
        let reference = self.analysis_engine.analyze_loudness(source, &ref_opts)?;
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

    /// Ends the A/B audition session, leaving `keep_processed` applied if requested.
    pub fn end(&self, keep_processed: bool) -> TaeResult<AuditionStatus> {
        let (mut processing, mut graph) = {
            let mut st = self.state.lock();
            st.status.active = false;
            (st.base_processing.clone(), st.base_graph.clone())
        };
        graph.audition_transition = false;
        if !keep_processed {
            graph.bypass_all = true;
            processing.dsp_enabled = false;
        }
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
                    id: "eq-1".into(),
                    node_type: DspNodeType::Equalizer,
                    enabled: true,
                    bypassed: false,
                    params: Map::new(),
                    label: None,
                },
                DspNode {
                    id: "eq-dup".into(),
                    node_type: DspNodeType::Equalizer,
                    enabled: true,
                    bypassed: false,
                    params: Map::new(),
                    label: None,
                },
                DspNode {
                    id: "vst-1".into(),
                    node_type: DspNodeType::Vst3Plugin,
                    enabled: true,
                    bypassed: false,
                    params: Map::new(),
                    label: None,
                },
                DspNode {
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
    fn resolves_scenes_by_device_genre_priority_and_pinning() {
        let engine = Engine::new().unwrap();
        let orch = DspOrchestrator::new(engine, Arc::new(Vst3CatalogService::default()));
        orch.set_scenes(vec![
            DspScene {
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
}
