use super::*;

pub const AUDITION_TOLERANCE_LU: f64 = 0.1;
pub const AUDITION_MAX_TRUE_PEAK_DB: f64 = -0.99;

/// Top-level tab in `AudioWorkspaceView`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioWorkspaceTab {
    Overview,
    Equalizer,
    #[default]
    DspRack,
    Output,
    Library,
}

/// Equal-Loudness A/B audition branch (`RawA` bypass vs `ProcessedB` DSP).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuditionBranchView {
    #[default]
    RawA,
    ProcessedB,
}

/// Live Equal-Loudness A/B audition telemetry & gating (`DspAuditionPanel.vue`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspAuditionViewState {
    pub active: bool,
    pub locked: bool,
    pub busy: bool,
    pub branch: AuditionBranchView,
    pub branch_a_lufs: Option<f64>,
    pub branch_b_lufs: Option<f64>,
    pub branch_a_true_peak_db: Option<f64>,
    pub branch_b_true_peak_db: Option<f64>,
    pub match_offset_db: f64,
    pub status_label: String,
    #[serde(default)]
    pub start_seconds: f64,
    #[serde(default = "default_audition_duration_s")]
    pub duration_seconds: f64,
    #[serde(default)]
    pub unsupported_reason: Option<String>,
    #[serde(default)]
    pub snapshot_a_label: String,
    #[serde(default)]
    pub compensation_gain_db: f64,
}

fn default_audition_duration_s() -> f64 {
    10.0
}

impl Default for DspAuditionViewState {
    fn default() -> Self {
        Self {
            active: false,
            locked: false,
            busy: false,
            branch: AuditionBranchView::RawA,
            branch_a_lufs: None,
            branch_b_lufs: None,
            branch_a_true_peak_db: None,
            branch_b_true_peak_db: None,
            match_offset_db: 0.0,
            status_label: "未启用等响度对比".into(),
            start_seconds: 0.0,
            duration_seconds: 10.0,
            unsupported_reason: None,
            snapshot_a_label: "基线 A (未捕获)".into(),
            compensation_gain_db: 0.0,
        }
    }
}

impl DspAuditionViewState {
    /// Verifies loudness match tolerance (`|A - B| <= 0.1 LU`) and true-peak ceiling (`<= -0.99 dBTP`).
    pub fn is_within_tolerance(&self) -> bool {
        let lufs_ok = match (self.branch_a_lufs, self.branch_b_lufs) {
            (Some(a), Some(b)) => (a - b).abs() <= AUDITION_TOLERANCE_LU,
            _ => true,
        };
        let tp_ok = [self.branch_a_true_peak_db, self.branch_b_true_peak_db]
            .into_iter()
            .flatten()
            .all(|tp| tp <= AUDITION_MAX_TRUE_PEAK_DB);
        lufs_ok && tp_ok
    }
}

/// OutputStage target sample rate policy (`DspTargetSampleRateMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DspOutputTargetRateMode {
    #[default]
    Device,
    Fixed,
    MaxPcm,
    PowerOf2,
}

impl DspOutputTargetRateMode {
    pub const ALL: &'static [Self] = &[Self::Device, Self::Fixed, Self::MaxPcm, Self::PowerOf2];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Fixed => "fixed",
            Self::MaxPcm => "max-pcm",
            Self::PowerOf2 => "power-of-2",
        }
    }
    pub const fn label(self) -> &'static str {
        self.localized_label(crate::UiLocale::ZhCn)
    }
    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Device => crate::l(locale, "跟随设备", "Follow device"),
            Self::Fixed => crate::l(locale, "固定采样率", "Fixed rate"),
            Self::MaxPcm => crate::l(locale, "最大设备 PCM", "Max device PCM"),
            Self::PowerOf2 => crate::l(locale, "2 的整数倍升频", "Power-of-2 upsample"),
        }
    }
}

/// OutputStage resampler quality (`DspResamplerQuality`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DspResamplerQuality {
    #[default]
    Native,
    High,
    Ultra,
    SoxrHq,
    SoxrVhq,
}

