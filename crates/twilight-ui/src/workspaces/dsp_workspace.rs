//! Native GPUI Audio & DSP Workspace:
//! - [`AudioWorkspaceView`]: Unified `DspRack` + `Equalizer` workspace.
//! - Exact RBJ Biquad frequency-response math (`compute_biquad_coefficients`, `compute_composite_response`)
//!   matching `src/shared/eqResponse.ts` / `ParametricEqProcessor.cpp`.
//! - All 17 [`DspNodeKind`] cards with drag/drop + button reordering (`move_dsp_node`).
//! - 10-band / 32-band interactive Graphic & Parametric Equalizer canvas (`PathBuilder` curves & handles).
//! - OPRA headphone profile browser, Equal-Loudness A/B [`DspAuditionViewState`] (`±0.1 LU`, `-0.99 dBTP`),
//!   Convolver IR loader, Stereo Field, paged 32-param VST3 inspector, and OutputStage SRC/dither/-3dB headroom.

use super::{
    WorkspacePalette, badge_pill, labeled_select_row, labeled_slider_row, labeled_switch_row,
    section_heading, workspace_card, workspace_palette,
};
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrIconButton, BohrInput, BohrSelect,
    BohrSlider, BohrSwitch, BohrSwitchSize, EditableRangeValue, SearchField, SelectOption,
};
use gpui::{
    App, Bounds, DispatchPhase, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathBuilder, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled, Window,
    canvas, div, point, px,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use std::rc::Rc;
use std::sync::Arc;
use twilight_theme::ThemeIconSlot;

pub const EQ_MIN_FREQ_HZ: f64 = 20.0;
pub const EQ_MAX_FREQ_HZ: f64 = 20_000.0;
pub const EQ_GAIN_MIN_DB: f64 = -18.0;
pub const EQ_GAIN_MAX_DB: f64 = 18.0;
pub const EQ_MAX_BANDS: usize = 32;
pub const EQ_DEFAULT_SAMPLE_RATE: f64 = 48_000.0;
pub const EQ_DEFAULT_POINT_COUNT: usize = 256;
pub const AUDITION_TOLERANCE_LU: f64 = 0.1;
pub const AUDITION_MAX_TRUE_PEAK_DB: f64 = -0.99;

const GAIN_EPSILON_DB: f64 = 0.0001;
const MAGNITUDE_FLOOR: f64 = 1e-12;

/// Default 10-band ISO center frequencies (`DEFAULT_BAND_FREQUENCIES` in `equalizerPageLogic.ts`).
pub const DEFAULT_EQ_10_FREQUENCIES: &[f64] = &[
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

/// Full 32-band ISO 1/3-octave graphic EQ frequencies spanning 20 Hz to 20 kHz.
pub const DEFAULT_EQ_32_FREQUENCIES: &[f64] = &[
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
    500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0,
    8000.0, 10000.0, 12500.0, 14000.0, 16000.0, 20000.0,
];

/// Top-level tab in `AudioWorkspaceView`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioWorkspaceTab {
    #[default]
    DspRack,
    Equalizer,
}

/// Grouping categories matching `dspNodeCategories` in `dspNodeParams.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DspNodeCategory {
    EqAndCorrection,
    Dynamics,
    FieldAndRouting,
    PluginsAndMeter,
}

impl DspNodeCategory {
    pub const fn label(self) -> &'static str {
        match self {
            Self::EqAndCorrection => "均衡与校正",
            Self::Dynamics => "动态处理",
            Self::FieldAndRouting => "声场与路由",
            Self::PluginsAndMeter => "插件与监测",
        }
    }
}

/// All 17 `DspNodeType` variants from `src/shared/dspGraph.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DspNodeKind {
    ReplayGain,
    Equalizer,
    DynamicEqualizer,
    Convolver,
    Crossfeed,
    ChannelMatrix,
    ChannelStrip,
    BassManagement,
    Gate,
    Compressor,
    MultibandCompressor,
    StereoField,
    LoudnessContour,
    TruePeakLimiter,
    NativePlugin,
    Vst3Plugin,
    Meter,
}

/// Metadata descriptor for each DSP node type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DspNodeCatalogEntry {
    pub kind: DspNodeKind,
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub category: DspNodeCategory,
    pub singleton: bool,
    pub icon: ThemeIconSlot,
}

/// Complete catalog covering all 17 `DspNodeType` processors.
pub const DSP_NODE_CATALOG: &[DspNodeCatalogEntry] = &[
    DspNodeCatalogEntry {
        kind: DspNodeKind::ReplayGain,
        id: "replayGain",
        label: "ReplayGain",
        description: "响度标准化 · 平衡不同曲目的音量",
        category: DspNodeCategory::Dynamics,
        singleton: true,
        icon: ThemeIconSlot::PlaybackVolume,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::Equalizer,
        id: "equalizer",
        label: "参数均衡器",
        description: "参数均衡 · 精细调整频率与音色",
        category: DspNodeCategory::EqAndCorrection,
        singleton: true,
        icon: ThemeIconSlot::PlaybackEqualizer,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::DynamicEqualizer,
        id: "dynamicEqualizer",
        label: "Dynamic EQ",
        description: "动态均衡 · 随信号强度调整频段",
        category: DspNodeCategory::EqAndCorrection,
        singleton: true,
        icon: ThemeIconSlot::PlaybackEqualizer,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::Convolver,
        id: "convolver",
        label: "卷积",
        description: "卷积校正 · 加载耳机或房间脉冲响应",
        category: DspNodeCategory::EqAndCorrection,
        singleton: true,
        icon: ThemeIconSlot::NavigationLayers,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::Crossfeed,
        id: "crossfeed",
        label: "Crossfeed",
        description: "交叉馈电 · 让耳机声像更自然",
        category: DspNodeCategory::FieldAndRouting,
        singleton: true,
        icon: ThemeIconSlot::NavigationZones,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::ChannelMatrix,
        id: "channelMatrix",
        label: "声道矩阵",
        description: "声道矩阵 · 自定义输入与输出路由",
        category: DspNodeCategory::FieldAndRouting,
        singleton: true,
        icon: ThemeIconSlot::NavigationNetwork,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::ChannelStrip,
        id: "channelStrip",
        label: "Channel Strip",
        description: "逐声道调节 · 增益、延迟与极性",
        category: DspNodeCategory::FieldAndRouting,
        singleton: true,
        icon: ThemeIconSlot::PlaybackEqualizer,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::BassManagement,
        id: "bassManagement",
        label: "低频管理",
        description: "低频管理 · 设置分频与低音通道",
        category: DspNodeCategory::FieldAndRouting,
        singleton: true,
        icon: ThemeIconSlot::LibraryFilter,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::Gate,
        id: "gate",
        label: "Gate",
        description: "噪声门 · 衰减低于阈值的声音",
        category: DspNodeCategory::Dynamics,
        singleton: true,
        icon: ThemeIconSlot::NavigationQuiet,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::Compressor,
        id: "compressor",
        label: "Compressor",
        description: "压缩器 · 控制动态与响度起伏",
        category: DspNodeCategory::Dynamics,
        singleton: true,
        icon: ThemeIconSlot::NavigationAnalytics,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::MultibandCompressor,
        id: "multibandCompressor",
        label: "Multiband Compressor",
        description: "多段压缩 · 分别控制各频段动态",
        category: DspNodeCategory::Dynamics,
        singleton: true,
        icon: ThemeIconSlot::NavigationAnalytics,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::StereoField,
        id: "stereoField",
        label: "Stereo Field",
        description: "立体声声场 · 宽度、平衡与中侧增益",
        category: DspNodeCategory::FieldAndRouting,
        singleton: true,
        icon: ThemeIconSlot::NavigationExpand,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::LoudnessContour,
        id: "loudnessContour",
        label: "Loudness Contour",
        description: "等响度补偿 · 改善低音量听感",
        category: DspNodeCategory::Dynamics,
        singleton: true,
        icon: ThemeIconSlot::PlaybackVolume,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::TruePeakLimiter,
        id: "truePeakLimiter",
        label: "True-Peak Limiter",
        description: "真峰值限制 · 控制峰值与过载",
        category: DspNodeCategory::Dynamics,
        singleton: true,
        icon: ThemeIconSlot::NavigationSettings,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::NativePlugin,
        id: "nativePlugin",
        label: "Native DSP v2",
        description: "原生扩展 · 加载 Native DSP 处理器",
        category: DspNodeCategory::PluginsAndMeter,
        singleton: false,
        icon: ThemeIconSlot::NavigationPlugin,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::Vst3Plugin,
        id: "vst3Plugin",
        label: "VST3 Effect",
        description: "效果插件 · 加载已扫描的 VST3",
        category: DspNodeCategory::PluginsAndMeter,
        singleton: false,
        icon: ThemeIconSlot::NavigationPlugin,
    },
    DspNodeCatalogEntry {
        kind: DspNodeKind::Meter,
        id: "meter",
        label: "R128 Meter",
        description: "响度监测 · 测量 EBU R128 与真峰值",
        category: DspNodeCategory::PluginsAndMeter,
        singleton: true,
        icon: ThemeIconSlot::NavigationAnalytics,
    },
];

