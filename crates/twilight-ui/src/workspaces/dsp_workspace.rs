//! Native GPUI Audio & DSP Workspace:
//! - [`AudioWorkspaceView`]: Unified `DspRack` + `Equalizer` workspace.
//! - Exact RBJ Biquad frequency-response math (`compute_biquad_coefficients`, `compute_composite_response`)
//!   matching `src/shared/eqResponse.ts` / `ParametricEqProcessor.cpp`.
//! - All 17 [`DspNodeKind`] cards with drag/drop + button reordering (`move_dsp_node`).
//! - 10-band / 32-band interactive Graphic & Parametric Equalizer canvas (`PathBuilder` curves & handles).
//! - OPRA headphone profile browser, Equal-Loudness A/B [`DspAuditionViewState`] (`±0.1 LU`, `-0.99 dBTP`),
//!   Convolver IR loader, Stereo Field, paged 32-param VST3 inspector, and OutputStage SRC/dither/-3dB headroom.

use super::{
    WorkspacePalette, labeled_select_row, labeled_slider_row, labeled_switch_row, section_heading,
    workspace_card, workspace_palette,
};
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSelect, BohrSwitch,
    BohrSwitchSize, SearchField, SelectOption,
};
use crate::hsla_from_rgb_u8;
use crate::icons::{ThemeIcon, ui_svg_icon, ui_svgs};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, DispatchPhase, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathBuilder, Pixels,
    Point, RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Window, canvas, div, point, px, rgb, rgba,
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
    Overview,
    Equalizer,
    #[default]
    DspRack,
    Output,
    Library,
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
        let on_tab_ov = self.actions.on_select_tab.clone();
        let on_tab_eq = self.actions.on_select_tab.clone();
        let on_tab_rack = self.actions.on_select_tab.clone();
        let on_tab_out = self.actions.on_select_tab.clone();
        let on_tab_lib = self.actions.on_select_tab.clone();
        let on_toggle_dsp = self.actions.on_toggle_dsp.clone();

        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a12)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let pill_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a07)
        };

        let nav_tab = |id: String,
                       label: &'static str,
                       active: bool,
                       has_dot: bool,
                       on_click: Option<Rc<dyn Fn(&mut Window, &mut App)>>| {
            let mut el = div()
                .id(ElementId::Name(SharedString::from(id)))
                .h(px(46.0))
                .px(px(2.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .cursor_pointer()
                .border_b_2()
                .border_color(if active { ink } else { rgba(0x00000000) })
                .text_size(px(13.0))
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { ink } else { muted })
                .child(label);
            if has_dot {
                el = el.child(div().size(px(4.5)).rounded_full().bg(if model.eq_enabled {
                    rgb(0x3b82f6)
                } else {
                    muted.opacity(0.6)
                }));
            }
            if let Some(cb) = on_click {
                el = el.on_mouse_down(MouseButton::Left, move |_, w, a| cb(w, a));
            }
            el
        };

        let on_ov_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_ov.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::Overview, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        let on_eq_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_eq.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::Equalizer, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        let on_rack_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_rack.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::DspRack, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        let on_out_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_out.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::Output, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        let on_lib_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_lib.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::Library, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });

        let rate_hz = model
            .output_stage
            .actual_sample_rate_hz
            .unwrap_or(model.eq_sample_rate_hz as u32);
        let rate_khz = format!("{} kHz", rate_hz / 1000);
        let src_khz = model
            .output_stage
            .source_sample_rate_hz
            .map(|r| format!("FLAC 24 bit {} kHz", r / 1000))
            .unwrap_or_else(|| "PCM_U8 8 bit 8 kHz 64000 kbps".to_string());
        let mode_text = if model.direct_mode || !model.dsp_enabled {
            "Direct 直通"
        } else {
            "DSP 已激活"
        };

        div()
            .flex()
            .flex_col()
            .w_full()
            // Sub-nav bar (`总览 | 均衡器 • | 效果链 | 输出 | 资料库` + `[DSP] [信号路径] [弹出窗口]`)
            .child(
                div()
                    .w_full()
                    .h(px(46.0))
                    .px(px(28.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(24.0))
                            .child(nav_tab(
                                format!("{}-tab-ov", self.id),
                                "总览",
                                tab == AudioWorkspaceTab::Overview,
                                false,
                                on_ov_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-eq", self.id),
                                "均衡器",
                                tab == AudioWorkspaceTab::Equalizer,
                                true,
                                on_eq_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-rack", self.id),
                                "效果链",
                                tab == AudioWorkspaceTab::DspRack,
                                false,
                                on_rack_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-out", self.id),
                                "输出",
                                tab == AudioWorkspaceTab::Output,
                                false,
                                on_out_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-lib", self.id),
                                "资料库",
                                tab == AudioWorkspaceTab::Library,
                                false,
                                on_lib_cb,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .px(px(10.0))
                                    .h(px(28.0))
                                    .rounded(px(7.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .child(
                                        BohrSwitch::new(
                                            format!("{}-master-dsp", self.id),
                                            model.dsp_enabled,
                                        )
                                        .size(BohrSwitchSize::Md)
                                        .subtle_off(true)
                                        .on_toggle(
                                            move |v, w, a| {
                                                if let Some(cb) = &on_toggle_dsp {
                                                    cb(v, w, a);
                                                }
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(muted)
                                            .child("DSP"),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(11.0))
                                    .h(px(28.0))
                                    .rounded(px(7.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("☍  信号路径"),
                            )
                            .child(
                                div()
                                    .px(px(11.0))
                                    .h(px(28.0))
                                    .rounded(px(7.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("❐  弹出窗口"),
                            ),
                    ),
            )
            // Telemetry bar (`● Direct 直通 | PCM_U8 ... > Direct 直通 > 🎧 ... | ACK 4 / 4`)
            .child(
                div()
                    .w_full()
                    .h(px(34.0))
                    .px(px(28.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().size(px(5.5)).rounded_full().bg(
                                        if model.dsp_enabled && !model.direct_mode {
                                            rgb(0x22c55e)
                                        } else {
                                            muted.opacity(0.65)
                                        },
                                    ))
                                    .child(mode_text),
                            )
                            .child(div().text_color(muted.opacity(0.35)).child("|"))
                            .child(src_khz)
                            .child(div().text_color(muted.opacity(0.45)).child("›"))
                            .child(mode_text)
                            .child(div().text_color(muted.opacity(0.45)).child("›"))
                            .child(format!("🎧  输出设备 (WASAPI)  {rate_khz}")),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted.opacity(0.75))
                            .child("ACK  4 / 4"),
                    ),
            )
            // Notice banner when Direct mode or DSP bypassed (shown on Equalizer / DspRack / Output like Electron)
            .when(
                matches!(
                    tab,
                    AudioWorkspaceTab::Equalizer
                        | AudioWorkspaceTab::DspRack
                        | AudioWorkspaceTab::Output
                ),
                |this| {
                    this.child(
                        div().w_full().px(px(28.0)).pt(px(12.0)).child(
                            div()
                                .w_full()
                                .px(px(14.0))
                                .py(px(10.0))
                                .rounded(px(8.0))
                                .bg(if dark {
                                    rgba(0xffffff05)
                                } else {
                                    rgba(0x0f172a05)
                                })
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(if model.direct_mode || !model.dsp_enabled {
                                    "ⓘ  Direct 正在旁路音效，退出直通后才能听到调整。"
                                } else {
                                    "ⓘ  DSP 处理链已实时挂载到原生音频引擎，改动将零爆音平滑过渡。"
                                }),
                        ),
                    )
                },
            )
    }

    fn render_dsp_rack(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let panel_bg = if dark { rgb(0x14161b) } else { rgb(0xffffff) };
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_apply = self.actions.on_apply.clone();

        let drag_entity = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-rack-drag", self.id))),
            cx,
            |_, _| RackDragState::default(),
        );
        let drag_src = drag_entity.read(cx).source_idx.clone();

        // Save status toolbar (`● 已保存` | `↺ ↻ [还原] ⋯ [保存更改]`)
        let save_bar = div()
            .w_full()
            .px(px(16.0))
            .py(px(10.0))
            .rounded(px(9.0))
            .bg(panel_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().size(px(6.0)).rounded_full().bg(if model.dirty {
                        rgb(0xf59e0b)
                    } else {
                        rgb(0x22c55e)
                    }))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(if model.dirty {
                                rgb(0xfbbf24)
                            } else {
                                rgb(0x86efac)
                            })
                            .child(if model.dirty {
                                "未保存更改"
                            } else {
                                "已保存"
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-undo-btn",
                                self.id
                            ))))
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .text_color(if model.can_undo {
                                ink
                            } else {
                                muted.opacity(0.5)
                            })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_undo {
                                    cb(w, a);
                                }
                            })
                            .child("↺"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-redo-btn",
                                self.id
                            ))))
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .text_color(if model.can_redo {
                                ink
                            } else {
                                muted.opacity(0.5)
                            })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_redo {
                                    cb(w, a);
                                }
                            })
                            .child("↻"),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child("还原"),
                    )
                    .child(div().px(px(6.0)).text_color(muted).child("⋯"))
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-save-btn",
                                self.id
                            ))))
                            .px(px(14.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(if model.dirty {
                                rgb(0x2563eb)
                            } else {
                                rgba(0xffffff10)
                            })
                            .border_1()
                            .border_color(if model.dirty { rgb(0x3b82f6) } else { border_c })
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if model.dirty { rgb(0xffffff) } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_apply {
                                    cb(w, a);
                                }
                            })
                            .child("保存更改"),
                    ),
            );

        // Left column: Scenes (`场景 1`)
        let mut scenes_col = div()
            .w(px(210.0))
            .flex_shrink_0()
            .p(px(16.0))
            .border_r_1()
            .border_color(border_c)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("场景"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(model.scenes.len().to_string()),
                            ),
                    )
                    .child(div().text_size(px(15.0)).text_color(muted).child("+")),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(px(17.0))
                    .text_color(muted)
                    .child(
                        "引擎按优先级自动选择匹配当前设备与格式的场景，也可以固定使用其中一个。",
                    ),
            );

        for sc in &model.scenes {
            let sid = sc.id.clone();
            let selected = sc.id == model.selected_scene_id;
            let on_sel = self.actions.on_select_scene.clone();
            scenes_col = scenes_col.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-sc-{}",
                        self.id, sc.id
                    ))))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(9.0))
                    .bg(if selected {
                        subtle_bg
                    } else {
                        rgba(0x00000000)
                    })
                    .border_1()
                    .border_color(if selected { border_c } else { rgba(0x00000000) })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(sid.clone(), w, a);
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(9.0))
                            .child(div().size(px(6.5)).rounded_full().bg(rgb(0x22c55e)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(sc.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(0x4ade80))
                                            .child("正在播放"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(sc.priority.to_string()),
                    ),
            );
        }
        scenes_col = scenes_col.child(
            div()
                .mt(px(4.0))
                .text_size(px(11.5))
                .text_color(muted)
                .child("场景管理  ⌄"),
        );

        // Middle column: Signal Chain timeline (`信号链` + `01..N` zero-overlap rows!)
        let active_processing = model
            .nodes
            .iter()
            .filter(|n| n.enabled && !n.bypassed && !model.direct_mode && model.dsp_enabled)
            .count();
        let drag_clear = drag_src.clone();
        let mut chain_col = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{}-chain-col",
                self.id
            ))))
            .w(px(292.0))
            .flex_shrink_0()
            .p(px(16.0))
            .border_r_1()
            .border_color(border_c)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
                *drag_clear.lock() = None;
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pb(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child("信号链"),
                    )
                    .child(div().text_size(px(11.0)).text_color(muted).child(format!(
                        "{} 个节点 · {} 个处理中",
                        model.nodes.len(),
                        active_processing
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(6.0))
                    .py(px(4.0))
                    .child(
                        div()
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded_full()
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child("→"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("输入"),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child("场景与自动匹配"),
                            ),
                    ),
            );

        let mut chain_nodes_wrap = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            // Continuous vertical signal-chain rail running through every node status dot
            .child(
                div()
                    .absolute()
                    .left(px(13.0))
                    .top(px(6.0))
                    .bottom(px(18.0))
                    .w(px(1.0))
                    .bg(if dark {
                        rgba(0xffffff18)
                    } else {
                        rgba(0x0f172a18)
                    }),
            );

        let node_count = model.nodes.len();
        for (idx, node) in model.nodes.iter().enumerate() {
            let selected = model.selected_node_id.as_deref() == Some(node.id.as_str());
            let node_id = node.id.clone();
            let node_id_tog = node.id.clone();
            let node_id_del = node.id.clone();
            let next_enabled = !node.enabled;
            let on_sel = self.actions.on_select_node.clone();
            let on_tog = self.actions.on_toggle_node.clone();
            let on_move_up = self.actions.on_move_node.clone();
            let on_move_down = self.actions.on_move_node.clone();
            let on_drop_move = self.actions.on_move_node.clone();
            let on_del = self.actions.on_remove_node.clone();
            let src_down = drag_src.clone();
            let src_up = drag_src.clone();

            let state_text =
                if model.direct_mode || !model.dsp_enabled || node.bypassed || !node.enabled {
                    "已旁路"
                } else {
                    "处理中"
                };

            let row = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{}-node-{idx}",
                    self.id
                ))))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(if selected {
                    rgba(0xffffff0a)
                } else {
                    rgba(0x00000000)
                })
                .border_1()
                .border_color(if selected {
                    rgba(0xffffff24)
                } else {
                    rgba(0x00000000)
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
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded_full()
                                .border_1()
                                .border_color(if state_text == "处理中" {
                                    rgb(0x22c55e)
                                } else {
                                    muted.opacity(0.6)
                                })
                                .bg(if state_text == "处理中" {
                                    rgb(0x22c55e)
                                } else {
                                    rgba(0x00000000)
                                }),
                        )
                        .child(
                            div()
                                .w(px(20.0))
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("{:02}", idx + 1)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(if selected {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(ink)
                                        .text_ellipsis()
                                        .child(node.kind.label()),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(if state_text == "处理中" {
                                            rgb(0x4ade80)
                                        } else {
                                            muted
                                        })
                                        .child(state_text),
                                ),
                        ),
                )
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{}-actions-{idx}",
                            self.id
                        ))))
                        .flex()
                        .flex_row()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(11.0))
                        .text_color(muted)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-up-{idx}",
                                    self.id
                                ))))
                                .px(px(2.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if idx > 0 {
                                        if let Some(cb) = &on_move_up {
                                            cb(idx, idx - 1, w, a);
                                        }
                                    }
                                })
                                .child("↑"),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-dn-{idx}",
                                    self.id
                                ))))
                                .px(px(2.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if idx + 1 < node_count {
                                        if let Some(cb) = &on_move_down {
                                            cb(idx, idx + 1, w, a);
                                        }
                                    }
                                })
                                .child("↓"),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-ntog-{idx}",
                                    self.id
                                ))))
                                .px(px(2.0))
                                .text_color(if node.enabled && !model.direct_mode {
                                    rgb(0x60a5fa)
                                } else {
                                    muted
                                })
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_tog {
                                        cb(node_id_tog.clone(), next_enabled, w, a);
                                    }
                                })
                                .child("⏻"),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-del-{idx}",
                                    self.id
                                ))))
                                .px(px(2.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_del {
                                        cb(node_id_del.clone(), w, a);
                                    }
                                })
                                .child("×"),
                        ),
                );
            chain_nodes_wrap = chain_nodes_wrap.child(row);
        }
        chain_col = chain_col.child(chain_nodes_wrap);

        let current_scene_name = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Default".to_string());

        let right_workspace = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            // Scene top metadata bar (`Default ● 正在播放 | 优先级 0 | 保存后会重新应用 [任意设备与格式]` + `[固定使用此场景] [恢复自动匹配]`)
            .child(
                div()
                    .px(px(20.0))
                    .py(px(14.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(current_scene_name),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(11.0))
                                    .text_color(rgb(0x4ade80))
                                    .child(div().size(px(5.5)).rounded_full().bg(rgb(0x22c55e)))
                                    .child("正在播放"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted.opacity(0.4))
                                    .child("|"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("优先级 0"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted.opacity(0.4))
                                    .child("|"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("保存后会重新应用"),
                            )
                            .child(
                                div()
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child("任意设备与格式"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .text_size(px(11.5))
                                    .text_color(ink)
                                    .child("⌖  固定使用此场景"),
                            )
                            .child(
                                div()
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("↻  恢复自动匹配"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(chain_col)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .p(px(20.0))
                            .flex()
                            .flex_col()
                            .gap(px(18.0))
                            .child(self.render_selected_node_inspector(pal)),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .child(save_bar)
            .child(
                div()
                    .w_full()
                    .rounded(px(10.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(scenes_col)
                    .child(right_workspace),
            )
    }

    fn render_selected_node_inspector(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a14)
        };
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        let selected = model
            .selected_node_id
            .as_ref()
            .and_then(|id| model.nodes.iter().find(|n| &n.id == id))
            .or_else(|| model.nodes.first());
        let Some(node) = selected else {
            return div().child(section_heading(
                "处理器参数",
                "从左侧信号链选择一个节点以查看或编辑其参数",
                pal,
            ));
        };

        let on_tog_node = self.actions.on_toggle_node.clone();
        let nid_tog = node.id.clone();

        let mut container = div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            // Segmented header (`[处理器参数 | 场景规则]` + `↻ 重置参数`)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .child(
                                div()
                                    .px(px(12.0))
                                    .py(px(5.0))
                                    .rounded(px(7.0))
                                    .bg(rgba(0xffffff12))
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("处理器参数"),
                            )
                            .child(
                                div()
                                    .px(px(12.0))
                                    .py(px(5.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("场景规则"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child("↻  重置参数"),
                    ),
            )
            // Selected processor hero header
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .w(px(44.0))
                                    .h(px(44.0))
                                    .rounded(px(11.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        ThemeIcon::new(node.kind.icon_slot())
                                            .size(px(20.0))
                                            .color(ink),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child(node.kind.category().label()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(node.kind.label()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(node.kind.description()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                BohrSwitch::new(
                                    format!("{}-insp-en", self.id),
                                    node.enabled && !model.direct_mode,
                                )
                                .size(BohrSwitchSize::Md)
                                .subtle_off(true)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_tog_node {
                                        cb(nid_tog.clone(), v, w, a);
                                    }
                                }),
                            )
                            .child(div().text_size(px(11.5)).text_color(muted).child(
                                if node.enabled && !model.direct_mode {
                                    "处理中"
                                } else {
                                    "已旁路"
                                },
                            )),
                    ),
            );

        let field_box = |label: &'static str, value: &'static str, has_chevron: bool| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(div().text_size(px(11.0)).text_color(muted).child(label))
                .child(
                    div()
                        .h(px(36.0))
                        .px(px(12.0))
                        .rounded(px(7.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border_c)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.5))
                        .text_color(ink)
                        .child(value)
                        .when(has_chevron, |this| {
                            this.child(div().text_size(px(11.0)).text_color(muted).child("⌄"))
                        }),
                )
        };

        match node.kind {
            DspNodeKind::ReplayGain => {
                container = container.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap(px(12.0))
                        .child(field_box("Mode", "Off", true))
                        .child(field_box("Preamp dB", "0", false))
                        .child(field_box("无响度标签时的增益 · dB", "0", false))
                        .child(
                            div()
                                .flex_1()
                                .h(px(36.0))
                                .px(px(12.0))
                                .rounded(px(7.0))
                                .bg(subtle_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(32.0))
                                        .h(px(18.0))
                                        .rounded_full()
                                        .px(px(2.0))
                                        .bg(if model.clip_guard {
                                            rgb(0xffffff)
                                        } else {
                                            rgba(0xffffff20)
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .child(
                                            div().size(px(14.0)).rounded_full().bg(rgb(0x0f172a)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(ink)
                                        .child("Clip guard"),
                                ),
                        ),
                );
            }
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
                container = container
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().text_size(px(12.0)).text_color(muted).child(path_text))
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
                    container = container.child(labeled_slider_row(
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
                container = container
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
                container = container.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(12.0)).text_color(muted).child(format!(
                            "当前已配置 {} 个频段 ({} 模式)",
                            model.eq_bands.len(),
                            match model.eq_mode {
                                EqMode::Graphic => "图形",
                                EqMode::Parametric => "参数",
                            }
                        )))
                        .child(
                            BohrButton::new(format!("{}-jump-eq", self.id), "前往均衡器标签")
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
                container = container.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(12.0))
                        .child(field_box("处理模式", "Standard", true))
                        .child(field_box("阈值 / 增益", "0.0 dB", false))
                        .child(field_box("干湿比", "100%", false)),
                );
            }
        }

        container
            .child(
                div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(border_c)
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child("▸  原始配置 · JSON"),
            )
            .child(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(11.0))
                    .rounded(px(8.0))
                    .bg(rgba(0xb4530922))
                    .border_1()
                    .border_color(rgba(0xf59e0b38))
                    .text_size(px(11.5))
                    .text_color(rgb(0xfbbf24))
                    .child(if model.direct_mode || !model.dsp_enabled {
                        "ⓘ  Direct 模式正在旁路处理。"
                    } else {
                        "ⓘ  当前节点已接入实时 DSP 处理图。"
                    }),
            )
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

    fn render_equalizer_tab(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let panel_bg = if dark { rgb(0x14161b) } else { rgb(0xffffff) };
        let pill_bg = if dark {
            rgba(0x1f2b3c88)
        } else {
            rgba(0x0f172a0a)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        let on_tog_eq = self.actions.on_toggle_eq.clone();
        let on_graphic = self.actions.on_set_eq_mode.clone();
        let on_param = self.actions.on_set_eq_mode.clone();
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_ab_a = self.actions.on_switch_audition_branch.clone();
        let on_ab_b = self.actions.on_switch_audition_branch.clone();
        let on_pre_cycle = self.actions.on_apply_eq_preset.clone();
        let on_reset = self.actions.on_apply_eq_preset.clone();

        let next_preset_id = model
            .eq_presets
            .iter()
            .position(|p| p.id == model.active_eq_preset_id)
            .map(|i| (i + 1) % model.eq_presets.len().max(1))
            .and_then(|i| model.eq_presets.get(i))
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "flat".into());

        // Toolbar (`[图形 | 参数]  ↺ ↻  A B A → B  [选择预设 v] [○ 自动增益补偿] [重置] [另存为]` + right `[已关闭/已开启 switch]`)
        let toolbar = div()
            .w_full()
            .px(px(16.0))
            .py(px(11.0))
            .rounded(px(10.0))
            .bg(panel_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .p(px(2.0))
                            .rounded(px(7.0))
                            .bg(rgba(0xffffff08))
                            .border_1()
                            .border_color(border_c)
                            .child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-eq-gr",
                                        self.id
                                    ))))
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if model.eq_mode == EqMode::Graphic {
                                        rgba(0xffffff16)
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .text_size(px(11.5))
                                    .font_weight(if model.eq_mode == EqMode::Graphic {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if model.eq_mode == EqMode::Graphic {
                                        ink
                                    } else {
                                        muted
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_graphic {
                                            cb(EqMode::Graphic, w, a);
                                        }
                                    })
                                    .child("图形"),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-eq-pm",
                                        self.id
                                    ))))
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if model.eq_mode == EqMode::Parametric {
                                        rgba(0xffffff16)
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .text_size(px(11.5))
                                    .font_weight(if model.eq_mode == EqMode::Parametric {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if model.eq_mode == EqMode::Parametric {
                                        ink
                                    } else {
                                        muted
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_param {
                                            cb(EqMode::Parametric, w, a);
                                        }
                                    })
                                    .child("参数"),
                            ),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-eq-undo",
                                self.id
                            ))))
                            .px(px(4.0))
                            .text_size(px(13.0))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_undo {
                                    cb(w, a);
                                }
                            })
                            .child("↺"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-eq-redo",
                                self.id
                            ))))
                            .px(px(4.0))
                            .text_size(px(13.0))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_redo {
                                    cb(w, a);
                                }
                            })
                            .child("↻"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ab-a",
                                self.id
                            ))))
                            .px(px(6.0))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x3b82f6))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ab_a {
                                    cb(AuditionBranchView::RawA, w, a);
                                }
                            })
                            .child("A"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ab-b",
                                self.id
                            ))))
                            .px(px(6.0))
                            .text_size(px(11.5))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ab_b {
                                    cb(AuditionBranchView::ProcessedB, w, a);
                                }
                            })
                            .child("B"),
                    )
                    .child(div().text_size(px(11.5)).text_color(muted).child("A → B"))
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-eq-preset",
                                self.id
                            ))))
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(rgba(0x3b82f630))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_pre_cycle {
                                    cb(next_preset_id.clone(), w, a);
                                }
                            })
                            .child("选择预设  ⌄"),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(rgba(0x3b82f630))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(ink)
                            .child("○  自动增益补偿"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-eq-reset",
                                self.id
                            ))))
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(rgba(0x3b82f630))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_reset {
                                    cb("flat".to_string(), w, a);
                                }
                            })
                            .child("重置"),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(rgba(0x3b82f630))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(ink)
                            .child("另存为"),
                    ),
            )
            .child(
                div()
                    .px(px(10.0))
                    .h(px(30.0))
                    .rounded(px(7.0))
                    .bg(rgba(0xffffff07))
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(if model.eq_enabled { ink } else { muted })
                            .child(if model.eq_enabled {
                                "已开启"
                            } else {
                                "已关闭"
                            }),
                    )
                    .child(
                        BohrSwitch::new(format!("{}-eq-en", self.id), model.eq_enabled)
                            .size(BohrSwitchSize::Md)
                            .subtle_off(true)
                            .on_toggle(move |v, w, a| {
                                if let Some(cb) = &on_tog_eq {
                                    cb(v, w, a);
                                }
                            }),
                    ),
            );

        if model.eq_mode == EqMode::Parametric {
            return self.render_parametric_eq_tab(window, cx, pal);
        }

        let curve_card = self.render_eq_curve_canvas(window, cx, pal);
        let bottom_panel = self.render_graphic_fader_bank(pal);

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .child(toolbar)
            .child(
                div()
                    .w_full()
                    .p(px(18.0))
                    .rounded(px(10.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(curve_card)
                    .child(bottom_panel),
            )
    }

    fn render_graphic_fader_bank(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff10)
        } else {
            rgba(0x0f172a12)
        };
        let track_c = if dark {
            rgba(0xffffff1a)
        } else {
            rgba(0x0f172a1c)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        let render_vertical_fader =
            |id: String,
             val_db: f64,
             label: String,
             is_preamp: bool,
             on_click_step: Option<Rc<dyn Fn(f64, &mut Window, &mut App)>>| {
                let ratio = gain_to_unit_ratio(val_db, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB) as f32;
                let track_h = 156.0_f32;
                let thumb_top = (1.0 - ratio) * (track_h - 14.0);
                let val_str = if val_db.abs() < 0.05 {
                    "0.0".to_string()
                } else {
                    format!("{val_db:+.1}")
                };
                div()
                    .id(ElementId::Name(SharedString::from(id)))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .py(px(8.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                        if let Some(cb) = &on_click_step {
                            let next = if val_db.abs() < 0.05 { 3.0 } else { 0.0 };
                            cb(next, w, a);
                        }
                    })
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(val_str),
                    )
                    .child(
                        div()
                            .relative()
                            .w(px(24.0))
                            .h(px(track_h))
                            .flex()
                            .justify_center()
                            .child(div().w(px(3.0)).h_full().rounded_full().bg(track_c))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(thumb_top - 1.0))
                                    .left(px(4.0))
                                    .size(px(16.0))
                                    .rounded_full()
                                    .bg(if is_preamp {
                                        rgb(0xffffff)
                                    } else {
                                        rgb(0x2563eb)
                                    })
                                    .border(px(2.5))
                                    .border_color(rgb(0xffffff)),
                            ),
                    )
                    .child(div().text_size(px(10.5)).text_color(muted).child(label))
            };

        let on_pre = self.actions.on_set_eq_preamp.clone();
        let mut row = div()
            .w_full()
            .pt(px(10.0))
            .border_t_1()
            .border_color(border_c)
            .flex()
            .flex_row()
            .items_center()
            .child(render_vertical_fader(
                format!("{}-fader-preamp", self.id),
                model.eq_preamp_db,
                "PREAMP".to_string(),
                true,
                on_pre,
            ))
            .child(div().w(px(1.0)).h(px(196.0)).bg(border_c).mx(px(4.0)));

        for (idx, band) in model.eq_bands.iter().take(10).enumerate() {
            let freq_lbl = if band.frequency >= 1000.0 {
                format!("{}k", (band.frequency / 1000.0).round() as u32)
            } else {
                format!("{}", band.frequency.round() as u32)
            };
            let b_clone = band.clone();
            let on_upd = self.actions.on_update_eq_band.clone();
            let cb_opt: Option<Rc<dyn Fn(f64, &mut Window, &mut App)>> = on_upd.map(|cb| {
                Rc::new(move |next_g: f64, w: &mut Window, a: &mut App| {
                    let mut next = b_clone.clone();
                    next.gain = next_g;
                    cb(idx, next, w, a);
                }) as Rc<dyn Fn(f64, &mut Window, &mut App)>
            });
            row = row.child(render_vertical_fader(
                format!("{}-fader-{idx}", self.id),
                band.gain,
                freq_lbl,
                false,
                cb_opt,
            ));
        }

        row
    }

    fn render_eq_curve_canvas(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let curve = compute_composite_response(
            &model.eq_bands,
            model.eq_preamp_db,
            model.eq_mode,
            model.eq_sample_rate_hz,
            EQ_DEFAULT_POINT_COUNT,
        );
        let bands = model.eq_bands.clone();
        let mode = model.eq_mode;
        let grid_color = pal.card_border;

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
                                      pos: Point<Pixels>,
                                      _idx: usize,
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
            next
        };

        let circle_pts = |cx_f: f32, cy_f: f32, r: f32| -> Vec<Point<Pixels>> {
            (0..24)
                .map(|i| {
                    let a = (i as f32 / 24.0) * std::f32::consts::TAU;
                    point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()))
                })
                .collect()
        };

        let plot_canvas = div()
            .relative()
            .flex_1()
            .h(px(210.0))
            .border_1()
            .border_color(border_c)
            .child(
                canvas(
                    move |bounds, _, _| bounds,
                    move |bounds, _, win, _| {
                        *b_slot.lock() = bounds;
                        let width = f32::from(bounds.size.width).max(1.0);
                        let height = f32::from(bounds.size.height).max(1.0);

                        for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
                            let y = bounds.origin.y
                                + px(height
                                    * (1.0
                                        - gain_to_unit_ratio(db, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
                                            as f32));
                            let mut pb = PathBuilder::stroke(px(if db == 0.0 { 1.2 } else { 0.8 }));
                            pb.move_to(point(bounds.origin.x, y));
                            pb.line_to(point(bounds.origin.x + px(width), y));
                            if let Ok(path) = pb.build() {
                                win.paint_path(
                                    path,
                                    if db == 0.0 {
                                        grid_color.opacity(1.2)
                                    } else {
                                        grid_color.opacity(0.45)
                                    },
                                );
                            }
                        }

                        for freq in [
                            50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 16000.0,
                        ] {
                            let x = bounds.origin.x + px(width * freq_to_log_ratio(freq) as f32);
                            let mut pb = PathBuilder::stroke(px(0.8));
                            pb.move_to(point(x, bounds.origin.y));
                            pb.line_to(point(x, bounds.origin.y + px(height)));
                            if let Ok(path) = pb.build() {
                                win.paint_path(path, grid_color.opacity(0.45));
                            }
                        }

                        let mut curve_pb = PathBuilder::stroke(px(2.0));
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
                            win.paint_path(path, hsla_from_rgb_u8(56, 189, 248, 0.96));
                        }

                        // Circular white-ringed blue handles matching `11_equalizer.png`
                        for band in &bands {
                            let cx_f = f32::from(bounds.origin.x)
                                + width * freq_to_log_ratio(band.frequency) as f32;
                            let cy_f = f32::from(bounds.origin.y)
                                + height
                                    * (1.0
                                        - gain_to_unit_ratio(
                                            band.gain,
                                            EQ_GAIN_MIN_DB,
                                            EQ_GAIN_MAX_DB,
                                        ) as f32);
                            let outer = circle_pts(cx_f, cy_f, 6.0);
                            let mut pb_out = PathBuilder::fill();
                            pb_out.add_polygon(&outer, true);
                            if let Ok(path) = pb_out.build() {
                                win.paint_path(path, hsla_from_rgb_u8(37, 99, 235, 1.0));
                            }
                            let inner = circle_pts(cx_f, cy_f, 2.8);
                            let mut pb_in = PathBuilder::fill();
                            pb_in.add_polygon(&inner, true);
                            if let Ok(path) = pb_in.build() {
                                win.paint_path(path, hsla_from_rgb_u8(255, 255, 255, 1.0));
                            }
                        }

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

        let y_axis = div()
            .w(px(30.0))
            .h(px(210.0))
            .pr(px(6.0))
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .text_size(px(10.0))
            .text_color(muted)
            .child("+18")
            .child("+12")
            .child("+6")
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child("0"),
            )
            .child("-6")
            .child("-12")
            .child("-18");

        let x_ticks: &[(f64, &str)] = &[
            (20.0, "20"),
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (5000.0, "5k"),
            (10000.0, "10k"),
            (20000.0, "20k"),
        ];
        let mut x_axis = div()
            .relative()
            .ml(px(30.0))
            .h(px(16.0))
            .text_size(px(10.0))
            .text_color(muted);
        for &(freq, label) in x_ticks {
            let ratio = freq_to_log_ratio(freq) as f32;
            let shift = if freq <= 21.0 {
                px(0.0)
            } else if freq >= 19_000.0 {
                px(-18.0)
            } else {
                px(-9.0)
            };
            x_axis = x_axis.child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::relative(ratio))
                    .ml(shift)
                    .child(label),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .p(px(2.0))
                            .rounded(px(7.0))
                            .bg(rgba(0xffffff08))
                            .border_1()
                            .border_color(border_c)
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(rgba(0x2563eb26))
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0x60a5fa))
                                    .child("DSP 响应"),
                            )
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("耳机频响"),
                            ),
                    )
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(rgb(0x2563eb))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .child("导入 AutoEq CSV"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .items_center()
                    .gap(px(16.0))
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().w(px(14.0)).h(px(2.0)).bg(rgb(0x2563eb)))
                            .child("总 DSP 合成"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().w(px(14.0)).h(px(2.0)).bg(rgb(0x38bdf8)))
                            .child("手动 EQ (含前级)"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(y_axis)
                    .child(plot_canvas),
            )
            .child(x_axis)
    }

    #[allow(dead_code)]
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
                ))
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

    #[allow(dead_code)]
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

    /// `总览` tab matching Electron `44_dsp_overview.png`:
    /// Direct status bar + 2-column Real-Time FFT Spectrum Analyzer + EBU R128 Loudness Meter
    /// + collapsible `常用调音` & `详细诊断` drawers.
    fn render_overview_tab(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let panel_bg = if dark { rgb(0x14161b) } else { rgb(0xffffff) };
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let grid_c = pal.card_border;

        let rate_str = model
            .output_stage
            .actual_sample_rate_hz
            .map(|r| format!("{} kHz", r / 1000))
            .unwrap_or_else(|| "— kHz".to_string());

        let spectrum_grid = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                let w = f32::from(bounds.size.width).max(1.0);
                let h = f32::from(bounds.size.height).max(1.0);
                for frac in [0.0_f32, 0.333, 0.667, 1.0] {
                    let y = bounds.origin.y + px(h * frac);
                    let mut pb = PathBuilder::stroke(px(0.8));
                    pb.move_to(point(bounds.origin.x, y));
                    pb.line_to(point(bounds.origin.x + px(w), y));
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, grid_c.opacity(0.45));
                    }
                }
                for freq in [
                    50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0,
                ] {
                    let x = bounds.origin.x + px(w * freq_to_log_ratio(freq) as f32);
                    let mut pb = PathBuilder::stroke(px(0.8));
                    pb.move_to(point(x, bounds.origin.y));
                    pb.line_to(point(x, bounds.origin.y + px(h)));
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, grid_c.opacity(0.35));
                    }
                }
            },
        )
        .size_full();

        let x_ticks: &[(f64, &str)] = &[
            (20.0, "20"),
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (5000.0, "5k"),
            (10000.0, "10k"),
            (20000.0, "20k"),
        ];
        let mut x_axis = div()
            .relative()
            .ml(px(28.0))
            .h(px(16.0))
            .text_size(px(10.0))
            .text_color(muted);
        for &(freq, label) in x_ticks {
            let ratio = freq_to_log_ratio(freq) as f32;
            let shift = if freq <= 21.0 {
                px(0.0)
            } else if freq >= 19_000.0 {
                px(-18.0)
            } else {
                px(-9.0)
            };
            x_axis = x_axis.child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::relative(ratio))
                    .ml(shift)
                    .child(label),
            );
        }

        let meter_row = |code: &'static str, lbl: &'static str| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(36.0))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child(code),
                        )
                        .child(div().text_size(px(9.5)).text_color(muted).child(lbl)),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(4.5))
                        .rounded_full()
                        .bg(rgba(0xffffff12)),
                )
                .child(
                    div()
                        .w(px(14.0))
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child("—"),
                )
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .pt(px(12.0))
            .child(
                div()
                    .w_full()
                    .rounded(px(10.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    // Top status bar (`● Direct 直通中` | `处理耗时 — ms | 输出延迟 — ms | ↻`)
                    .child(
                        div()
                            .w_full()
                            .h(px(40.0))
                            .px(px(18.0))
                            .border_b_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().size(px(6.0)).rounded_full().bg(
                                        if model.dsp_enabled && !model.direct_mode {
                                            rgb(0x22c55e)
                                        } else {
                                            muted.opacity(0.65)
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(if model.dsp_enabled && !model.direct_mode {
                                                "DSP 正在处理"
                                            } else {
                                                "Direct 直通中"
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("处理耗时  — ms")
                                    .child(div().text_color(muted.opacity(0.35)).child("|"))
                                    .child("输出延迟  — ms")
                                    .child(div().text_size(px(13.0)).child("↻")),
                            ),
                    )
                    // Main split: FFT spectrum analyzer (left) + EBU R128 loudness meter (right)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .p(px(18.0))
                                    .border_r_1()
                                    .border_color(border_c)
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .size(px(5.5))
                                                            .rounded_full()
                                                            .bg(muted.opacity(0.65)),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child("频谱"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child(format!(
                                                                "20 Hz – 20 kHz · {rate_str}"
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .child(
                                                                div()
                                                                    .w(px(24.0))
                                                                    .h(px(13.0))
                                                                    .rounded_full()
                                                                    .bg(rgb(0xffffff))
                                                                    .px(px(2.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_end()
                                                                    .child(
                                                                        div()
                                                                            .size(px(9.0))
                                                                            .rounded_full()
                                                                            .bg(rgb(0x0f172a)),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(11.0))
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(ink)
                                                                    .child("FFT"),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .flex()
                                                            .items_center()
                                                            .text_size(px(11.0))
                                                            .text_color(ink)
                                                            .child("8192 点  ⌄"),
                                                    )
                                                    .child(
                                                        div()
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .flex()
                                                            .items_center()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child("峰值保持"),
                                                    )
                                                    .child(
                                                        div()
                                                            .size(px(28.0))
                                                            .rounded(px(7.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_size(px(10.5))
                                                            .text_color(muted)
                                                            .child("||"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_stretch()
                                            .h(px(330.0))
                                            .child(
                                                div()
                                                    .w(px(28.0))
                                                    .pr(px(6.0))
                                                    .flex()
                                                    .flex_col()
                                                    .justify_between()
                                                    .items_end()
                                                    .text_size(px(10.0))
                                                    .text_color(muted)
                                                    .child("0")
                                                    .child("-30")
                                                    .child("-60")
                                                    .child("-90"),
                                            )
                                            .child(
                                                div()
                                                    .relative()
                                                    .flex_1()
                                                    .h_full()
                                                    .child(spectrum_grid)
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .inset_0()
                                                            .flex()
                                                            .flex_col()
                                                            .items_center()
                                                            .justify_center()
                                                            .gap(px(6.0))
                                                            .child(
                                                                div()
                                                                    .text_size(px(13.0))
                                                                    .text_color(muted)
                                                                    .child(
                                                                        "播放音乐，查看声音的实时轮廓",
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(11.0))
                                                                    .text_color(muted.opacity(0.72))
                                                                    .child(
                                                                        "对数频率 · 0 至 -90 dBFS",
                                                                    ),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .child(x_axis)
                                    .child(
                                        div()
                                            .pt(px(6.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child("等待音频信号")
                                            .child("峰值  —  ·  RMS  —  dBFS"),
                                    ),
                            )
                            // Right EBU R128 Loudness Panel
                            .child(
                                div()
                                    .w(px(320.0))
                                    .flex_shrink_0()
                                    .p(px(18.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(18.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .size(px(5.5))
                                                    .rounded_full()
                                                    .bg(rgb(0x22c55e)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child("响度"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child("EBU R128"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(12.0))
                                            .child(
                                                div()
                                                    .text_size(px(28.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child("—"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child("LUFS"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(muted)
                                                            .child("综合响度"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(12.0))
                                            .child(meter_row("M", "瞬时"))
                                            .child(meter_row("S", "短时"))
                                            .child(meter_row("TP", "真峰值"))
                                            .child(
                                                div()
                                                    .pl(px(46.0))
                                                    .pr(px(24.0))
                                                    .flex()
                                                    .flex_row()
                                                    .justify_between()
                                                    .text_size(px(9.5))
                                                    .text_color(muted)
                                                    .child("-60")
                                                    .child("-48")
                                                    .child("-36")
                                                    .child("-24")
                                                    .child("-12")
                                                    .child("0"),
                                            ),
                                    )
                                    .child(div().w_full().h(px(1.0)).bg(border_c))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_start()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child("响度范围"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child("0.0 LU"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .w(px(120.0))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child("削波"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child("0"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child("声道相关性"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child("0.00"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .relative()
                                                    .w_full()
                                                    .h(px(14.0))
                                                    .flex()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .h(px(3.0))
                                                            .rounded_full()
                                                            .bg(rgba(0xffffff18)),
                                                    )
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .left(gpui::relative(0.5))
                                                            .ml(px(-1.5))
                                                            .w(px(3.0))
                                                            .h(px(12.0))
                                                            .rounded_full()
                                                            .bg(rgb(0xffffff)),
                                                    ),
                                            ),
                                    ),
                            ),
                    )
                    // Collapsible `常用调音` row
                    .child(
                        div()
                            .w_full()
                            .px(px(18.0))
                            .py(px(15.0))
                            .border_t_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child("常用调音"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child("声场、音量与播放衔接 · 实时调节"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("•  DSP 已旁路")
                                    .child("⌄"),
                            ),
                    )
                    // Collapsible `详细诊断` row
                    .child(
                        div()
                            .w_full()
                            .px(px(18.0))
                            .py(px(15.0))
                            .border_t_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child("详细诊断"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child("链路检查、节点耗时与引擎数据"),
                                    ),
                            )
                            .child(div().text_size(px(12.0)).text_color(muted).child("⌄")),
                    ),
            )
    }

    /// Studio Parametric EQ layout matching Electron `45_eq_parametric.png`:
    /// top bar (`↺ ↻ [A] B A→B [图形 | 参数]`, centered `[选择预设 ⌄]`, right `[⏻ 已旁路] ⋯`),
    /// log-frequency interactive canvas with numbered colored nodes + right `BAND 01` rotary dial inspector
    /// + analyzer strip + `手动 EQ 频段` table.
    fn render_parametric_eq_tab(
        &self,
        _window: &mut Window,
        _cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let panel_bg = if dark { rgb(0x14161b) } else { rgb(0xffffff) };
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let grid_c = pal.card_border;

        let on_graphic = self.actions.on_set_eq_mode.clone();
        let on_param = self.actions.on_set_eq_mode.clone();
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_tog_eq = self.actions.on_toggle_eq.clone();
        let eq_next = !model.eq_enabled;

        let band_colors: [(u8, u8, u8); 10] = [
            (96, 165, 250),
            (56, 189, 248),
            (52, 211, 153),
            (217, 179, 108),
            (226, 149, 120),
            (216, 160, 200),
            (165, 180, 252),
            (244, 154, 154),
            (125, 195, 232),
            (116, 185, 205),
        ];

        let sel_idx = model
            .selected_band_idx
            .min(model.eq_bands.len().saturating_sub(1));
        let sel_band = model.eq_bands.get(sel_idx);
        let sel_freq = sel_band.map(|b| b.frequency).unwrap_or(31.0);
        let sel_gain = sel_band.map(|b| b.gain).unwrap_or(0.0);
        let sel_q = sel_band.map(|b| b.q).unwrap_or(1.0);
        let sel_filter = sel_band.map(|b| b.filter_type.label()).unwrap_or("峰值");

        let bands_copy = model.eq_bands.clone();
        let curve = compute_composite_response(
            &model.eq_bands,
            model.eq_preamp_db,
            model.eq_mode,
            model.eq_sample_rate_hz,
            EQ_DEFAULT_POINT_COUNT,
        );

        let circle_pts = |cx_f: f32, cy_f: f32, r: f32| -> Vec<Point<Pixels>> {
            (0..24)
                .map(|i| {
                    let a = (i as f32 / 24.0) * std::f32::consts::TAU;
                    point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()))
                })
                .collect()
        };

        let plot_canvas = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                let w = f32::from(bounds.size.width).max(1.0);
                let h = f32::from(bounds.size.height).max(1.0);

                for db in [-12.0, -8.0, -4.0, 0.0, 4.0, 8.0, 12.0] {
                    let y = bounds.origin.y
                        + px(h * (1.0 - gain_to_unit_ratio(db, -12.0, 12.0) as f32));
                    let mut pb = PathBuilder::stroke(px(if db == 0.0 { 1.1 } else { 0.7 }));
                    pb.move_to(point(bounds.origin.x, y));
                    pb.line_to(point(bounds.origin.x + px(w), y));
                    if let Ok(path) = pb.build() {
                        win.paint_path(
                            path,
                            if db == 0.0 {
                                hsla_from_rgb_u8(120, 146, 178, 0.55)
                            } else {
                                grid_c.opacity(0.35)
                            },
                        );
                    }
                }
                for freq in [
                    50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0,
                ] {
                    let x = bounds.origin.x + px(w * freq_to_log_ratio(freq) as f32);
                    let mut pb = PathBuilder::stroke(px(0.7));
                    pb.move_to(point(x, bounds.origin.y));
                    pb.line_to(point(x, bounds.origin.y + px(h)));
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, grid_c.opacity(0.35));
                    }
                }

                let mut curve_pb = PathBuilder::stroke(px(1.8));
                for (i, pt) in curve.iter().enumerate() {
                    let x = bounds.origin.x + px(w * freq_to_log_ratio(pt.frequency) as f32);
                    let y = bounds.origin.y
                        + px(h * (1.0 - gain_to_unit_ratio(pt.db, -12.0, 12.0) as f32));
                    if i == 0 {
                        curve_pb.move_to(point(x, y));
                    } else {
                        curve_pb.line_to(point(x, y));
                    }
                }
                if let Ok(path) = curve_pb.build() {
                    win.paint_path(path, hsla_from_rgb_u8(116, 148, 184, 0.78));
                }

                for (idx, band) in bands_copy.iter().enumerate() {
                    let (cr, cg, cb) = band_colors[idx % band_colors.len()];
                    let cx_f =
                        f32::from(bounds.origin.x) + w * freq_to_log_ratio(band.frequency) as f32;
                    let cy_f = f32::from(bounds.origin.y)
                        + h * (1.0 - gain_to_unit_ratio(band.gain, -12.0, 12.0) as f32);
                    if idx == sel_idx {
                        let halo = circle_pts(cx_f, cy_f, 10.5);
                        let mut hpb = PathBuilder::fill();
                        hpb.add_polygon(&halo, true);
                        if let Ok(path) = hpb.build() {
                            win.paint_path(path, hsla_from_rgb_u8(cr, cg, cb, 0.28));
                        }
                    }
                    let dot = circle_pts(cx_f, cy_f, if idx == sel_idx { 6.5 } else { 5.0 });
                    let mut dpb = PathBuilder::fill();
                    dpb.add_polygon(&dot, true);
                    if let Ok(path) = dpb.build() {
                        win.paint_path(path, hsla_from_rgb_u8(cr, cg, cb, 0.85));
                    }
                }
            },
        )
        .size_full();

        let render_knob =
            |label: &'static str, val_text: String, unit: &'static str, ratio: f32| {
                let start_ang = 135.0_f32.to_radians();
                let sweep = 270.0_f32.to_radians() * ratio.clamp(0.0, 1.0);
                let dial = canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, win, _| {
                        let cx_f = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                        let cy_f = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                        let r = 22.0_f32;
                        let mut bg_arc = PathBuilder::stroke(px(2.4));
                        for i in 0..=28 {
                            let a = start_ang + (i as f32 / 28.0) * 270.0_f32.to_radians();
                            let p = point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()));
                            if i == 0 {
                                bg_arc.move_to(p);
                            } else {
                                bg_arc.line_to(p);
                            }
                        }
                        if let Ok(path) = bg_arc.build() {
                            win.paint_path(path, hsla_from_rgb_u8(255, 255, 255, 0.16));
                        }
                        if sweep > 0.02 {
                            let mut fg_arc = PathBuilder::stroke(px(2.6));
                            for i in 0..=20 {
                                let a = start_ang + (i as f32 / 20.0) * sweep;
                                let p = point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()));
                                if i == 0 {
                                    fg_arc.move_to(p);
                                } else {
                                    fg_arc.line_to(p);
                                }
                            }
                            if let Ok(path) = fg_arc.build() {
                                win.paint_path(path, hsla_from_rgb_u8(96, 165, 250, 0.92));
                            }
                        }
                        let tip_a = start_ang + sweep;
                        let mut needle = PathBuilder::stroke(px(2.0));
                        needle.move_to(point(
                            px(cx_f + (r * 0.35) * tip_a.cos()),
                            px(cy_f + (r * 0.35) * tip_a.sin()),
                        ));
                        needle.line_to(point(
                            px(cx_f + (r * 0.85) * tip_a.cos()),
                            px(cy_f + (r * 0.85) * tip_a.sin()),
                        ));
                        if let Ok(path) = needle.build() {
                            win.paint_path(path, hsla_from_rgb_u8(248, 250, 252, 0.9));
                        }
                    },
                )
                .size(px(54.0));

                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.0))
                    .child(dial)
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(rgba(0x0b0d12cc))
                                    .border_1()
                                    .border_color(border_c)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(val_text),
                            )
                            .when(!unit.is_empty(), |this| {
                                this.child(div().text_size(px(10.0)).text_color(muted).child(unit))
                            }),
                    )
            };

        let x_ticks: &[(f64, &str)] = &[
            (20.0, "20"),
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (5000.0, "5k"),
            (10000.0, "10k"),
            (20000.0, "20k"),
        ];
        let mut x_axis = div()
            .relative()
            .h(px(16.0))
            .text_size(px(9.5))
            .text_color(muted);
        for &(freq, label) in x_ticks {
            let ratio = freq_to_log_ratio(freq) as f32;
            let shift = if freq <= 21.0 {
                px(0.0)
            } else if freq >= 19_000.0 {
                px(-18.0)
            } else {
                px(-8.0)
            };
            x_axis = x_axis.child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::relative(ratio))
                    .ml(shift)
                    .child(label),
            );
        }

        let mut band_table = div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(border_c)
                    .text_size(px(11.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child("手动 EQ 频段 · 不含 OPRA 补偿"),
            )
            .child(
                div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child(div().w(px(72.0)).child("#"))
                    .child(div().w(px(96.0)).child("启用"))
                    .child(div().w(px(230.0)).child("滤波器"))
                    .child(div().w(px(210.0)).child("频率 · Hz"))
                    .child(div().w(px(210.0)).child("增益 · dB"))
                    .child(div().flex_1().child("Q")),
            );

        for (idx, band) in model.eq_bands.iter().take(6).enumerate() {
            let is_sel = idx == sel_idx;
            let on_sel = self.actions.on_select_eq_band.clone();
            let input_chip = |val: String, w_px: f32| {
                div()
                    .w(px(w_px))
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .bg(rgba(0xffffff08))
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .items_center()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child(val)
            };
            band_table = band_table.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-peq-row-{idx}",
                        self.id
                    ))))
                    .w_full()
                    .px(px(16.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(border_c)
                    .bg(if is_sel {
                        rgba(0x2563eb14)
                    } else {
                        rgba(0x00000000)
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(idx, w, a);
                        }
                    })
                    .child(
                        div()
                            .w(px(72.0))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(format!("{:02}", idx + 1)),
                    )
                    .child(
                        div().w(px(96.0)).child(
                            div()
                                .w(px(28.0))
                                .h(px(16.0))
                                .rounded_full()
                                .px(px(2.0))
                                .bg(if band.enabled {
                                    rgb(0xffffff)
                                } else {
                                    rgba(0xffffff20)
                                })
                                .flex()
                                .items_center()
                                .when(band.enabled, |this| this.justify_end())
                                .child(div().size(px(12.0)).rounded_full().bg(rgb(0x0f172a))),
                        ),
                    )
                    .child(
                        div().w(px(230.0)).child(
                            div()
                                .w(px(100.0))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(6.0))
                                .bg(rgba(0xffffff08))
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .text_size(px(11.5))
                                .text_color(ink)
                                .child(band.filter_type.label())
                                .child(div().text_size(px(10.0)).text_color(muted).child("⌄")),
                        ),
                    )
                    .child(div().w(px(210.0)).child(input_chip(
                        format!("{}", band.frequency.round() as i64),
                        86.0,
                    )))
                    .child(
                        div()
                            .w(px(210.0))
                            .child(input_chip(format!("{}", band.gain.round() as i64), 86.0)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(input_chip(format!("{:.0}", band.q), 86.0))
                            .child(div().text_size(px(12.0)).text_color(muted).child("×")),
                    ),
            );
        }

        div().flex().flex_col().w_full().px(px(28.0)).child(
            div()
                .w_full()
                .rounded(px(10.0))
                .bg(panel_bg)
                .border_1()
                .border_color(border_c)
                .overflow_hidden()
                .flex()
                .flex_col()
                // Parametric top toolbar (`↺ ↻ [A] B A→B [图形 | 参数]` | `[选择预设 ⌄]` | `[⏻ 已旁路] ⋯`)
                .child(
                    div()
                        .w_full()
                        .px(px(16.0))
                        .py(px(10.0))
                        .border_b_1()
                        .border_color(border_c)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-undo",
                                            self.id
                                        ))))
                                        .text_size(px(13.0))
                                        .text_color(muted)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_undo {
                                                cb(w, a);
                                            }
                                        })
                                        .child("↺"),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-redo",
                                            self.id
                                        ))))
                                        .text_size(px(13.0))
                                        .text_color(muted)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_redo {
                                                cb(w, a);
                                            }
                                        })
                                        .child("↻"),
                                )
                                .child(
                                    div()
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(rgba(0x2563eb26))
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0x60a5fa))
                                        .child("A"),
                                )
                                .child(div().text_size(px(11.0)).text_color(muted).child("B"))
                                .child(div().text_size(px(11.0)).text_color(muted).child("A → B"))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .p(px(2.0))
                                        .rounded(px(7.0))
                                        .bg(subtle_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-to-gr",
                                                    self.id
                                                ))))
                                                .px(px(10.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .text_size(px(11.5))
                                                .text_color(muted)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_graphic {
                                                        cb(EqMode::Graphic, w, a);
                                                    }
                                                })
                                                .child("图形"),
                                        )
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-stay",
                                                    self.id
                                                ))))
                                                .px(px(10.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(rgba(0xffffff16))
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_param {
                                                        cb(EqMode::Parametric, w, a);
                                                    }
                                                })
                                                .child("参数"),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .px(px(14.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(rgba(0x1f2b3c99))
                                .border_1()
                                .border_color(rgba(0x3b82f630))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child("选择预设  ⌄"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-bypass",
                                            self.id
                                        ))))
                                        .text_size(px(11.5))
                                        .text_color(if model.eq_enabled { ink } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_tog_eq {
                                                cb(eq_next, w, a);
                                            }
                                        })
                                        .child(if model.eq_enabled {
                                            "⏻  已开启"
                                        } else {
                                            "⏻  已旁路"
                                        }),
                                )
                                .child(div().text_size(px(12.0)).text_color(muted).child("⋯")),
                        ),
                )
                // Main split: Left interactive canvas + Right BAND 01 knob inspector
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .border_b_1()
                        .border_color(border_c)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .p(px(16.0))
                                .border_r_1()
                                .border_color(border_c)
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(muted)
                                                        .child(format!(
                                                            "{} / 32 频段",
                                                            model.eq_bands.len()
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(px(5.0))
                                                        .bg(subtle_bg)
                                                        .text_size(px(10.5))
                                                        .text_color(muted)
                                                        .child("EQ 已旁路"),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(px(5.0))
                                                        .bg(subtle_bg)
                                                        .text_size(px(10.5))
                                                        .text_color(muted)
                                                        .child("复制"),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(px(5.0))
                                                        .bg(subtle_bg)
                                                        .text_size(px(10.5))
                                                        .text_color(muted)
                                                        .child("粘贴"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(px(6.0))
                                                .bg(subtle_bg)
                                                .border_1()
                                                .border_color(border_c)
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child("±12 dB  ⌄"),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_stretch()
                                        .h(px(240.0))
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .h_full()
                                                .border_1()
                                                .border_color(border_c)
                                                .child(plot_canvas),
                                        )
                                        .child(
                                            div()
                                                .w(px(28.0))
                                                .h_full()
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .text_size(px(9.5))
                                                .text_color(muted)
                                                .child("+12")
                                                .child("+8")
                                                .child("+4")
                                                .child("0")
                                                .child("-4")
                                                .child("-8")
                                                .child("-12"),
                                        )
                                        .child(
                                            div()
                                                .w(px(10.0))
                                                .h_full()
                                                .rounded_full()
                                                .bg(rgba(0xffffff0a)),
                                        ),
                                )
                                .child(x_axis)
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .child("拖动节点 · Ctrl/⌘ 多选 · Shift 连选 · 拖空白框选")
                                        .child("已选 1 · 双击空白添加"),
                                ),
                        )
                        // Right BAND 01 Rotary Knob Inspector
                        .child(
                            div()
                                .w(px(274.0))
                                .flex_shrink_0()
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(16.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(div().w(px(16.0)))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(0x60a5fa))
                                                .child(format!("⏻  BAND {:02}", sel_idx + 1)),
                                        )
                                        .child(ui_svg_icon(ui_svgs::TRASH, px(13.0), muted)),
                                )
                                .child(
                                    div()
                                        .w(px(110.0))
                                        .mx_auto()
                                        .h(px(32.0))
                                        .px(px(12.0))
                                        .rounded(px(7.0))
                                        .bg(subtle_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child(format!("∿  {sel_filter}"))
                                        .child(
                                            div().text_size(px(10.0)).text_color(muted).child("⌄"),
                                        ),
                                )
                                .child(
                                    div()
                                        .mx_auto()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .child("Shift 精细调节"),
                                )
                                .child(div().w_full().h(px(1.0)).bg(border_c))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_start()
                                        .gap(px(8.0))
                                        .child(render_knob(
                                            "FREQ",
                                            format!("{}", sel_freq.round() as i64),
                                            "Hz",
                                            freq_to_log_ratio(sel_freq) as f32,
                                        ))
                                        .child(render_knob(
                                            "GAIN",
                                            format!("{sel_gain:.1}"),
                                            "dB",
                                            gain_to_unit_ratio(sel_gain, -12.0, 12.0) as f32,
                                        ))
                                        .child(render_knob(
                                            "Q",
                                            format!("{sel_q:.2}"),
                                            "",
                                            ((sel_q - 0.1) / 9.9) as f32,
                                        )),
                                ),
                        ),
                )
                // Analyzer / DSP Sync strip
                .child(
                    div()
                        .w_full()
                        .px(px(16.0))
                        .py(px(10.0))
                        .border_b_1()
                        .border_color(border_c)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .text_color(rgb(0x60a5fa))
                                        .font_weight(FontWeight::BOLD)
                                        .child("∿  分析器  开"),
                                )
                                .child("冻结")
                                .child("峰值保持")
                                .child("清除峰值")
                                .child("频谱设置")
                                .child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(rgba(0xffffff12))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("DSP 响应"),
                                )
                                .child("耳机频响")
                                .child("导入 AutoEq CSV")
                                .child("○  自动补偿")
                                .child(format!("前级  {:.1}  dB", model.eq_preamp_db)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(0x4ade80))
                                .child("•  DSP 已同步"),
                        ),
                )
                .child(band_table),
        )
    }

    /// `输出` tab matching Electron `46_dsp_output.png`:
    /// Save bar + Left `场景输出设置` card (Headroom / 升频策略 / 输出采样率 / 重采样质量 / 安全限幅)
    /// + Right `设备缓冲` card (实际缓冲 / 输出延迟 / 设备采样率 / slider / 请求缓冲大小 / 应用缓冲).
    fn render_output_tab(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let panel_bg = if dark { rgb(0x14161b) } else { rgb(0xffffff) };
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        let save_bar = div()
            .w_full()
            .px(px(16.0))
            .py(px(10.0))
            .rounded(px(9.0))
            .bg(panel_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().size(px(6.0)).rounded_full().bg(rgb(0x22c55e)))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(0x86efac))
                            .child("已保存"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().text_size(px(11.5)).text_color(muted).child("场景"))
                    .child(
                        div()
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .gap(px(18.0))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child("Default · 正在播放")
                            .child(div().text_color(muted).child("⌄")),
                    )
                    .child(div().text_color(muted).child("↺  ↻"))
                    .child(
                        div()
                            .px(px(12.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child("还原"),
                    )
                    .child(div().text_color(muted).child("⋯"))
                    .child(
                        div()
                            .px(px(14.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(rgba(0xffffff10))
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child("保存更改"),
                    ),
            );

        let pill = |label: &'static str, active: bool| {
            div()
                .px(px(11.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .bg(if active {
                    rgba(0xffffff16)
                } else {
                    rgba(0x00000000)
                })
                .border_1()
                .border_color(if active {
                    rgba(0xffffff20)
                } else {
                    rgba(0x00000000)
                })
                .text_size(px(11.5))
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active { ink } else { muted })
                .child(label)
        };

        let qual_card = |title: &'static str, sub: &'static str, active: bool| {
            div()
                .px(px(12.0))
                .py(px(7.0))
                .rounded(px(7.0))
                .bg(if active {
                    rgba(0xffffff16)
                } else {
                    rgba(0x00000000)
                })
                .border_1()
                .border_color(if active {
                    rgba(0xffffff20)
                } else {
                    rgba(0x00000000)
                })
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { ink } else { muted })
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(9.5))
                        .text_color(muted.opacity(0.85))
                        .child(sub),
                )
        };

        let left_card = div()
            .flex_1()
            .min_w_0()
            .p(px(20.0))
            .rounded(px(10.0))
            .bg(panel_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("场景输出设置"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("属于场景「Default」，保存更改后应用。"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child("•  保存后生效"),
                    ),
            )
            // Headroom row
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child("Headroom 数字余量管理"),
                    )
                    .child(div().text_size(px(11.5)).text_color(muted).child(
                        "在 DSP 与重采样前预留衰减余量（推荐 -3.0 dB），消除插值过冲削波 (ISP)。",
                    ))
                    .child(
                        BohrSwitch::new(
                            format!("{}-out-headroom", self.id),
                            model.output_stage.headroom_enabled,
                        )
                        .size(BohrSwitchSize::Md)
                        .subtle_off(true),
                    ),
            )
            // 升频策略模式
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .w(px(180.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("升频策略模式"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("跟随设备，或选择固定频率、最高 PCM 与整数倍升频。"),
                            ),
                    )
                    .child(
                        div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.0))
                            .child(pill("跟随设备 / 锁定频率", true))
                            .child(pill("固定目标采样率", false))
                            .child(pill("最高 PCM 采样率", false))
                            .child(pill("最高整数倍 (2^n)", false)),
                    ),
            )
            // 输出采样率
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .w(px(180.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("输出采样率"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("默认跟随设备；固定后由 DSP 重采样到目标采样率。"),
                            ),
                    )
                    .child(
                        div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.0))
                            .child(pill("跟随设备", true))
                            .child(pill("44.1 kHz", false))
                            .child(pill("48 kHz", false))
                            .child(pill("88.2 kHz", false))
                            .child(pill("96 kHz", false))
                            .child(pill("176.4 kHz", false))
                            .child(pill("192 kHz", false)),
                    ),
            )
            // 重采样质量
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .w(px(180.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("重采样质量"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("仅在采样率改变时生效；更高质量需要更多计算资源。"),
                            ),
                    )
                    .child(
                        div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.0))
                            .child(qual_card("原生", "Native", true))
                            .child(qual_card("高品质", "High", false))
                            .child(qual_card("超高品质", "Ultra", false))
                            .child(qual_card("SoX HQ", "libsoxr · 需运行时验证", false))
                            .child(qual_card("SoX VHQ", "最高品质 · 需运行时验证", false)),
                    ),
            )
            // 安全限幅
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("安全限幅"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("将 PCM 输出限制在数字满幅范围内，防止削波。"),
                            ),
                    )
                    .child(
                        div()
                            .w(px(34.0))
                            .h(px(18.0))
                            .rounded_full()
                            .px(px(2.0))
                            .bg(rgb(0xffffff))
                            .flex()
                            .items_center()
                            .justify_end()
                            .child(div().size(px(14.0)).rounded_full().bg(rgb(0x0f172a))),
                    ),
            );

        let right_card = div()
            .w(px(350.0))
            .flex_shrink_0()
            .p(px(20.0))
            .rounded(px(10.0))
            .bg(panel_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("设备缓冲"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("在响应速度与播放稳定性之间取得平衡。"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x4ade80))
                            .child("•  设备 · 立即应用"),
                    ),
            )
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(div().text_size(px(11.0)).text_color(muted).child("实际缓冲"))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("—  未报告"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(div().text_size(px(11.0)).text_color(muted).child("输出延迟"))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("—  ms"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(div().text_size(px(11.0)).text_color(muted).child("设备采样率"))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("— kHz"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(div().w_full().h(px(3.0)).rounded_full().bg(rgba(0xffffff18)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_between()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child("64 · 更低延迟")
                            .child("32768 · 更高稳定性"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child("请求缓冲大小"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(34.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("自动 · 由驱动决定")
                                    .child(div().text_color(muted).child("⌄")),
                            )
                            .child(
                                div()
                                    .h(px(34.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("✓  应用缓冲"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child("由驱动选择缓冲时长"),
                    ),
            )
            .child(
                div()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(border_c)
                    .text_size(px(11.0))
                    .line_height(px(18.0))
                    .text_color(muted)
                    .child("ⓘ  应用缓冲会重新打开输出设备，播放可能短暂停止；驱动可能采用不同于请求的实际值。"),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .child(save_bar)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .gap(px(12.0))
                    .child(left_card)
                    .child(right_card),
            )
    }

    /// `资料库` tab matching Electron `47_dsp_library.png`:
    /// Save bar + binding banner + `校正资料 0` filter pills & empty card + `插件管理 0` VST3 scanner card.
    fn render_library_tab(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let panel_bg = if dark { rgb(0x14161b) } else { rgb(0xffffff) };
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let on_go_rack = self.actions.on_select_tab.clone();
        let on_scan_vst3 = self.actions.on_scan_vst3.clone();

        let action_btn = |label: &'static str| {
            div()
                .h(px(30.0))
                .px(px(12.0))
                .rounded(px(7.0))
                .bg(subtle_bg)
                .border_1()
                .border_color(border_c)
                .flex()
                .items_center()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(label)
        };

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w_full()
            .px(px(28.0))
            .pt(px(12.0))
            // Save bar
            .child(
                div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(10.0))
                    .rounded(px(9.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().size(px(6.0)).rounded_full().bg(rgb(0x22c55e)))
                            .child(div().text_size(px(12.0)).text_color(rgb(0x86efac)).child("已保存")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(div().text_size(px(11.5)).text_color(muted).child("场景"))
                            .child(
                                div()
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .items_center()
                                    .gap(px(18.0))
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("Default · 正在播放")
                                    .child(div().text_color(muted).child("⌄")),
                            )
                            .child(div().text_color(muted).child("↺  ↻"))
                            .child(action_btn("还原"))
                            .child(div().text_color(muted).child("⋯"))
                            .child(action_btn("保存更改")),
                    ),
            )
            // Main container
            .child(
                div()
                    .w_full()
                    .p(px(20.0))
                    .rounded(px(10.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    // Binding target banner
                    .child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(12.0))
                            .rounded(px(8.0))
                            .bg(rgba(0xffffff05))
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .size(px(6.5))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(muted),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child("绑定目标 · ReplayGain · Default"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child("ReplayGain 不使用外部资料。选择参数均衡器、卷积或已加载的 VST3 节点即可绑定。"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-lib-gorack",
                                        self.id
                                    ))))
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_go_rack {
                                            cb(AudioWorkspaceTab::DspRack, w, a);
                                        }
                                    })
                                    .child("前往效果链"),
                            ),
                    )
                    // 校正资料 section
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_baseline()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(14.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child("校正资料"),
                                            )
                                            .child(div().text_size(px(12.0)).text_color(muted).child("0")),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(action_btn("+  导入 IR"))
                                            .child(action_btn("+  导入 EQ 校正"))
                                            .child(action_btn("+  导入 VST3 文件  ⌄")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(14.0))
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(
                                                div()
                                                    .px(px(11.0))
                                                    .py(px(5.0))
                                                    .rounded(px(7.0))
                                                    .bg(rgb(0xf8fafc))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(0x0f172a))
                                                    .child("全部  0"),
                                            )
                                            .child("脉冲响应  0")
                                            .child("EQ 校正  0")
                                            .child("VST3 预设  0")
                                            .child("VST3 状态  0"),
                                    )
                                    .child(
                                        div()
                                            .w(px(230.0))
                                            .h(px(32.0))
                                            .px(px(12.0))
                                            .rounded(px(7.0))
                                            .bg(subtle_bg)
                                            .border_1()
                                            .border_color(border_c)
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::LibrarySearch)
                                                    .size(px(13.0))
                                                    .color(muted),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(muted)
                                                    .child("搜索资料"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(200.0))
                                    .rounded(px(10.0))
                                    .bg(rgba(0xffffff03))
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(8.0))
                                    .child(ui_svg_icon(ui_svgs::INBOX, px(24.0), muted))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child("资料库还是空的"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child("导入房间 / 耳机的脉冲响应 (IR) 或 REW、Equalizer APO、AutoEq 校正文件。"),
                                    ),
                            ),
                    )
                    .child(div().w_full().h(px(1.0)).bg(border_c))
                    // 插件管理 VST3 section
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_baseline()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(14.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child("插件管理"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(muted)
                                                    .child(model.vst3_catalog.len().to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(12.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .w(px(32.0))
                                                            .h(px(18.0))
                                                            .rounded_full()
                                                            .px(px(2.0))
                                                            .bg(rgb(0xffffff))
                                                            .flex()
                                                            .items_center()
                                                            .justify_end()
                                                            .child(
                                                                div()
                                                                    .size(px(14.0))
                                                                    .rounded_full()
                                                                    .bg(rgb(0x0f172a)),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(muted)
                                                            .child("启用 VST3"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(ElementId::Name(SharedString::from(
                                                        format!("{}-lib-scan-vst3", self.id),
                                                    )))
                                                    .h(px(30.0))
                                                    .px(px(12.0))
                                                    .rounded(px(7.0))
                                                    .bg(subtle_bg)
                                                    .border_1()
                                                    .border_color(border_c)
                                                    .flex()
                                                    .items_center()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, w, a| {
                                                            if let Some(cb) = &on_scan_vst3 {
                                                                cb(w, a);
                                                            }
                                                        },
                                                    )
                                                    .child("↻  扫描插件"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .p(px(14.0))
                                    .rounded(px(8.0))
                                    .bg(rgba(0xffffff03))
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child("扫描目录"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child("插件仅在这些目录中查找"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .h(px(30.0))
                                                    .px(px(10.0))
                                                    .rounded(px(7.0))
                                                    .bg(subtle_bg)
                                                    .border_1()
                                                    .border_color(border_c)
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        ThemeIcon::new(ThemeIconSlot::LibraryFolder)
                                                            .size(px(13.0))
                                                            .color(muted),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(ink)
                                                            .child(
                                                                r"C:\Program Files\Common Files\VST3",
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(muted)
                                                            .child("×"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .h(px(30.0))
                                                    .px(px(12.0))
                                                    .rounded(px(7.0))
                                                    .bg(subtle_bg)
                                                    .border_1()
                                                    .border_color(border_c)
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(ink)
                                                    .child(ui_svg_icon(
                                                        ui_svgs::FOLDER_PLUS,
                                                        px(13.0),
                                                        muted,
                                                    ))
                                                    .child("添加目录"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .py(px(28.0))
                                    .rounded(px(8.0))
                                    .bg(rgba(0xffffff03))
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .child(ui_svg_icon(ui_svgs::CUBE_3D, px(22.0), muted))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child("尚未扫描结果"),
                                    ),
                            ),
                    ),
            )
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
        let body = match self.model.active_tab {
            AudioWorkspaceTab::Overview => self.render_overview_tab(&pal),
            AudioWorkspaceTab::Equalizer => self.render_equalizer_tab(window, cx, &pal),
            AudioWorkspaceTab::DspRack => self.render_dsp_rack(window, cx, &pal),
            AudioWorkspaceTab::Output => self.render_output_tab(&pal),
            AudioWorkspaceTab::Library => self.render_library_tab(&pal),
        };

        let mut root = div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pb(px(28.0))
            .size_full()
            .overflow_y_scroll()
            .bg(if pal.is_dark {
                hsla_from_rgb_u8(16, 18, 22, 1.0)
            } else {
                pal.bg
            });
        *root.style() = self.style;
        root.child(header).child(body)
    }
}