impl DspResamplerQuality {
    pub const ALL: &'static [Self] = &[
        Self::Native,
        Self::High,
        Self::Ultra,
        Self::SoxrHq,
        Self::SoxrVhq,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::High => "high",
            Self::Ultra => "ultra",
            Self::SoxrHq => "soxrHq",
            Self::SoxrVhq => "soxrVhq",
        }
    }
    pub const fn label(self) -> &'static str {
        self.localized_label(crate::UiLocale::ZhCn)
    }
    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Native => crate::l(locale, "原生 (Native)", "Native"),
            Self::High => crate::l(locale, "高品质 (High)", "High"),
            Self::Ultra => crate::l(locale, "超高品质 (Ultra)", "Ultra"),
            Self::SoxrHq => "SoX HQ (libsoxr)",
            Self::SoxrVhq => crate::l(locale, "SoX VHQ (最高品质)", "SoX VHQ (Best)"),
        }
    }
}

/// OutputStage resampler phase (`DspResamplerPhase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DspResamplerPhase {
    #[default]
    Linear,
    Minimum,
    LinearSmooth,
    MinimumSmooth,
}

impl DspResamplerPhase {
    pub const ALL: &'static [Self] = &[
        Self::Linear,
        Self::Minimum,
        Self::LinearSmooth,
        Self::MinimumSmooth,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Minimum => "minimum",
            Self::LinearSmooth => "linear-smooth",
            Self::MinimumSmooth => "minimum-smooth",
        }
    }
    pub const fn label(self) -> &'static str {
        self.localized_label(crate::UiLocale::ZhCn)
    }
    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Linear => crate::l(locale, "线性相位 (陡峭)", "Linear phase (Steep)"),
            Self::Minimum => crate::l(locale, "最小相位 (陡峭)", "Minimum phase (Steep)"),
            Self::LinearSmooth => crate::l(locale, "线性相位 (平缓)", "Linear phase (Smooth)"),
            Self::MinimumSmooth => crate::l(locale, "最小相位 (平缓)", "Minimum phase (Smooth)"),
        }
    }
}

/// OutputStage dither mode (`DspDitherMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DspDitherMode {
    #[default]
    Off,
    Tpdf,
    HighpassTpdf,
    NoiseShaped,
}

impl DspDitherMode {
    pub const ALL: &'static [Self] =
        &[Self::Off, Self::Tpdf, Self::HighpassTpdf, Self::NoiseShaped];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Tpdf => "tpdf",
            Self::HighpassTpdf => "highpassTpdf",
            Self::NoiseShaped => "noiseShaped",
        }
    }
    pub const fn label(self) -> &'static str {
        self.localized_label(crate::UiLocale::ZhCn)
    }
    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Off => crate::l(locale, "关闭 (推荐)", "Off (Recommended)"),
            Self::Tpdf => crate::l(locale, "TPDF 三角分布", "TPDF Triangular"),
            Self::HighpassTpdf => crate::l(locale, "高通 TPDF", "High-pass TPDF"),
            Self::NoiseShaped => crate::l(locale, "噪声整形", "Noise-shaped"),
        }
    }
}

/// OutputStage configuration (`DspOutputStageConfig`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspOutputStageModel {
    pub target_rate_mode: DspOutputTargetRateMode,
    pub fixed_sample_rate_hz: u32,
    pub resampler_quality: DspResamplerQuality,
    pub resampler_phase: DspResamplerPhase,
    pub dither: DspDitherMode,
    pub headroom_enabled: bool,
    pub headroom_gain_db: f64,
    pub safety_clamp: bool,
    pub actual_sample_rate_hz: Option<u32>,
    pub source_sample_rate_hz: Option<u32>,
    pub clip_count: Option<u64>,
    #[serde(default)]
    pub actual_buffer_frames: Option<u32>,
    #[serde(default)]
    pub output_latency_ms: Option<f64>,
    #[serde(default)]
    pub requested_buffer_frames: u32,
    #[serde(default)]
    pub effective_resampler: String,
}