impl DspNodeKind {
    pub fn catalog_entry(self) -> &'static DspNodeCatalogEntry {
        DSP_NODE_CATALOG
            .iter()
            .find(|entry| entry.kind == self)
            .unwrap_or(&DSP_NODE_CATALOG[0])
    }

    pub fn from_str_id(id: &str) -> Option<Self> {
        DSP_NODE_CATALOG
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.kind)
    }

    pub fn as_str(self) -> &'static str {
        self.catalog_entry().id
    }

    pub fn label(self) -> &'static str {
        self.catalog_entry().label
    }

    pub fn description(self) -> &'static str {
        self.catalog_entry().description
    }

    pub fn category(self) -> DspNodeCategory {
        self.catalog_entry().category
    }

    pub fn is_singleton(self) -> bool {
        self.catalog_entry().singleton
    }

    pub fn icon_slot(self) -> ThemeIconSlot {
        self.catalog_entry().icon
    }
}

/// Moves a DSP node cleanly inside `nodes` (`from_idx` -> `to_idx`) for drag/button reordering.
pub fn move_dsp_node<T>(nodes: &mut Vec<T>, from_idx: usize, to_idx: usize) -> bool {
    if from_idx >= nodes.len() || to_idx >= nodes.len() || from_idx == to_idx {
        return false;
    }
    let item = nodes.remove(from_idx);
    nodes.insert(to_idx, item);
    true
}

/// Equalizer operating mode (`graphic` forces Peak filters, `parametric` allows all 8 filter types).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqMode {
    #[default]
    Graphic,
    Parametric,
}

/// All 8 RBJ biquad filter types supported by `ParametricEqProcessor` / `eqResponse.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqFilterType {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
    BandPass,
    LowPass,
    HighPass,
    AllPass,
    Notch,
}

impl EqFilterType {
    pub const ALL: &'static [Self] = &[
        Self::Peak,
        Self::LowShelf,
        Self::HighShelf,
        Self::BandPass,
        Self::LowPass,
        Self::HighPass,
        Self::AllPass,
        Self::Notch,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Peak => "peak",
            Self::LowShelf => "lowShelf",
            Self::HighShelf => "highShelf",
            Self::BandPass => "bandPass",
            Self::LowPass => "lowPass",
            Self::HighPass => "highPass",
            Self::AllPass => "allPass",
            Self::Notch => "notch",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Peak => "峰值",
            Self::LowShelf => "低频搁架",
            Self::HighShelf => "高频搁架",
            Self::BandPass => "带通",
            Self::LowPass => "低通",
            Self::HighPass => "高通",
            Self::AllPass => "全通",
            Self::Notch => "陷波",
        }
    }

    pub const fn uses_gain(self) -> bool {
        matches!(self, Self::Peak | Self::LowShelf | Self::HighShelf)
    }

    pub fn from_str_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|f| f.as_str() == id)
    }
}

/// Single equalizer band (`EqualizerBand` in `src/shared/audioEngineTypes.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqBandModel {
    pub frequency: f64,
    pub gain: f64,
    pub q: f64,
    pub filter_type: EqFilterType,
    pub enabled: bool,
}

impl EqBandModel {
    pub fn peak(frequency: f64, gain: f64, q: f64) -> Self {
        Self {
            frequency: frequency.clamp(10.0, EQ_MAX_FREQ_HZ),
            gain: gain.clamp(-24.0, 24.0),
            q: q.clamp(0.1, 20.0),
            filter_type: EqFilterType::Peak,
            enabled: true,
        }
    }
}

/// Returns default 10-band EQ (`DEFAULT_EQ_10_FREQUENCIES`, flat 0 dB, Q = 1.0).
pub fn default_eq_bands_10() -> Vec<EqBandModel> {
    DEFAULT_EQ_10_FREQUENCIES
        .iter()
        .map(|&f| EqBandModel::peak(f, 0.0, 1.0))
        .collect()
}

/// Returns default 32-band 1/3-octave ISO graphic EQ (`EQ_MAX_BANDS = 32`, flat 0 dB, Q = 4.32).
pub fn default_eq_bands_32() -> Vec<EqBandModel> {
    DEFAULT_EQ_32_FREQUENCIES
        .iter()
        .map(|&f| EqBandModel::peak(f, 0.0, 4.32))
        .collect()
}

/// Built-in equalizer preset definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqPresetModel {
    pub id: String,
    pub name: String,
    pub mode: EqMode,
    pub preamp_db: f64,
    pub bands: Vec<EqBandModel>,
}

/// Factory presets matching `builtInEqPresets` in `equalizerPageLogic.ts`.
pub fn builtin_eq_presets() -> Vec<EqPresetModel> {
    let apply_gains = |gains: &[f64], mode: EqMode| -> Vec<EqBandModel> {
        DEFAULT_EQ_10_FREQUENCIES
            .iter()
            .zip(gains.iter())
            .enumerate()
            .map(|(i, (&f, &g))| {
                let q = if mode == EqMode::Parametric && (4..=6).contains(&i) {
                    1.3
                } else {
                    1.0
                };
                EqBandModel::peak(f, g, q)
            })
            .collect()
    };

    vec![
        EqPresetModel {
            id: "flat".into(),
            name: "Flat".into(),
            mode: EqMode::Graphic,
            preamp_db: 0.0,
            bands: default_eq_bands_10(),
        },
        EqPresetModel {
            id: "warm".into(),
            name: "Warm".into(),
            mode: EqMode::Graphic,
            preamp_db: -1.0,
            bands: apply_gains(
                &[2.4, 1.8, 1.1, 0.4, 0.0, -0.4, -0.5, 0.2, 0.8, 1.0],
                EqMode::Graphic,
            ),
        },
        EqPresetModel {
            id: "vocal".into(),
            name: "Vocal".into(),
            mode: EqMode::Parametric,
            preamp_db: -1.5,
            bands: apply_gains(
                &[-1.0, -0.8, -0.2, 0.7, 1.6, 2.4, 2.0, 1.1, 0.2, -0.6],
                EqMode::Parametric,
            ),
        },
        EqPresetModel {
            id: "night".into(),
            name: "Night".into(),
            mode: EqMode::Graphic,
            preamp_db: -2.0,
            bands: apply_gains(
                &[-2.5, -2.0, -1.1, -0.4, 0.0, 0.3, 0.2, -0.2, -0.8, -1.4],
                EqMode::Graphic,
            ),
        },
    ]
}

/// Normalized RBJ biquad filter coefficients (`b0, b1, b2, a1, a2`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadCoefficients {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for BiquadCoefficients {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }
}

/// Sampled frequency response coordinate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqResponsePoint {
    pub frequency: f64,
    pub db: f64,
}

fn clamp_biquad_frequency(frequency: f64, sample_rate: f64) -> f64 {
    let nyquist = (sample_rate * 0.5).max(1.0);
    frequency.clamp(10.0, nyquist * 0.98)
}

fn clamp_biquad_q(q: f64) -> f64 {
    q.clamp(0.1, 20.0)
}