impl Default for DspOutputStageModel {
    fn default() -> Self {
        Self {
            target_rate_mode: DspOutputTargetRateMode::Device,
            fixed_sample_rate_hz: 48_000,
            resampler_quality: DspResamplerQuality::Native,
            resampler_phase: DspResamplerPhase::Linear,
            dither: DspDitherMode::Off,
            headroom_enabled: false,
            headroom_gain_db: -3.0,
            safety_clamp: true,
            actual_sample_rate_hz: None,
            source_sample_rate_hz: None,
            clip_count: None,
            actual_buffer_frames: None,
            output_latency_ms: None,
            requested_buffer_frames: 0,
            effective_resampler: String::new(),
        }
    }
}

/// Convolver routing mode (`dspNodeParams.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConvolverRoutingMode {
    #[default]
    Diagonal,
    MonoToMany,
    Matrix,
}

/// Convolver inspector parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvolverStateView {
    pub impulse_asset_id: String,
    pub impulse_path: String,
    pub wet: f64,
    pub dry: f64,
    pub routing_mode: ConvolverRoutingMode,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub delay_ms: f64,
    #[serde(default)]
    pub polarity_inverted: bool,
    #[serde(default = "default_convolver_partition")]
    pub partition_size: u32,
    #[serde(default = "default_convolver_layout")]
    pub layout: String,
    #[serde(default = "default_convolver_matrix")]
    pub matrix: Vec<Vec<f64>>,
}

fn default_convolver_partition() -> u32 {
    1024
}

fn default_convolver_layout() -> String {
    "stereo".into()
}

fn default_convolver_matrix() -> Vec<Vec<f64>> {
    vec![vec![1.0, 0.0], vec![0.0, 1.0]]
}

impl Default for ConvolverStateView {
    fn default() -> Self {
        Self {
            impulse_asset_id: String::new(),
            impulse_path: String::new(),
            wet: 1.0,
            dry: 0.0,
            routing_mode: ConvolverRoutingMode::Diagonal,
            gain_db: 0.0,
            delay_ms: 0.0,
            polarity_inverted: false,
            partition_size: default_convolver_partition(),
            layout: default_convolver_layout(),
            matrix: default_convolver_matrix(),
        }
    }
}

/// Stereo Field node inspector parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StereoFieldView {
    pub width: f64,
    pub balance: f64,
    pub mid_gain_db: f64,
    pub side_gain_db: f64,
}

impl Default for StereoFieldView {
    fn default() -> Self {
        Self {
            width: 1.0,
            balance: 0.0,
            mid_gain_db: 0.0,
            side_gain_db: 0.0,
        }
    }
}

/// Single VST3 parameter descriptor (`Vst3ParameterEditor.vue`, 32 params/page).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vst3ParameterView {
    pub id: u32,
    pub name: String,
    pub unit: String,
    pub normalized_value: f64,
    pub default_normalized_value: f64,
    pub step_count: u32,
    pub read_only: bool,
    pub hidden: bool,
}

/// Scanned VST3 catalog summary item.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vst3PluginSlotSummary {
    pub catalog_id: String,
    pub name: String,
    pub vendor: String,
    pub status: String,
    pub path: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub quarantined: bool,
    #[serde(default)]
    pub has_editor: bool,
}

/// Instance of a DSP graph node in the selected scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspNodeView {
    #[serde(default)]
    pub params: serde_json::Map<String, serde_json::Value>,
    pub id: String,
    pub kind: DspNodeKind,
    pub enabled: bool,
    pub active: bool,
    pub bypassed: bool,
    pub bypass_reason: String,
    pub latency_frames: u32,
    pub convolver: ConvolverStateView,
    pub stereo_field: StereoFieldView,
    pub vst3_catalog_id: Option<String>,
    pub vst3_params: Vec<Vst3ParameterView>,
    #[serde(default)]
    pub vst3_state_asset_id: Option<String>,
    #[serde(default)]
    pub vst3_has_editor: bool,
    #[serde(default)]
    pub vst3_editor_open: bool,
}

impl DspNodeView {
    pub fn new(id: impl Into<String>, kind: DspNodeKind) -> Self {
        Self {
            id: id.into(),
            params: Default::default(),
            kind,
            enabled: true,
            active: true,
            bypassed: false,
            bypass_reason: String::new(),
            latency_frames: 0,
            convolver: ConvolverStateView::default(),
            stereo_field: StereoFieldView::default(),
            vst3_catalog_id: None,
            vst3_params: Vec::new(),
            vst3_state_asset_id: None,
            vst3_has_editor: false,
            vst3_editor_open: false,
        }
    }
}

/// UI button state for opening/focusing/closing a native VST3 `IPlugView` editor window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vst3EditorButtonState {
    pub visible: bool,
    pub enabled: bool,
    pub is_open: bool,
    pub label: &'static str,
    pub hint: Option<&'static str>,
}

/// Pure testable gating helper for the VST3 `"打开插件界面"` / `"显示插件界面"` control.
#[must_use]
pub fn vst3_editor_button_state(
    model: &DspWorkspaceModel,
    node: &DspNodeView,
) -> Vst3EditorButtonState {
    vst3_editor_button_state_for(model, node, crate::UiLocale::ZhCn)
}

pub fn vst3_editor_button_state_for(
    model: &DspWorkspaceModel,
    node: &DspNodeView,
    locale: crate::UiLocale,
) -> Vst3EditorButtonState {
    if node.kind != DspNodeKind::Vst3Plugin {
        return Vst3EditorButtonState {
            visible: false,
            enabled: false,
            is_open: false,
            label: "",
            hint: None,
        };
    }

    let selected_id = node
        .vst3_catalog_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let selected_entry = selected_id.and_then(|cid| {
        model
            .vst3_catalog
            .iter()
            .find(|e| e.catalog_id == cid)
    });
    let is_open = node.vst3_editor_open;
    let label = if is_open {
        crate::l(locale, "显示插件界面", "Show plugin UI")
    } else {
        crate::l(locale, "打开插件界面", "Open plugin UI")
    };

    if selected_id.is_none() {
        return Vst3EditorButtonState {
            visible: true,
            enabled: false,
            is_open,
            label: crate::l(locale, "打开插件界面", "Open plugin UI"),
            hint: Some(crate::l(
                locale,
                "请先选择一个已扫描的 VST3 插件",
                "Select a scanned VST3 plugin first",
            )),
        };
    }

    let has_editor = node.vst3_has_editor || selected_entry.is_some_and(|e| e.has_editor);
    if !has_editor {
        return Vst3EditorButtonState {
            visible: true,
            enabled: false,
            is_open: false,
            label: crate::l(locale, "打开插件界面", "Open plugin UI"),
            hint: Some(crate::l(
                locale,
                "该插件未提供原生 GUI 编辑器",
                "This plugin does not provide a native GUI editor",
            )),
        };
    }

    let quarantined = selected_entry.is_some_and(|e| e.quarantined || e.status == "quarantined");
    let plugin_disabled = selected_entry.is_some_and(|e| !e.enabled || e.status == "disabled");
    if !model.vst3_enabled || node.bypassed || quarantined || plugin_disabled {
        return Vst3EditorButtonState {
            visible: true,
            enabled: false,
            is_open,
            label,
            hint: Some(crate::l(
                locale,
                "插件已旁路、隔离或禁用，无法打开界面",
                "Plugin is bypassed, quarantined, or disabled",
            )),
        };
    }

    Vst3EditorButtonState {
        visible: true,
        enabled: true,
        is_open,
        label,
        hint: None,
    }
}