fn normalize_biquad(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> BiquadCoefficients {
    if a0.abs() < 1e-12 {
        return BiquadCoefficients::default();
    }
    BiquadCoefficients {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: b2 / a0,
        a1: a1 / a0,
        a2: a2 / a0,
    }
}

/// Exact RBJ biquad formula matching `computeBiquadCoefficients` in `src/shared/eqResponse.ts`.
pub fn compute_biquad_coefficients(
    filter_type: EqFilterType,
    frequency: f64,
    gain_db: f64,
    q: f64,
    sample_rate: f64,
) -> BiquadCoefficients {
    let f = clamp_biquad_frequency(frequency, sample_rate);
    let q_clamped = clamp_biquad_q(q);
    let w0 = (2.0 * PI * f) / sample_rate.max(1.0);
    let sin_w0 = w0.sin();
    let cos_w0 = w0.cos();
    let alpha = sin_w0 / (2.0 * q_clamped);
    let a = 10.0_f64.powf(gain_db / 40.0);

    match filter_type {
        EqFilterType::Peak => normalize_biquad(
            1.0 + alpha * a,
            -2.0 * cos_w0,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos_w0,
            1.0 - alpha / a,
        ),
        EqFilterType::LowShelf => {
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            normalize_biquad(
                a * (a + 1.0 - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                2.0 * a * (a - 1.0 - (a + 1.0) * cos_w0),
                a * (a + 1.0 - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                a + 1.0 + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                -2.0 * (a - 1.0 + (a + 1.0) * cos_w0),
                a + 1.0 + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        }
        EqFilterType::HighShelf => {
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            normalize_biquad(
                a * (a + 1.0 + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                -2.0 * a * (a - 1.0 + (a + 1.0) * cos_w0),
                a * (a + 1.0 + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                a + 1.0 - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                2.0 * (a - 1.0 - (a + 1.0) * cos_w0),
                a + 1.0 - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        }
        EqFilterType::LowPass => normalize_biquad(
            (1.0 - cos_w0) * 0.5,
            1.0 - cos_w0,
            (1.0 - cos_w0) * 0.5,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ),
        EqFilterType::HighPass => normalize_biquad(
            (1.0 + cos_w0) * 0.5,
            -(1.0 + cos_w0),
            (1.0 + cos_w0) * 0.5,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ),
        EqFilterType::BandPass => {
            normalize_biquad(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
        }
        EqFilterType::AllPass => normalize_biquad(
            1.0 - alpha,
            -2.0 * cos_w0,
            1.0 + alpha,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ),
        EqFilterType::Notch => normalize_biquad(
            1.0,
            -2.0 * cos_w0,
            1.0,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ),
    }
}

/// Evaluates `|H(e^jw)|` in dB for normalized biquad coefficients at `frequency` Hz.
pub fn magnitude_db_at_frequency(
    coeffs: BiquadCoefficients,
    frequency: f64,
    sample_rate: f64,
) -> f64 {
    let w = (2.0 * PI * frequency) / sample_rate.max(1.0);
    let cos1 = w.cos();
    let sin1 = w.sin();
    let cos2 = (2.0 * w).cos();
    let sin2 = (2.0 * w).sin();

    let num_real = coeffs.b0 + coeffs.b1 * cos1 + coeffs.b2 * cos2;
    let num_imag = -(coeffs.b1 * sin1 + coeffs.b2 * sin2);
    let den_real = 1.0 + coeffs.a1 * cos1 + coeffs.a2 * cos2;
    let den_imag = -(coeffs.a1 * sin1 + coeffs.a2 * sin2);

    let num_mag = num_real.hypot(num_imag);
    let den_mag = den_real.hypot(den_imag).max(MAGNITUDE_FLOOR);
    let mag = (num_mag / den_mag).max(MAGNITUDE_FLOOR);
    20.0 * mag.log10()
}

pub const fn effective_eq_filter_type(band: &EqBandModel, mode: EqMode) -> EqFilterType {
    match mode {
        EqMode::Graphic => EqFilterType::Peak,
        EqMode::Parametric => band.filter_type,
    }
}

pub fn is_eq_band_active(band: &EqBandModel, mode: EqMode) -> bool {
    if !band.enabled {
        return false;
    }
    let kind = effective_eq_filter_type(band, mode);
    if !kind.uses_gain() {
        return true;
    }
    band.gain.abs() > GAIN_EPSILON_DB
}

pub fn sample_log_frequencies(count: usize, min_freq: f64, max_freq: f64) -> Vec<f64> {
    let n = count.max(2);
    let log_min = min_freq.max(1.0).log10();
    let log_max = max_freq.max(min_freq + 1.0).log10();
    (0..n)
        .map(|i| {
            let ratio = i as f64 / (n - 1) as f64;
            10.0_f64.powf(log_min + ratio * (log_max - log_min))
        })
        .collect()
}

/// Computes single-band log-spaced frequency response curve.
pub fn compute_band_response(
    band: &EqBandModel,
    mode: EqMode,
    sample_rate: f64,
    point_count: usize,
) -> Vec<EqResponsePoint> {
    let freqs = sample_log_frequencies(point_count, EQ_MIN_FREQ_HZ, EQ_MAX_FREQ_HZ);
    if !is_eq_band_active(band, mode) {
        return freqs
            .into_iter()
            .map(|frequency| EqResponsePoint { frequency, db: 0.0 })
            .collect();
    }
    let coeffs = compute_biquad_coefficients(
        effective_eq_filter_type(band, mode),
        band.frequency,
        band.gain,
        band.q,
        sample_rate,
    );
    freqs
        .into_iter()
        .map(|frequency| EqResponsePoint {
            frequency,
            db: magnitude_db_at_frequency(coeffs, frequency, sample_rate),
        })
        .collect()
}

/// Computes composite EQ response across `bands` + `preamp_db`.
pub fn compute_composite_response(
    bands: &[EqBandModel],
    preamp_db: f64,
    mode: EqMode,
    sample_rate: f64,
    point_count: usize,
) -> Vec<EqResponsePoint> {
    let freqs = sample_log_frequencies(point_count, EQ_MIN_FREQ_HZ, EQ_MAX_FREQ_HZ);
    let mut totals = vec![preamp_db; freqs.len()];
    for band in bands {
        if !is_eq_band_active(band, mode) {
            continue;
        }
        let coeffs = compute_biquad_coefficients(
            effective_eq_filter_type(band, mode),
            band.frequency,
            band.gain,
            band.q,
            sample_rate,
        );
        for (idx, &f) in freqs.iter().enumerate() {
            totals[idx] += magnitude_db_at_frequency(coeffs, f, sample_rate);
        }
    }
    freqs
        .into_iter()
        .zip(totals)
        .map(|(frequency, db)| EqResponsePoint { frequency, db })
        .collect()
}

/// Maps `freq_hz` (`20..=20000`) to logarithmic `[0.0, 1.0]` X ratio.
pub fn freq_to_log_ratio(freq_hz: f64) -> f64 {
    let min_l = EQ_MIN_FREQ_HZ.log10();
    let max_l = EQ_MAX_FREQ_HZ.log10();
    ((freq_hz.clamp(EQ_MIN_FREQ_HZ, EQ_MAX_FREQ_HZ).log10() - min_l) / (max_l - min_l))
        .clamp(0.0, 1.0)
}

/// Maps logarithmic `[0.0, 1.0]` X ratio back to `freq_hz`.
pub fn log_ratio_to_freq(ratio: f64) -> f64 {
    let min_l = EQ_MIN_FREQ_HZ.log10();
    let max_l = EQ_MAX_FREQ_HZ.log10();
    10.0_f64.powf(min_l + ratio.clamp(0.0, 1.0) * (max_l - min_l))
}

/// Maps gain (`-18..=+18 dB`) to normalized `[0.0, 1.0]` bottom-to-top ratio (1.0 = +18dB, 0.0 = -18dB).
pub fn gain_to_unit_ratio(gain_db: f64, min_db: f64, max_db: f64) -> f64 {
    if (max_db - min_db).abs() < 1e-6 {
        return 0.5;
    }
    ((gain_db - min_db) / (max_db - min_db)).clamp(0.0, 1.0)
}

/// Inverse of [`gain_to_unit_ratio`].
pub fn unit_ratio_to_gain(ratio: f64, min_db: f64, max_db: f64) -> f64 {
    min_db + ratio.clamp(0.0, 1.0) * (max_db - min_db)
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
        match self {
            Self::Device => "跟随设备",
            Self::Fixed => "固定采样率",
            Self::MaxPcm => "最大设备 PCM",
            Self::PowerOf2 => "2 的整数倍升频",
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
        match self {
            Self::Native => "原生 (Native)",
            Self::High => "高品质 (High)",
            Self::Ultra => "超高品质 (Ultra)",
            Self::SoxrHq => "SoX HQ (libsoxr)",
            Self::SoxrVhq => "SoX VHQ (最高品质)",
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
        match self {
            Self::Linear => "线性相位 (陡峭)",
            Self::Minimum => "最小相位 (陡峭)",
            Self::LinearSmooth => "线性相位 (平缓)",
            Self::MinimumSmooth => "最小相位 (平缓)",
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
        match self {
            Self::Off => "关闭 (推荐)",
            Self::Tpdf => "TPDF 三角分布",
            Self::HighpassTpdf => "高通 TPDF",
            Self::NoiseShaped => "噪声整形",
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
    pub clip_count: u64,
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
            clip_count: 0,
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
}

impl Default for ConvolverStateView {
    fn default() -> Self {
        Self {
            impulse_asset_id: String::new(),
            impulse_path: String::new(),
            wet: 1.0,
            dry: 0.0,
            routing_mode: ConvolverRoutingMode::Diagonal,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vst3PluginSlotSummary {
    pub catalog_id: String,
    pub name: String,
    pub vendor: String,
    pub status: String,
    pub path: String,
}

/// Instance of a DSP graph node in the selected scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspNodeView {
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
}

impl DspNodeView {
    pub fn new(id: impl Into<String>, kind: DspNodeKind) -> Self {
        Self {
            id: id.into(),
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
        }
    }
}

/// OPRA headphone compensation profile summary (`OpraProfile` / `coreOpra.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpraProfileItem {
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
    pub active_eq_preset_id: String,
    pub eq_sample_rate_hz: f64,
    pub opra_query: String,
    pub opra_profiles: Vec<OpraProfileItem>,
    pub active_opra_id: Option<String>,
    pub audition: DspAuditionViewState,
    pub vst3_enabled: bool,
    pub vst3_catalog: Vec<Vst3PluginSlotSummary>,
    pub vst3_param_page: usize,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub status_message: String,
    pub open_dropdown: Option<String>,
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
            active_eq_preset_id: "flat".into(),
            eq_sample_rate_hz: EQ_DEFAULT_SAMPLE_RATE,
            opra_query: String::new(),
            opra_profiles: Vec::new(),
            active_opra_id: None,
            audition: DspAuditionViewState::default(),
            vst3_enabled: false,
            vst3_catalog: Vec::new(),
            vst3_param_page: 0,
            dirty: false,
            can_undo: false,
            can_redo: false,
            status_message: String::new(),
            open_dropdown: None,
        }
    }
}

/// Callback table decoupling [`AudioWorkspaceView`] from host state ownership.
#[derive(Clone, Default)]
pub struct DspWorkspaceActions {
    pub on_select_tab: Option<Rc<dyn Fn(AudioWorkspaceTab, &mut Window, &mut App)>>,
    pub on_toggle_dsp: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_select_scene: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_select_node: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_toggle_node: Option<Rc<dyn Fn(String, bool, &mut Window, &mut App)>>,
    pub on_move_node: Option<Rc<dyn Fn(usize, usize, &mut Window, &mut App)>>,
    pub on_add_node: Option<Rc<dyn Fn(DspNodeKind, &mut Window, &mut App)>>,
    pub on_remove_node: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_import_convolver_ir: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_update_convolver: Option<Rc<dyn Fn(String, ConvolverStateView, &mut Window, &mut App)>>,
    pub on_update_stereo: Option<Rc<dyn Fn(String, StereoFieldView, &mut Window, &mut App)>>,
    pub on_scan_vst3: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_assign_vst3: Option<Rc<dyn Fn(String, String, &mut Window, &mut App)>>,
    pub on_set_vst3_param: Option<Rc<dyn Fn(String, u32, f64, &mut Window, &mut App)>>,
    pub on_set_vst3_page: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_update_output_stage: Option<Rc<dyn Fn(DspOutputStageModel, &mut Window, &mut App)>>,
    pub on_toggle_eq: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_set_eq_mode: Option<Rc<dyn Fn(EqMode, &mut Window, &mut App)>>,
    pub on_set_eq_band_count: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_set_eq_preamp: Option<Rc<dyn Fn(f64, &mut Window, &mut App)>>,
    pub on_select_eq_band: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_update_eq_band: Option<Rc<dyn Fn(usize, EqBandModel, &mut Window, &mut App)>>,
    pub on_apply_eq_preset: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_search_opra: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_apply_opra: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_toggle_audition: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_switch_audition_branch: Option<Rc<dyn Fn(AuditionBranchView, &mut Window, &mut App)>>,
    pub on_toggle_dropdown: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App)>>,
    pub on_undo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_redo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_apply: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

#[derive(Default)]
struct EqCurveDragState {
    bounds: Arc<Mutex<Bounds<Pixels>>>,
    dragging_band: Arc<Mutex<Option<usize>>>,
}

#[derive(Default)]
struct RackDragState {
    source_idx: Arc<Mutex<Option<usize>>>,
}

/// Complete GPUI Audio / DSP Workspace element (`DspRackPage` + `EqualizerPage` + OPRA + A/B Audition).
#[derive(IntoElement)]
pub struct AudioWorkspaceView {
    id: ElementId,
    model: DspWorkspaceModel,
    actions: DspWorkspaceActions,
    style: StyleRefinement,
}

impl AudioWorkspaceView {
    pub fn new(id: impl Into<ElementId>, model: DspWorkspaceModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: DspWorkspaceActions::default(),
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: DspWorkspaceActions) -> Self {
        self.actions = actions;
        self
    }

    fn render_header(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let tab = model.active_tab;
        let on_tab_rack = self.actions.on_select_tab.clone();
        let on_tab_eq = self.actions.on_select_tab.clone();
        let on_toggle_dsp = self.actions.on_toggle_dsp.clone();
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_apply = self.actions.on_apply.clone();

        let scene_opts: Vec<SelectOption> = model
            .scenes
            .iter()
            .map(|s| SelectOption::new(s.id.clone(), s.name.clone()))
            .collect();
        let scene_open = model.open_dropdown.as_deref() == Some("scene");
        let on_tog_drop = self.actions.on_toggle_dropdown.clone();
        let on_sel_scene = self.actions.on_select_scene.clone();

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        BohrButton::new(format!("{}-tab-rack", self.id), "DSP 机架")
                            .variant(if tab == AudioWorkspaceTab::DspRack {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::NavigationLayers)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tab_rack {
                                    cb(AudioWorkspaceTab::DspRack, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-tab-eq", self.id), "均衡器与 OPRA")
                            .variant(if tab == AudioWorkspaceTab::Equalizer {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::PlaybackEqualizer)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tab_eq {
                                    cb(AudioWorkspaceTab::Equalizer, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrSelect::new(
                            format!("{}-scene-sel", self.id),
                            model.selected_scene_id.clone(),
                            scene_opts,
                        )
                        .open(scene_open)
                        .w(px(210.0))
                        .on_toggle(move |open, w, a| {
                            if let Some(cb) = &on_tog_drop {
                                cb(open.then(|| "scene".to_string()), w, a);
                            }
                        })
                        .on_select(move |val, w, a| {
                            if let Some(cb) = &on_sel_scene {
                                cb(val.to_string(), w, a);
                            }
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.fg_muted)
                                    .child("DSP 总开关"),
                            )
                            .child(
                                BohrSwitch::new(
                                    format!("{}-master-dsp", self.id),
                                    model.dsp_enabled,
                                )
                                .size(BohrSwitchSize::Md)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_toggle_dsp {
                                        cb(v, w, a);
                                    }
                                }),
                            ),
                    )
                    .child(
                        BohrIconButton::new(
                            format!("{}-undo", self.id),
                            ThemeIconSlot::NavigationBack,
                        )
                        .variant(BohrButtonVariant::Ghost)
                        .disabled(!model.can_undo)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_undo {
                                cb(w, a);
                            }
                        }),
                    )
                    .child(
                        BohrIconButton::new(
                            format!("{}-redo", self.id),
                            ThemeIconSlot::NavigationRefresh,
                        )
                        .variant(BohrButtonVariant::Ghost)
                        .disabled(!model.can_redo)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_redo {
                                cb(w, a);
                            }
                        }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-apply", self.id),
                            if model.dirty {
                                "应用更改 *"
                            } else {
                                "已同步"
                            },
                        )
                        .variant(if model.dirty {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_apply {
                                cb(w, a);
                            }
                        }),
                    ),
            )
    }

    fn render_audition_bar(&self, pal: &WorkspacePalette) -> gpui::Div {
        let aud = &self.model.audition;
        let on_tog = self.actions.on_toggle_audition.clone();
        let on_branch_a = self.actions.on_switch_audition_branch.clone();
        let on_branch_b = self.actions.on_switch_audition_branch.clone();
        let ok = aud.is_within_tolerance();

        let a_lufs = aud
            .branch_a_lufs
            .map(|v| format!("{v:.1} LUFS"))
            .unwrap_or_else(|| "-- LUFS".into());
        let b_lufs = aud
            .branch_b_lufs
            .map(|v| format!("{v:.1} LUFS"))
            .unwrap_or_else(|| "-- LUFS".into());
        let peak_str = aud
            .branch_b_true_peak_db
            .map(|v| format!("{v:.2} dBTP"))
            .unwrap_or_else(|| "-- dBTP".into());

        workspace_card(format!("{}-audition-card", self.id), pal)
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(section_heading(
                        "A/B 等响度试听",
                        format!(
                            "{} · Δ={:+.2} dB · TP {peak_str}",
                            aud.status_label, aud.match_offset_db
                        ),
                        pal,
                    ))
                    .child(badge_pill(
                        if ok {
                            "±0.1 LU 校准"
                        } else {
                            "超限保护"
                        },
                        if ok { pal.success } else { pal.warning },
                        if ok {
                            pal.success.opacity(0.16)
                        } else {
                            pal.warning.opacity(0.16)
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        BohrButton::new(format!("{}-ab-a", self.id), format!("A 原始 ({a_lufs})"))
                            .variant(if aud.active && aud.branch == AuditionBranchView::RawA {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .disabled(!aud.active || aud.busy)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_branch_a {
                                    cb(AuditionBranchView::RawA, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-ab-b", self.id), format!("B 效果 ({b_lufs})"))
                            .variant(
                                if aud.active && aud.branch == AuditionBranchView::ProcessedB {
                                    BohrButtonVariant::Primary
                                } else {
                                    BohrButtonVariant::Secondary
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .disabled(!aud.active || aud.busy)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_branch_b {
                                    cb(AuditionBranchView::ProcessedB, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrSwitch::new(format!("{}-ab-enable", self.id), aud.active)
                            .size(BohrSwitchSize::Md)
                            .disabled(aud.busy)
                            .on_toggle(move |next, w, a| {
                                if let Some(cb) = &on_tog {
                                    cb(next, w, a);
                                }
                            }),
                    ),
            )
    }

    fn render_dsp_rack(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let model = &self.model;
        let drag_entity = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-rack-drag", self.id))),
            cx,
            |_, _| RackDragState::default(),
        );
        let drag_src = drag_entity.read(cx).source_idx.clone();

        let drag_clear = drag_src.clone();
        let mut chain_col = workspace_card(format!("{}-chain-col", self.id), pal)
            .id(ElementId::Name(SharedString::from(format!(
                "{}-chain-col",
                self.id
            ))))
            .w(px(330.0))
            .flex_shrink_0()
            .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
                *drag_clear.lock() = None;
            })
            .child(section_heading(
                format!(
                    "信号链节点 ({} / {})",
                    model.nodes.len(),
                    DSP_NODE_CATALOG.len()
                ),
                "点击选中编辑 · 拖拽或使用上下箭头调整节点顺序",
                pal,
            ));

        let node_count = model.nodes.len();
        for (idx, node) in model.nodes.iter().enumerate() {
            let selected = model.selected_node_id.as_deref() == Some(node.id.as_str());
            let node_id = node.id.clone();
            let node_id_tog = node.id.clone();
            let node_id_del = node.id.clone();
            let on_sel = self.actions.on_select_node.clone();
            let on_tog = self.actions.on_toggle_node.clone();
            let on_move_up = self.actions.on_move_node.clone();
            let on_move_down = self.actions.on_move_node.clone();
            let on_drop_move = self.actions.on_move_node.clone();
            let on_del = self.actions.on_remove_node.clone();
            let src_down = drag_src.clone();
            let src_up = drag_src.clone();

            let latency_ms = node.latency_frames as f64 / model.eq_sample_rate_hz.max(1.0) * 1000.0;
            let status_badge = if node.bypassed {
                badge_pill("已旁通", pal.warning, pal.warning.opacity(0.16))
            } else if node.enabled && node.active {
                badge_pill(
                    format!("{latency_ms:.1}ms"),
                    pal.success,
                    pal.success.opacity(0.16),
                )
            } else {
                badge_pill("未启用", pal.fg_muted, pal.hover_bg)
            };

            let card = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{}-node-{idx}",
                    self.id
                ))))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .p(px(10.0))
                .rounded(pal.radius_md)
                .bg(if selected { pal.primary_soft } else { pal.bg })
                .border_1()
                .border_color(if selected {
                    pal.primary
                } else {
                    pal.card_border
                })
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    *src_down.lock() = Some(idx);
                })
                .on_mouse_up(MouseButton::Left, move |_, w, a| {
                    let from = src_up.lock().take();
                    if let Some(from_idx) = from {
                        if from_idx != idx {
                            if let Some(cb) = &on_drop_move {
                                cb(from_idx, idx, w, a);
                            }
                        }
                    }
                })
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_sel {
                        cb(node_id.clone(), w, a);
                    }
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.fg)
                                        .text_ellipsis()
                                        .child(format!("{}. {}", idx + 1, node.kind.label())),
                                )
                                .child(status_badge),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(pal.fg_muted)
                                .text_ellipsis()
                                .child(node.kind.description()),
                        ),
                )
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{}-actions-{idx}",
                            self.id
                        ))))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_mouse_up(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            BohrIconButton::new(
                                format!("{}-up-{idx}", self.id),
                                ThemeIconSlot::NavigationCollapse,
                            )
                            .variant(BohrButtonVariant::Ghost)
                            .disabled(idx == 0)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_move_up {
                                    cb(idx, idx.saturating_sub(1), w, a);
                                }
                            }),
                        )
                        .child(
                            BohrIconButton::new(
                                format!("{}-dn-{idx}", self.id),
                                ThemeIconSlot::NavigationExpand,
                            )
                            .variant(BohrButtonVariant::Ghost)
                            .disabled(idx + 1 >= node_count)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_move_down {
                                    cb(idx, idx + 1, w, a);
                                }
                            }),
                        )
                        .child(
                            BohrSwitch::new(format!("{}-ntog-{idx}", self.id), node.enabled)
                                .size(BohrSwitchSize::Md)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_tog {
                                        cb(node_id_tog.clone(), v, w, a);
                                    }
                                }),
                        )
                        .child(
                            BohrIconButton::new(
                                format!("{}-del-{idx}", self.id),
                                ThemeIconSlot::LibraryClear,
                            )
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_del {
                                    cb(node_id_del.clone(), w, a);
                                }
                            }),
                        ),
                );
            chain_col = chain_col.child(card);
        }

        // Catalog quick-add drawer for all 17 DspNodeKind processors.
        let mut catalog_grid = div().flex().flex_wrap().gap(px(6.0)).pt(px(6.0));
        for entry in DSP_NODE_CATALOG {
            let exists = entry.singleton && model.nodes.iter().any(|n| n.kind == entry.kind);
            let kind = entry.kind;
            let on_add = self.actions.on_add_node.clone();
            catalog_grid = catalog_grid.child(
                BohrButton::new(format!("{}-add-{}", self.id, entry.id), entry.label)
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .icon(entry.icon)
                    .disabled(exists)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_add {
                            cb(kind, w, a);
                        }
                    }),
            );
        }
        chain_col = chain_col
            .child(section_heading(
                "全部 17 种处理器节点",
                "点击添加到当前机架",
                pal,
            ))
            .child(catalog_grid);

        let right_col = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .flex_1()
            .min_w(px(320.0))
            .child(self.render_selected_node_inspector(pal))
            .child(self.render_output_stage_card(pal));

        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(px(14.0))
            .child(chain_col)
            .child(right_col)
    }

    fn render_selected_node_inspector(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let selected = model
            .selected_node_id
            .as_ref()
            .and_then(|id| model.nodes.iter().find(|n| &n.id == id));
        let Some(node) = selected else {
            return workspace_card(format!("{}-node-empty", self.id), pal).child(section_heading(
                "节点检视器",
                "从左侧信号链选择一个节点以查看或编辑其参数",
                pal,
            ));
        };

        let mut card = workspace_card(format!("{}-node-insp", self.id), pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    node.kind.label(),
                    node.kind.description(),
                    pal,
                ))
                .child(badge_pill(
                    node.kind.category().label(),
                    pal.primary,
                    pal.primary_soft,
                )),
        );

        match node.kind {
            DspNodeKind::Convolver => {
                let nid_ir = node.id.clone();
                let on_ir = self.actions.on_import_convolver_ir.clone();
                let conv_wet = node.convolver.clone();
                let conv_dry = node.convolver.clone();
                let nid_wet = node.id.clone();
                let nid_dry = node.id.clone();
                let on_wet = self.actions.on_update_convolver.clone();
                let on_dry = self.actions.on_update_convolver.clone();

                let path_text = if node.convolver.impulse_path.is_empty() {
                    "未加载脉冲响应 (IR)".to_string()
                } else {
                    node.convolver.impulse_path.clone()
                };
                card = card
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.fg_muted)
                                    .text_ellipsis()
                                    .child(path_text),
                            )
                            .child(
                                BohrButton::new(format!("{}-ir-load", self.id), "加载 IR 文件")
                                    .variant(BohrButtonVariant::Secondary)
                                    .size(BohrButtonSize::Sm)
                                    .icon(ThemeIconSlot::LibraryFolder)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_ir {
                                            cb(nid_ir.clone(), w, a);
                                        }
                                    }),
                            ),
                    )
                    .child(labeled_slider_row(
                        format!("{}-conv-wet", self.id),
                        "湿声比例 (Wet)",
                        "",
                        node.convolver.wet,
                        0.0,
                        1.0,
                        0.01,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_wet {
                                let mut next = conv_wet.clone();
                                next.wet = v;
                                cb(nid_wet.clone(), next, w, a);
                            }
                        },
                        pal,
                    ))
                    .child(labeled_slider_row(
                        format!("{}-conv-dry", self.id),
                        "干声直通 (Dry)",
                        "",
                        node.convolver.dry,
                        0.0,
                        1.0,
                        0.01,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_dry {
                                let mut next = conv_dry.clone();
                                next.dry = v;
                                cb(nid_dry.clone(), next, w, a);
                            }
                        },
                        pal,
                    ));
            }
            DspNodeKind::StereoField => {
                let sf = &node.stereo_field;
                let nid = &node.id;
                let fields: [(
                    &str,
                    &str,
                    f64,
                    f64,
                    f64,
                    f64,
                    fn(&mut StereoFieldView, f64),
                ); 4] = [
                    ("立体声宽度", "x", sf.width, 0.0, 2.5, 0.05, |s, v| {
                        s.width = v
                    }),
                    ("声像平衡", "", sf.balance, -1.0, 1.0, 0.02, |s, v| {
                        s.balance = v
                    }),
                    (
                        "中置增益 (Mid)",
                        "dB",
                        sf.mid_gain_db,
                        -12.0,
                        12.0,
                        0.2,
                        |s, v| s.mid_gain_db = v,
                    ),
                    (
                        "侧翼增益 (Side)",
                        "dB",
                        sf.side_gain_db,
                        -12.0,
                        12.0,
                        0.2,
                        |s, v| s.side_gain_db = v,
                    ),
                ];
                for (idx, (label, suffix, val, min, max, step, mutator)) in
                    fields.into_iter().enumerate()
                {
                    let base_sf = sf.clone();
                    let node_id = nid.clone();
                    let on_sf = self.actions.on_update_stereo.clone();
                    card = card.child(labeled_slider_row(
                        format!("{}-sf-{idx}", self.id),
                        label,
                        suffix,
                        val,
                        min,
                        max,
                        step,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_sf {
                                let mut next = base_sf.clone();
                                mutator(&mut next, v);
                                cb(node_id.clone(), next, w, a);
                            }
                        },
                        pal,
                    ));
                }
            }
            DspNodeKind::Vst3Plugin => {
                let on_scan = self.actions.on_scan_vst3.clone();
                let opts: Vec<SelectOption> = model
                    .vst3_catalog
                    .iter()
                    .map(|e| {
                        SelectOption::new(
                            e.catalog_id.clone(),
                            format!("{} · {} ({})", e.name, e.vendor, e.status),
                        )
                    })
                    .collect();
                let selected_id = node.vst3_catalog_id.clone().unwrap_or_default();
                let nid_assign = node.id.clone();
                let on_assign = self.actions.on_assign_vst3.clone();
                let on_tog_drop = self.actions.on_toggle_dropdown.clone();
                let open = model.open_dropdown.as_deref() == Some("vst3-slot");

                card = card
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                BohrSelect::new(format!("{}-vst3-sel", self.id), selected_id, opts)
                                    .open(open)
                                    .flex_1()
                                    .on_toggle(move |is_open, w, a| {
                                        if let Some(cb) = &on_tog_drop {
                                            cb(is_open.then(|| "vst3-slot".to_string()), w, a);
                                        }
                                    })
                                    .on_select(move |val, w, a| {
                                        if let Some(cb) = &on_assign {
                                            cb(nid_assign.clone(), val.to_string(), w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(format!("{}-vst3-scan", self.id), "扫描插件")
                                    .variant(BohrButtonVariant::Secondary)
                                    .size(BohrButtonSize::Sm)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_scan {
                                            cb(w, a);
                                        }
                                    }),
                            ),
                    )
                    .child(self.render_vst3_parameters(node, pal));
            }
            DspNodeKind::Equalizer => {
                let on_jump_eq = self.actions.on_select_tab.clone();
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(format!(
                                    "当前已启用 {} 个频段 ({} 模式)",
                                    model.eq_bands.len(),
                                    match model.eq_mode {
                                        EqMode::Graphic => "图形",
                                        EqMode::Parametric => "参数",
                                    }
                                )),
                        )
                        .child(
                            BohrButton::new(format!("{}-jump-eq", self.id), "打开 32 段频响视图")
                                .variant(BohrButtonVariant::Primary)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_jump_eq {
                                        cb(AudioWorkspaceTab::Equalizer, w, a);
                                    }
                                }),
                        ),
                );
            }
            _ => {
                card = card.child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(
                    format!(
                        "处理器 `{}` 已激活就绪 · 状态: {}",
                        node.kind.as_str(),
                        if node.enabled {
                            "运行中"
                        } else {
                            "已停用"
                        }
                    ),
                ));
            }
        }
        card
    }

    fn render_vst3_parameters(&self, node: &DspNodeView, pal: &WorkspacePalette) -> gpui::Div {
        const PAGE_SIZE: usize = 32;
        let visible: Vec<&Vst3ParameterView> =
            node.vst3_params.iter().filter(|p| !p.hidden).collect();
        let page_count = visible.len().max(1).div_ceil(PAGE_SIZE);
        let page = self.model.vst3_param_page.min(page_count.saturating_sub(1));
        let start = page * PAGE_SIZE;
        let slice = &visible[start.min(visible.len())..(start + PAGE_SIZE).min(visible.len())];

        let mut container = div().flex().flex_col().gap(px(8.0));
        if page_count > 1 {
            let on_prev = self.actions.on_set_vst3_page.clone();
            let on_next = self.actions.on_set_vst3_page.clone();
            container = container.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        BohrButton::new(format!("{}-vst3-prev", self.id), "上一页")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(page == 0)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_prev {
                                    cb(page.saturating_sub(1), w, a);
                                }
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.fg_muted)
                            .child(format!(
                                "{} / {} · {} 个参数",
                                page + 1,
                                page_count,
                                visible.len()
                            )),
                    )
                    .child(
                        BohrButton::new(format!("{}-vst3-next", self.id), "下一页")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(page + 1 >= page_count)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_next {
                                    cb(page + 1, w, a);
                                }
                            }),
                    ),
            );
        }

        for param in slice {
            let nid = node.id.clone();
            let pid = param.id;
            let on_set = self.actions.on_set_vst3_param.clone();
            if param.step_count == 1 {
                container = container.child(labeled_switch_row(
                    format!("{}-v3p-{pid}", self.id),
                    param.name.clone(),
                    param.unit.clone(),
                    param.normalized_value >= 0.5,
                    param.read_only,
                    move |checked, w, a| {
                        if let Some(cb) = &on_set {
                            cb(nid.clone(), pid, if checked { 1.0 } else { 0.0 }, w, a);
                        }
                    },
                    pal,
                ));
            } else {
                let step = if param.step_count > 1 {
                    1.0 / param.step_count as f64
                } else {
                    0.01
                };
                container = container.child(labeled_slider_row(
                    format!("{}-v3p-{pid}", self.id),
                    param.name.clone(),
                    param.unit.clone(),
                    param.normalized_value,
                    0.0,
                    1.0,
                    step,
                    param.read_only,
                    move |v, w, a| {
                        if let Some(cb) = &on_set {
                            cb(nid.clone(), pid, v, w, a);
                        }
                    },
                    pal,
                ));
            }
        }
        container
    }

    fn render_output_stage_card(&self, pal: &WorkspacePalette) -> gpui::Div {
        let out = &self.model.output_stage;
        let open_drop = &self.model.open_dropdown;
        let on_upd_rate = self.actions.on_update_output_stage.clone();
        let on_upd_qual = self.actions.on_update_output_stage.clone();
        let on_upd_phase = self.actions.on_update_output_stage.clone();
        let on_upd_dither = self.actions.on_update_output_stage.clone();
        let on_upd_hr_tog = self.actions.on_update_output_stage.clone();
        let on_upd_hr_db = self.actions.on_update_output_stage.clone();
        let on_upd_clamp = self.actions.on_update_output_stage.clone();
        let on_tog_drop = self.actions.on_toggle_dropdown.clone();

        let rate_opts: Vec<SelectOption> = DspOutputTargetRateMode::ALL
            .iter()
            .map(|m| SelectOption::new(m.as_str(), m.label()))
            .collect();
        let qual_opts: Vec<SelectOption> = DspResamplerQuality::ALL
            .iter()
            .map(|q| SelectOption::new(q.as_str(), q.label()))
            .collect();
        let phase_opts: Vec<SelectOption> = DspResamplerPhase::ALL
            .iter()
            .map(|p| SelectOption::new(p.as_str(), p.label()))
            .collect();
        let dither_opts: Vec<SelectOption> = DspDitherMode::ALL
            .iter()
            .map(|d| SelectOption::new(d.as_str(), d.label()))
            .collect();

        let base1 = out.clone();
        let base2 = out.clone();
        let base3 = out.clone();
        let base4 = out.clone();
        let base5 = out.clone();
        let base6 = out.clone();
        let base7 = out.clone();
        let drop1 = on_tog_drop.clone();
        let drop2 = on_tog_drop.clone();
        let drop3 = on_tog_drop.clone();
        let drop4 = on_tog_drop.clone();

        let rate_badge = format!(
            "{} -> {}",
            out.source_sample_rate_hz
                .map(|r| format!("{r} Hz"))
                .unwrap_or_else(|| "--".into()),
            out.actual_sample_rate_hz
                .map(|r| format!("{r} Hz"))
                .unwrap_or_else(|| "--".into()),
        );

        let mut card = workspace_card(format!("{}-output-stage", self.id), pal)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_heading(
                        "输出级 (OutputStage SRC / Dither / Headroom)",
                        format!("采样率流向: {rate_badge} · 削波计数: {}", out.clip_count),
                        pal,
                    ))
                    .child(badge_pill(
                        out.resampler_quality.label(),
                        pal.primary,
                        pal.primary_soft,
                    )),
            )
            .child(labeled_select_row(
                format!("{}-src-mode", self.id),
                "目标采样率策略",
                "控制重采样目标频率",
                out.target_rate_mode.as_str(),
                rate_opts,
                open_drop.as_deref() == Some("src-mode"),
                false,
                move |o, w, a| {
                    if let Some(cb) = &drop1 {
                        cb(o.then(|| "src-mode".to_string()), w, a);
                    }
                },
                move |val, w, a| {
                    if let Some(cb) = &on_upd_rate {
                        let mut next = base1.clone();
                        if let Some(found) = DspOutputTargetRateMode::ALL
                            .iter()
                            .find(|m| m.as_str() == val.as_ref())
                        {
                            next.target_rate_mode = *found;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_select_row(
                format!("{}-src-qual", self.id),
                "重采样品质",
                "SwResample / libsoxr",
                out.resampler_quality.as_str(),
                qual_opts,
                open_drop.as_deref() == Some("src-qual"),
                false,
                move |o, w, a| {
                    if let Some(cb) = &drop2 {
                        cb(o.then(|| "src-qual".to_string()), w, a);
                    }
                },
                move |val, w, a| {
                    if let Some(cb) = &on_upd_qual {
                        let mut next = base2.clone();
                        if let Some(found) = DspResamplerQuality::ALL
                            .iter()
                            .find(|m| m.as_str() == val.as_ref())
                        {
                            next.resampler_quality = *found;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_select_row(
                format!("{}-src-phase", self.id),
                "滤波器相位与滚降",
                "影响瞬态响应与振铃特征",
                out.resampler_phase.as_str(),
                phase_opts,
                open_drop.as_deref() == Some("src-phase"),
                false,
                move |o, w, a| {
                    if let Some(cb) = &drop3 {
                        cb(o.then(|| "src-phase".to_string()), w, a);
                    }
                },
                move |val, w, a| {
                    if let Some(cb) = &on_upd_phase {
                        let mut next = base3.clone();
                        if let Some(found) = DspResamplerPhase::ALL
                            .iter()
                            .find(|m| m.as_str() == val.as_ref())
                        {
                            next.resampler_phase = *found;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_select_row(
                format!("{}-dither", self.id),
                "抖动噪声整形 (Dither)",
                "降低量化截断失真",
                out.dither.as_str(),
                dither_opts,
                open_drop.as_deref() == Some("dither"),
                false,
                move |o, w, a| {
                    if let Some(cb) = &drop4 {
                        cb(o.then(|| "dither".to_string()), w, a);
                    }
                },
                move |val, w, a| {
                    if let Some(cb) = &on_upd_dither {
                        let mut next = base4.clone();
                        if let Some(found) = DspDitherMode::ALL
                            .iter()
                            .find(|m| m.as_str() == val.as_ref())
                        {
                            next.dither = *found;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_switch_row(
                format!("{}-hr-tog", self.id),
                "前置余量衰减 (Headroom)",
                "为高增益 EQ / 重采样预留安全余量 (默认 -3.0 dB)",
                out.headroom_enabled,
                false,
                move |checked, w, a| {
                    if let Some(cb) = &on_upd_hr_tog {
                        let mut next = base5.clone();
                        next.headroom_enabled = checked;
                        if checked && next.headroom_gain_db == 0.0 {
                            next.headroom_gain_db = -3.0;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ));

        if out.headroom_enabled {
            card = card.child(labeled_slider_row(
                format!("{}-hr-db", self.id),
                "Headroom 衰减量",
                "dB",
                out.headroom_gain_db,
                -30.0,
                0.0,
                0.5,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_upd_hr_db {
                        let mut next = base6.clone();
                        next.headroom_gain_db = v.clamp(-30.0, 0.0);
                        cb(next, w, a);
                    }
                },
                pal,
            ));
        }

        card.child(labeled_switch_row(
            format!("{}-safety-clamp", self.id),
            "真峰值安全限幅保护",
            "在 PCM 输出级硬钳位超限样本",
            out.safety_clamp,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_upd_clamp {
                    let mut next = base7.clone();
                    next.safety_clamp = checked;
                    cb(next, w, a);
                }
            },
            pal,
        ))
    }

    fn render_equalizer_tab(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let model = &self.model;
        let on_tog_eq = self.actions.on_toggle_eq.clone();
        let on_graphic = self.actions.on_set_eq_mode.clone();
        let on_param = self.actions.on_set_eq_mode.clone();
        let on_b10 = self.actions.on_set_eq_band_count.clone();
        let on_b32 = self.actions.on_set_eq_band_count.clone();
        let on_preamp = self.actions.on_set_eq_preamp.clone();

        let mut toolbar = workspace_card(format!("{}-eq-bar", self.id), pal)
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        BohrSwitch::new(format!("{}-eq-en", self.id), model.eq_enabled)
                            .size(BohrSwitchSize::Md)
                            .on_toggle(move |v, w, a| {
                                if let Some(cb) = &on_tog_eq {
                                    cb(v, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-eq-gr", self.id), "图形 EQ")
                            .variant(if model.eq_mode == EqMode::Graphic {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_graphic {
                                    cb(EqMode::Graphic, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-eq-pm", self.id), "参数 EQ")
                            .variant(if model.eq_mode == EqMode::Parametric {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_param {
                                    cb(EqMode::Parametric, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-eq-10b", self.id), "10 段")
                            .variant(if model.eq_bands.len() <= 10 {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_b10 {
                                    cb(10, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-eq-32b", self.id), "32 段")
                            .variant(if model.eq_bands.len() > 10 {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_b32 {
                                    cb(32, w, a);
                                }
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child("Preamp"),
                    )
                    .child(
                        div().w(px(140.0)).child(
                            BohrSlider::new(
                                format!("{}-eq-preamp", self.id),
                                model.eq_preamp_db,
                                -24.0,
                                24.0,
                            )
                            .step(0.5)
                            .on_change(move |v, _, w, a| {
                                if let Some(cb) = &on_preamp {
                                    cb(v, w, a);
                                }
                            }),
                        ),
                    )
                    .child(
                        EditableRangeValue::new(
                            format!("{}-eq-preamp-val", self.id),
                            model.eq_preamp_db,
                            -24.0,
                            24.0,
                        )
                        .step(0.5)
                        .suffix("dB"),
                    ),
            );

        for preset in &model.eq_presets {
            let pid = preset.id.clone();
            let active = model.active_eq_preset_id == preset.id;
            let on_pre = self.actions.on_apply_eq_preset.clone();
            toolbar = toolbar.child(
                BohrButton::new(
                    format!("{}-pre-{}", self.id, preset.id),
                    preset.name.clone(),
                )
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_pre {
                        cb(pid.clone(), w, a);
                    }
                }),
            );
        }

        let curve_card = self.render_eq_curve_canvas(window, cx, pal);
        let bands_editor = self.render_eq_bands_editor(pal);
        let opra_card = self.render_opra_browser(pal);

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(toolbar)
            .child(curve_card)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(12.0))
                    .child(bands_editor)
                    .child(opra_card),
            )
    }

    fn render_eq_curve_canvas(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let model = &self.model;
        let curve = compute_composite_response(
            &model.eq_bands,
            model.eq_preamp_db,
            model.eq_mode,
            model.eq_sample_rate_hz,
            EQ_DEFAULT_POINT_COUNT,
        );
        let bands = model.eq_bands.clone();
        let mode = model.eq_mode;
        let primary = pal.primary;
        let grid_color = pal.card_border;
        let selected_idx = model.selected_band_idx;

        let drag_state = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-eq-canvas-drag", self.id))),
            cx,
            |_, _| EqCurveDragState::default(),
        );
        let b_slot = drag_state.read(cx).bounds.clone();
        let d_slot = drag_state.read(cx).dragging_band.clone();
        let b_down = b_slot.clone();
        let d_down = d_slot.clone();
        let d_up = d_slot.clone();
        let d_out = d_slot.clone();

        let bands_for_down = model.eq_bands.clone();
        let bands_for_move = model.eq_bands.clone();
        let on_sel_band = self.actions.on_select_eq_band.clone();
        let on_upd_band = self.actions.on_update_eq_band.clone();
        let on_upd_band_down = self.actions.on_update_eq_band.clone();

        let update_from_point = move |rect: &Bounds<Pixels>,
                                      pos: gpui::Point<Pixels>,
                                      idx: usize,
                                      band: &EqBandModel|
              -> EqBandModel {
            let w = f32::from(rect.size.width).max(1.0) as f64;
            let h = f32::from(rect.size.height).max(1.0) as f64;
            let lx = (f32::from(pos.x - rect.origin.x) as f64 / w).clamp(0.0, 1.0);
            let ly = 1.0 - (f32::from(pos.y - rect.origin.y) as f64 / h).clamp(0.0, 1.0);
            let mut next = band.clone();
            if mode == EqMode::Parametric {
                next.frequency = log_ratio_to_freq(lx).round();
            }
            if effective_eq_filter_type(&next, mode).uses_gain() {
                next.gain =
                    (unit_ratio_to_gain(ly, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB) * 10.0).round() / 10.0;
            }
            let _ = idx;
            next
        };

        let mut band_nodes = div().relative().w_full().h(px(210.0));
        band_nodes = band_nodes
            .child(
                canvas(
                    move |bounds, _, _| bounds,
                    move |bounds, _, win, _| {
                        *b_slot.lock() = bounds;
                        let width = f32::from(bounds.size.width).max(1.0);
                        let height = f32::from(bounds.size.height).max(1.0);

                        // Horizontal 0 dB center & +/- 12 dB lines.
                        for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
                            let y = bounds.origin.y
                                + px(height
                                    * (1.0
                                        - gain_to_unit_ratio(db, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
                                            as f32));
                            let mut pb = PathBuilder::stroke(px(if db == 0.0 { 1.4 } else { 0.8 }));
                            pb.move_to(point(bounds.origin.x, y));
                            pb.line_to(point(bounds.origin.x + px(width), y));
                            if let Ok(path) = pb.build() {
                                win.paint_path(
                                    path,
                                    if db == 0.0 {
                                        grid_color.opacity(1.5)
                                    } else {
                                        grid_color.opacity(0.6)
                                    },
                                );
                            }
                        }

                        // Vertical logarithmic frequency tick lines.
                        for freq in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0] {
                            let x = bounds.origin.x + px(width * freq_to_log_ratio(freq) as f32);
                            let mut pb = PathBuilder::stroke(px(0.8));
                            pb.move_to(point(x, bounds.origin.y));
                            pb.line_to(point(x, bounds.origin.y + px(height)));
                            if let Ok(path) = pb.build() {
                                win.paint_path(path, grid_color.opacity(0.6));
                            }
                        }

                        // Composite RBJ response curve.
                        let mut curve_pb = PathBuilder::stroke(px(2.4));
                        for (i, pt) in curve.iter().enumerate() {
                            let x = bounds.origin.x
                                + px(width * freq_to_log_ratio(pt.frequency) as f32);
                            let y = bounds.origin.y
                                + px(height
                                    * (1.0
                                        - gain_to_unit_ratio(pt.db, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
                                            as f32));
                            let p = point(x, y);
                            if i == 0 {
                                curve_pb.move_to(p);
                            } else {
                                curve_pb.line_to(p);
                            }
                        }
                        if let Ok(path) = curve_pb.build() {
                            win.paint_path(path, primary);
                        }

                        // Band control markers.
                        for (idx, band) in bands.iter().enumerate() {
                            let cx = bounds.origin.x
                                + px(width * freq_to_log_ratio(band.frequency) as f32);
                            let cy = bounds.origin.y
                                + px(height
                                    * (1.0
                                        - gain_to_unit_ratio(
                                            band.gain,
                                            EQ_GAIN_MIN_DB,
                                            EQ_GAIN_MAX_DB,
                                        ) as f32));
                            let r = if idx == selected_idx { 6.0 } else { 4.0 };
                            let mut dot = PathBuilder::fill();
                            dot.add_polygon(
                                &[
                                    point(cx - px(r), cy),
                                    point(cx, cy - px(r)),
                                    point(cx + px(r), cy),
                                    point(cx, cy + px(r)),
                                ],
                                true,
                            );
                            if let Ok(path) = dot.build() {
                                win.paint_path(
                                    path,
                                    if idx == selected_idx {
                                        gpui::Hsla::white()
                                    } else {
                                        primary
                                    },
                                );
                            }
                        }

                        // MouseMove drag subscription for active curve band point.
                        let b_evt = b_slot.clone();
                        let d_evt = d_slot.clone();
                        let bands_evt = bands_for_move.clone();
                        let cb_evt = on_upd_band.clone();
                        win.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, a| {
                            if phase == DispatchPhase::Bubble && ev.dragging() {
                                if let Some(band_idx) = *d_evt.lock() {
                                    if let Some(band) = bands_evt.get(band_idx) {
                                        let rect = *b_evt.lock();
                                        let next =
                                            update_from_point(&rect, ev.position, band_idx, band);
                                        if let Some(cb) = &cb_evt {
                                            cb(band_idx, next, w, a);
                                        }
                                    }
                                }
                            }
                        });
                    },
                )
                .size_full(),
            )
            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, w, a| {
                let rect = *b_down.lock();
                let rw = f32::from(rect.size.width).max(1.0) as f64;
                let rh = f32::from(rect.size.height).max(1.0) as f64;
                let click_x =
                    (f32::from(ev.position.x - rect.origin.x) as f64 / rw).clamp(0.0, 1.0);
                let click_y =
                    1.0 - (f32::from(ev.position.y - rect.origin.y) as f64 / rh).clamp(0.0, 1.0);

                if let Some((best_idx, _)) =
                    bands_for_down.iter().enumerate().min_by(|(_, a), (_, b)| {
                        let da = (freq_to_log_ratio(a.frequency) - click_x).hypot(
                            gain_to_unit_ratio(a.gain, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB) - click_y,
                        );
                        let db = (freq_to_log_ratio(b.frequency) - click_x).hypot(
                            gain_to_unit_ratio(b.gain, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB) - click_y,
                        );
                        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                    })
                {
                    *d_down.lock() = Some(best_idx);
                    if let Some(cb) = &on_sel_band {
                        cb(best_idx, w, a);
                    }
                    if let Some(band) = bands_for_down.get(best_idx) {
                        let next = update_from_point(&rect, ev.position, best_idx, band);
                        if let Some(cb) = &on_upd_band_down {
                            cb(best_idx, next, w, a);
                        }
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, _| {
                *d_up.lock() = None;
            })
            .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, _, _| {
                *d_out.lock() = None;
            });

        workspace_card(format!("{}-eq-curve-card", self.id), pal)
            .child(section_heading(
                format!(
                    "RBJ 二阶滤波器合成频响曲线 ({} 段 · 20Hz - 20kHz)",
                    model.eq_bands.len()
                ),
                "拖动曲线频段控制点实时调节频率与增益",
                pal,
            ))
            .child(band_nodes)
    }

    fn render_eq_bands_editor(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let sel_idx = model
            .selected_band_idx
            .min(model.eq_bands.len().saturating_sub(1));
        let mut card = workspace_card(format!("{}-eq-bands", self.id), pal)
            .flex_1()
            .min_w(px(360.0))
            .child(section_heading(
                format!("频段调节 ({} 段)", model.eq_bands.len()),
                "支持 10/32 段切换、每段增益 / 频率 / Q / 滤波器类型与独立旁通",
                pal,
            ));

        // Selected band detail controls (parametric or graphic).
        if let Some(band) = model.eq_bands.get(sel_idx) {
            let b_freq = band.clone();
            let b_gain = band.clone();
            let b_q = band.clone();
            let b_en = band.clone();
            let b_filt = band.clone();
            let on_freq = self.actions.on_update_eq_band.clone();
            let on_gain = self.actions.on_update_eq_band.clone();
            let on_q = self.actions.on_update_eq_band.clone();
            let on_en = self.actions.on_update_eq_band.clone();
            let on_filt = self.actions.on_update_eq_band.clone();
            let on_tog_drop = self.actions.on_toggle_dropdown.clone();

            let filter_opts: Vec<SelectOption> = EqFilterType::ALL
                .iter()
                .map(|f| SelectOption::new(f.as_str(), f.label()))
                .collect();
            let open_f = model.open_dropdown.as_deref() == Some("eq-filter");

            card = card
                .child(labeled_switch_row(
                    format!("{}-band-en", self.id),
                    format!("频段 #{} ({:.0} Hz)", sel_idx + 1, band.frequency),
                    band.filter_type.label(),
                    band.enabled,
                    false,
                    move |checked, w, a| {
                        if let Some(cb) = &on_en {
                            let mut next = b_en.clone();
                            next.enabled = checked;
                            cb(sel_idx, next, w, a);
                        }
                    },
                    pal,
                ))
                .child(labeled_slider_row(
                    format!("{}-band-gain", self.id),
                    "增益",
                    "dB",
                    band.gain,
                    EQ_GAIN_MIN_DB,
                    EQ_GAIN_MAX_DB,
                    0.1,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_gain {
                            let mut next = b_gain.clone();
                            next.gain = v;
                            cb(sel_idx, next, w, a);
                        }
                    },
                    pal,
                ));

            if model.eq_mode == EqMode::Parametric {
                card = card
                    .child(labeled_slider_row(
                        format!("{}-band-freq", self.id),
                        "中心频率",
                        "Hz",
                        band.frequency,
                        EQ_MIN_FREQ_HZ,
                        EQ_MAX_FREQ_HZ,
                        1.0,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_freq {
                                let mut next = b_freq.clone();
                                next.frequency = v;
                                cb(sel_idx, next, w, a);
                            }
                        },
                        pal,
                    ))
                    .child(labeled_slider_row(
                        format!("{}-band-q", self.id),
                        "品质因数 (Q)",
                        "",
                        band.q,
                        0.1,
                        20.0,
                        0.05,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_q {
                                let mut next = b_q.clone();
                                next.q = v;
                                cb(sel_idx, next, w, a);
                            }
                        },
                        pal,
                    ))
                    .child(labeled_select_row(
                        format!("{}-band-flt", self.id),
                        "滤波器类型",
                        "仅参数均衡模式下可选全部 8 种二阶滤波器",
                        band.filter_type.as_str(),
                        filter_opts,
                        open_f,
                        false,
                        move |o, w, a| {
                            if let Some(cb) = &on_tog_drop {
                                cb(o.then(|| "eq-filter".to_string()), w, a);
                            }
                        },
                        move |val, w, a| {
                            if let Some(cb) = &on_filt {
                                let mut next = b_filt.clone();
                                if let Some(ft) = EqFilterType::from_str_id(val.as_ref()) {
                                    next.filter_type = ft;
                                }
                                cb(sel_idx, next, w, a);
                            }
                        },
                        pal,
                    ));
            }
        }

        // Compact band pill strip for fast selection across 10 or 32 bands.
        let mut strip = div().flex().flex_wrap().gap(px(4.0)).pt(px(4.0));
        for (idx, band) in model.eq_bands.iter().enumerate() {
            let on_sel = self.actions.on_select_eq_band.clone();
            let freq_txt = if band.frequency >= 1000.0 {
                format!("{:.1}k", band.frequency / 1000.0)
            } else {
                format!("{:.0}", band.frequency)
            };
            strip = strip.child(
                BohrButton::new(
                    format!("{}-bpill-{idx}", self.id),
                    format!("{freq_txt} {:+.1}", band.gain),
                )
                .variant(if idx == sel_idx {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_sel {
                        cb(idx, w, a);
                    }
                }),
            );
        }
        card.child(strip)
    }

    fn render_opra_browser(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let on_search = self.actions.on_search_opra.clone();
        let filtered = filter_opra_profiles(&model.opra_profiles, &model.opra_query);

        let mut card = workspace_card(format!("{}-opra-card", self.id), pal)
            .w(px(340.0))
            .flex_shrink_0()
            .child(section_heading(
                format!("OPRA 耳机校正库 ({} 条结果)", filtered.len()),
                "一键导入 AutoEq / Oratory1990 / Crinacle 耳机目标曲线",
                pal,
            ))
            .child(
                SearchField::new(format!("{}-opra-search", self.id), model.opra_query.clone())
                    .placeholder("搜索耳机型号、品牌或 Target...")
                    .on_change(move |q, w, a| {
                        if let Some(cb) = &on_search {
                            cb(q, w, a);
                        }
                    }),
            );

        for profile in filtered.into_iter().take(12) {
            let pid = profile.id.clone();
            let active = model.active_opra_id.as_deref() == Some(profile.id.as_str());
            let on_apply = self.actions.on_apply_opra.clone();
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .p(px(8.0))
                    .rounded(pal.radius_md)
                    .bg(if active { pal.primary_soft } else { pal.bg })
                    .border_1()
                    .border_color(if active { pal.primary } else { pal.card_border })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .text_ellipsis()
                                    .child(format!("{} {}", profile.vendor, profile.model)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(pal.fg_muted)
                                    .text_ellipsis()
                                    .child(format!(
                                        "{} · {} · {} 段",
                                        profile.target, profile.source, profile.band_count
                                    )),
                            ),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-opra-app-{}", self.id, profile.id),
                            if active { "已应用" } else { "应用" },
                        )
                        .variant(if active {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_apply {
                                cb(pid.clone(), w, a);
                            }
                        }),
                    ),
            );
        }

        if model.opra_profiles.is_empty() {
            card = card.child(
                BohrInput::new(
                    format!("{}-opra-hint", self.id),
                    "未加载本地 OPRA 数据库快照",
                )
                .disabled(true),
            );
        }

        card
    }
}

impl Styled for AudioWorkspaceView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for AudioWorkspaceView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = workspace_palette(cx);
        let header = self.render_header(&pal);
        let audition = self.render_audition_bar(&pal);
        let body = match self.model.active_tab {
            AudioWorkspaceTab::DspRack => self.render_dsp_rack(window, cx, &pal),
            AudioWorkspaceTab::Equalizer => self.render_equalizer_tab(window, cx, &pal),
        };

        let mut root = div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap(px(14.0))
            .p(px(16.0))
            .size_full()
            .overflow_y_scroll()
            .bg(pal.bg);
        *root.style() = self.style;
        root.child(header).child(audition).child(body)
    }
}