/// OPRA headphone compensation profile summary (`OpraProfile` / `coreOpra.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpraProfileItem {
    pub applicable:bool,
    pub id: String,
    pub vendor: String,
    pub model: String,
    pub target: String,
    pub source: String,
    pub band_count: usize,
    pub notes: String,
}

/// Filters OPRA profiles across vendor, model, target, and source.
pub fn filter_opra_profiles<'a>(
    profiles: &'a [OpraProfileItem],
    query: &str,
) -> Vec<&'a OpraProfileItem> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return profiles.iter().collect();
    }
    profiles
        .iter()
        .filter(|p| {
            p.vendor.to_ascii_lowercase().contains(&needle)
                || p.model.to_ascii_lowercase().contains(&needle)
                || p.target.to_ascii_lowercase().contains(&needle)
                || p.source.to_ascii_lowercase().contains(&needle)
        })
        .collect()
}

/// Summary rule descriptor for a DSP scene (`DspSceneRule`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspSceneRuleSummary {
    pub device_match: Option<String>,
    pub backend_match: Option<String>,
    pub layout_match: Option<String>,
    pub source_kind: Option<String>,
    #[serde(default)]
    pub min_sample_rate_hz: Option<u32>,
    #[serde(default)]
    pub max_sample_rate_hz: Option<u32>,
    #[serde(default)]
    pub device_ids: Vec<String>,
    #[serde(default)]
    pub backends: Vec<String>,
    #[serde(default)]
    pub channel_layouts: Vec<String>,
    #[serde(default)]
    pub source_kinds: Vec<String>,
}

impl DspSceneRuleSummary {
    pub fn effective_device_ids(&self) -> Vec<String> {
        if !self.device_ids.is_empty() {
            self.device_ids.clone()
        } else {
            self.device_match.iter().cloned().collect()
        }
    }
    pub fn effective_backends(&self) -> Vec<String> {
        if !self.backends.is_empty() {
            self.backends.clone()
        } else {
            self.backend_match.iter().cloned().collect()
        }
    }
    pub fn effective_channel_layouts(&self) -> Vec<String> {
        if !self.channel_layouts.is_empty() {
            self.channel_layouts.clone()
        } else {
            self.layout_match.iter().cloned().collect()
        }
    }
    pub fn effective_source_kinds(&self) -> Vec<String> {
        if !self.source_kinds.is_empty() {
            self.source_kinds.clone()
        } else {
            self.source_kind.iter().cloned().collect()
        }
    }
}

/// Scene header inside the DSP scene selector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspSceneSummary {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub pinned: bool,
    pub priority: i32,
    pub rules: DspSceneRuleSummary,
}

/// Right-hand inspector subtab inside the `效果链` view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DspRackInspectorTab {
    #[default]
    Params,
    SceneRules,
}

/// Asset stored in the Desktop `DspAssetLibrary` (IRs, APO profiles, VST3 presets/states).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspAssetSummary {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub file_name: String,
    pub stored_path: String,
    pub source_path: String,
    pub sha256: String,
    pub bytes: u64,
    pub ref_count: usize,
}

/// Live FFT / EBU R128 telemetry displayed inside the `总览` tab.
fn spectrum_sample_rate() -> u32 { 48_000 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspOverviewTelemetry {
    pub fft_enabled: bool,
    pub fft_size: usize,
    pub peak_hold: bool,
    pub paused: bool,
    pub spectrum_db: Vec<f64>,
    #[serde(default = "spectrum_sample_rate")]
    pub spectrum_sample_rate_hz: u32,
    pub peak_hold_db: Vec<f64>,
    pub peak_db: Option<f64>,
    pub rms_db: Option<f64>,
    pub lufs_integrated: Option<f64>,
    pub lufs_momentary: Option<f64>,
    pub lufs_short_term: Option<f64>,
    pub true_peak_db: Option<f64>,
    pub lra_lu: Option<f64>,
    pub clip_count: Option<u64>,
    pub correlation: Option<f64>,
    pub process_ms: Option<f64>,
    pub latency_ms: Option<f64>,
    pub show_quick_tuning: bool,
    pub show_diagnostics: bool,
    pub node_timings: Vec<(String, Option<f64>, bool)>,
}

impl DspOverviewTelemetry {
    pub fn process_ms_label(&self) -> String {
        match self.process_ms {
            Some(ms) if ms > 0. && ms < 0.01 => "<0.01".into(),
            Some(ms) if ms > 0. => format!("{ms:.2}"),
            _ => "—".into(),
        }
    }
}

impl Default for DspOverviewTelemetry {
    fn default() -> Self {
        Self {
            fft_enabled: true,
            fft_size: 4096,
            peak_hold: false,
            paused: false,
            spectrum_db: Vec::new(),
            spectrum_sample_rate_hz: spectrum_sample_rate(),
            peak_hold_db: Vec::new(),
            peak_db: None,
            rms_db: None,
            lufs_integrated: None,
            lufs_momentary: None,
            lufs_short_term: None,
            true_peak_db: None,
            lra_lu: None,
            clip_count: None,
            correlation: None,
            process_ms: None,
            latency_ms: None,
            show_quick_tuning: false,
            show_diagnostics: false,
            node_timings: Vec::new(),
        }
    }
}

/// Complete view-model state driving [`AudioWorkspaceView`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspWorkspaceModel {
    pub active_tab: AudioWorkspaceTab,
    pub dsp_enabled: bool,
    pub direct_mode: bool,
    pub clip_guard: bool,
    pub scenes: Vec<DspSceneSummary>,
    pub selected_scene_id: String,
    pub nodes: Vec<DspNodeView>,
    pub selected_node_id: Option<String>,
    pub output_stage: DspOutputStageModel,
    pub eq_enabled: bool,
    pub eq_mode: EqMode,
    pub eq_preamp_db: f64,
    pub eq_bands: Vec<EqBandModel>,
    pub selected_band_idx: usize,
    pub eq_presets: Vec<EqPresetModel>,
    pub eq_builtin_modified: bool,
    pub eq_preset_error: String,
    pub eq_last_created_id:String,
    pub eq_auto_preamp: bool,
    pub active_eq_preset_id: String,
    pub eq_sample_rate_hz: f64,
    pub opra_query: String,
    pub opra_profiles: Vec<OpraProfileItem>,
    pub opra_search_open: bool,
    pub opra_status: String,
    pub opra_active_name: String,
    pub active_opra_id: Option<String>,
    pub audition: DspAuditionViewState,
    pub vst3_enabled: bool,
    pub vst3_catalog: Vec<Vst3PluginSlotSummary>,
    pub vst3_param_page: usize,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    #[serde(default)]
    pub ack_revision: Option<u64>,
    pub status_message: String,
    pub open_dropdown: Option<String>,
    #[serde(default)]
    pub rack_inspector_tab: DspRackInspectorTab,
    #[serde(default)]
    pub pinned_scene_id: Option<String>,
    #[serde(default)]
    pub assets: Vec<DspAssetSummary>,
    #[serde(default = "default_asset_filter")]
    pub asset_filter: String,
    #[serde(default)]
    pub asset_query: String,
    #[serde(default)]
    pub vst3_scan_roots: Vec<String>,
    #[serde(default)]
    pub overview: DspOverviewTelemetry,
    #[serde(default)]
    pub requested_buffer_frames: u32,
    #[serde(default)]
    pub eq_response_view: EqResponseView,
    #[serde(default)]
    pub headphone_fr: Option<ImportedFrequencyResponseView>,
    #[serde(default)]
    pub fr_import_error: Option<String>,
    #[serde(default)]
    pub detached_window_open: bool,
}

fn default_asset_filter() -> String {
    "all".into()
}

impl DspWorkspaceModel {
    pub(crate) fn dsp_live(&self) -> bool {
        !self.dirty && self.ack_revision.is_some() && self.dsp_enabled && !self.direct_mode
    }

    pub(crate) fn eq_live(&self) -> bool {
        self.dsp_live() && self.eq_enabled
            && self.nodes.iter().any(|n| n.kind == DspNodeKind::Equalizer && n.active && !n.bypassed)
    }

    pub(crate) fn dsp_status(&self, locale: crate::UiLocale) -> &'static str {
        if self.dirty {
            crate::l(locale, "有未保存更改", "Unsaved changes")
        } else if self.ack_revision.is_none() {
            crate::l(locale, "等待音频引擎", "Waiting for audio engine")
        } else if !self.dsp_live() {
            crate::l(locale, "Direct 直通", "Direct")
        } else if self.nodes.iter().any(|n| n.active && !n.bypassed) {
            crate::l(locale, "DSP 已激活", "DSP Active")
        } else {
            crate::l(locale, "DSP 就绪", "DSP Ready")
        }
    }

    pub(crate) fn eq_status(&self, locale: crate::UiLocale) -> &'static str {
        if self.dirty {
            crate::l(locale, "待保存", "Unsaved")
        } else if !self.eq_enabled {
            crate::l(locale, "已关闭", "Off")
        } else if self.ack_revision.is_none() {
            crate::l(locale, "待确认", "Pending")
        } else if self.eq_live() {
            crate::l(locale, "已开启", "On")
        } else if self.dsp_live() && self.nodes.iter().any(|n| {
            n.kind == DspNodeKind::Equalizer && !n.bypassed && n.bypass_reason.is_empty()
        }) {
            crate::l(locale, "已就绪", "Ready")
        } else {
            crate::l(locale, "已旁路", "Bypassed")
        }
    }
}

impl Default for DspWorkspaceModel {
    fn default() -> Self {
        let eq_node = DspNodeView::new("node-eq", DspNodeKind::Equalizer);
        let lim_node = DspNodeView::new("node-limiter", DspNodeKind::TruePeakLimiter);
        Self {
            active_tab: AudioWorkspaceTab::DspRack,
            dsp_enabled: true,
            direct_mode: false,
            clip_guard: true,
            scenes: vec![DspSceneSummary {
                id: "scene-default".into(),
                name: "默认桌面声学场景".into(),
                enabled: true,
                pinned: false,
                priority: 0,
                rules: DspSceneRuleSummary::default(),
            }],
            selected_scene_id: "scene-default".into(),
            nodes: vec![eq_node, lim_node],
            selected_node_id: Some("node-eq".into()),
            output_stage: DspOutputStageModel::default(),
            eq_enabled: true,
            eq_mode: EqMode::Graphic,
            eq_preamp_db: 0.0,
            eq_bands: default_eq_bands_10(),
            selected_band_idx: 0,
            eq_presets: builtin_eq_presets(),
            eq_builtin_modified: false, eq_preset_error: String::new(),eq_last_created_id:String::new(), eq_auto_preamp: false,
            active_eq_preset_id: "flat".into(),
            eq_sample_rate_hz: EQ_DEFAULT_SAMPLE_RATE,
            opra_query: String::new(),
            opra_profiles: Vec::new(),
            opra_search_open: false,
            opra_status: String::new(),
            opra_active_name: String::new(),
            active_opra_id: None,
            audition: DspAuditionViewState::default(),
            vst3_enabled: true,
            vst3_catalog: Vec::new(),
            vst3_param_page: 0,
            dirty: false,
            can_undo: false,
            can_redo: false,
            ack_revision: None,
            status_message: String::new(),
            open_dropdown: None,
            rack_inspector_tab: DspRackInspectorTab::Params,
            pinned_scene_id: None,
            assets: Vec::new(),
            asset_filter: default_asset_filter(),
            asset_query: String::new(),
            vst3_scan_roots: Vec::new(),
            overview: DspOverviewTelemetry::default(),
            requested_buffer_frames: 0,
            eq_response_view: EqResponseView::Dsp,
            headphone_fr: None,
            fr_import_error: None,
            detached_window_open: false,
        }
    }
}
