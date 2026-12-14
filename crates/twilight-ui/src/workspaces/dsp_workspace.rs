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
        self.localized_label(crate::UiLocale::ZhCn)
    }

    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::EqAndCorrection => crate::l(locale, "均衡与校正", "EQ & Correction"),
            Self::Dynamics => crate::l(locale, "动态处理", "Dynamics"),
            Self::FieldAndRouting => crate::l(locale, "声场与路由", "Field & Routing"),
            Self::PluginsAndMeter => crate::l(locale, "插件与监测", "Plugins & Meter"),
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

    pub fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Equalizer => crate::l(locale, "参数均衡器", "Parametric EQ"),
            Self::Convolver => crate::l(locale, "卷积", "Convolver"),
            Self::ChannelMatrix => crate::l(locale, "声道矩阵", "Channel Matrix"),
            Self::BassManagement => crate::l(locale, "低频管理", "Bass Management"),
            _ => self.catalog_entry().label,
        }
    }

    pub fn description(self) -> &'static str {
        self.catalog_entry().description
    }

    pub fn localized_description(self, locale: crate::UiLocale) -> &'static str {
        if !locale.is_en() {
            return self.catalog_entry().description;
        }
        match self {
            Self::ReplayGain => "Loudness normalization · Level volume across tracks",
            Self::Equalizer => "Parametric EQ · Fine-tune frequency and tone",
            Self::DynamicEqualizer => "Dynamic EQ · Shape bands by signal level",
            Self::Convolver => "Convolution · Load headphone or room impulse responses",
            Self::Crossfeed => "Crossfeed · Natural speaker-like headphone imaging",
            Self::ChannelMatrix => "Channel Matrix · Custom input and output routing",
            Self::ChannelStrip => "Channel Strip · Per-channel gain, delay, and polarity",
            Self::BassManagement => "Bass Management · Crossover and LFE routing",
            Self::Gate => "Noise Gate · Attenuate audio below threshold",
            Self::Compressor => "Compressor · Control dynamics and loudness peaks",
            Self::MultibandCompressor => "Multiband Compressor · Band-by-band dynamics control",
            Self::StereoField => "Stereo Field · Width, balance, and M/S gain",
            Self::LoudnessContour => "Loudness Contour · Compensate low-volume listening",
            Self::TruePeakLimiter => "True-Peak Limiter · Prevent peaks and clipping",
            Self::NativePlugin => "Native Extension · Load native DSP processors",
            Self::Vst3Plugin => "Effect Plugin · Load scanned VST3 plugins",
            Self::Meter => "Loudness Meter · Measure EBU R128 and true peak",
        }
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
        self.localized_label(crate::UiLocale::ZhCn)
    }

    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Peak => crate::l(locale, "峰值", "Peak"),
            Self::LowShelf => crate::l(locale, "低频搁架", "Low Shelf"),
            Self::HighShelf => crate::l(locale, "高频搁架", "High Shelf"),
            Self::BandPass => crate::l(locale, "带通", "Band Pass"),
            Self::LowPass => crate::l(locale, "低通", "Low Pass"),
            Self::HighPass => crate::l(locale, "高通", "High Pass"),
            Self::AllPass => crate::l(locale, "全通", "All Pass"),
            Self::Notch => crate::l(locale, "陷波", "Notch"),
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_mask: Option<u32>,
    pub frequency: f64,
    pub gain: f64,
    pub q: f64,
    pub filter_type: EqFilterType,
    pub enabled: bool,
}

impl EqBandModel {
    pub fn peak(frequency: f64, gain: f64, q: f64) -> Self {
        Self {
            channel_mask: Some(u32::MAX),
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
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqResponsePoint {
    pub frequency: f64,
    pub db: f64,
}

/// Source column selected when parsing an AutoEq headphone frequency-response CSV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoEqSourceColumn {
    #[default]
    Smoothed,
    Raw,
}

impl AutoEqSourceColumn {
    #[must_use]
    pub const fn label(self) -> &'static str {
        self.localized_label(crate::UiLocale::ZhCn)
    }

    #[must_use]
    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Smoothed => crate::l(locale, "平滑", "Smoothed"),
            Self::Raw => crate::l(locale, "原始", "Raw"),
        }
    }
}

/// Imported AutoEq headphone measurement + target curves projected to the EQ view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedFrequencyResponseView {
    pub source_name: String,
    pub source_column: AutoEqSourceColumn,
    pub source_curve: Vec<EqResponsePoint>,
    pub target_curve: Vec<EqResponsePoint>,
}

/// Sampled acoustic comparison curves (`M(f)`, `T(f)`, `H(f)` without preamp, `R(f) = M(f) + H(f)`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrequencyResponseComparison {
    pub source: Vec<EqResponsePoint>,
    pub target: Vec<EqResponsePoint>,
    pub combined_filter: Vec<EqResponsePoint>,
    pub corrected: Vec<EqResponsePoint>,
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

/// Samples a monotonically ascending frequency-response curve at `frequency` Hz using
/// log10-frequency linear interpolation. Returns `None` outside `[first, last]`.
#[must_use]
pub fn sample_frequency_curve_at(curve: &[EqResponsePoint], frequency: f64) -> Option<f64> {
    if curve.is_empty() || !frequency.is_finite() || frequency <= 0.0 {
        return None;
    }
    if frequency < curve[0].frequency || frequency > curve[curve.len() - 1].frequency {
        return None;
    }

    let mut low = 0usize;
    let mut high = curve.len() - 1;
    while low <= high {
        let mid = (low + high) / 2;
        let pt = curve[mid];
        if pt.frequency == frequency {
            return Some(pt.db);
        }
        if pt.frequency < frequency {
            low = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            high = mid - 1;
        }
    }

    if low == 0 || low >= curve.len() {
        return None;
    }
    let left = curve[low - 1];
    let right = curve[low];
    if left.frequency <= 0.0 || right.frequency <= left.frequency {
        return None;
    }
    let ratio = (frequency.log10() - left.frequency.log10())
        / (right.frequency.log10() - left.frequency.log10());
    Some(left.db + ratio * (right.db - left.db))
}

/// Computes acoustic comparison curves over `frequencies` where source, target, and filter are all in range.
/// Caller should pass `filter_response` computed with `preamp_db = 0.0` (digital preamp excluded).
#[must_use]
pub fn compute_frequency_response_comparison(
    imported: &ImportedFrequencyResponseView,
    filter_response: &[EqResponsePoint],
    frequencies: &[f64],
) -> FrequencyResponseComparison {
    let mut out = FrequencyResponseComparison::default();
    for &frequency in frequencies {
        let Some(source_db) = sample_frequency_curve_at(&imported.source_curve, frequency) else {
            continue;
        };
        let Some(target_db) = sample_frequency_curve_at(&imported.target_curve, frequency) else {
            continue;
        };
        let Some(filter_db) = sample_frequency_curve_at(filter_response, frequency) else {
            continue;
        };
        out.source.push(EqResponsePoint {
            frequency,
            db: source_db,
        });
        out.target.push(EqResponsePoint {
            frequency,
            db: target_db,
        });
        out.combined_filter.push(EqResponsePoint {
            frequency,
            db: filter_db,
        });
        out.corrected.push(EqResponsePoint {
            frequency,
            db: source_db + filter_db,
        });
    }
    out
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
    pub opra_open:bool,pub opra_search_open:bool,pub opra_status:String,pub opra_active_name:String,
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
            opra_profiles: Vec::new(),opra_open:false,opra_search_open:false,opra_status:String::new(),opra_active_name:String::new(),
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

#[derive(Debug, Clone, PartialEq)]
pub enum DspSceneOp {
    Create,
    Duplicate(String),
    Delete(String),
    ToggleEnabled(String, bool),
    Pin(Option<String>),
    SetRules(String, DspSceneRuleSummary),
    SetPriority(String, i32),
    SetInspectorTab(DspRackInspectorTab),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DspLibraryOp {
    ImportIr,
    ImportCorrection,
    ImportVst3Asset(String),
    RemoveAsset(String),
    BindAsset(String, String),
    SetFilter(String),
    SetQuery(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DspVst3Op {
    ToggleEnabled(bool),
    AddRoot,
    RemoveRoot(String),
    Unquarantine(String),
    SetPluginEnabled(String, bool),
    AssignStateAsset(String, Option<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspTedspOp {
    Export,
    Import,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DspAuditionOp {
    SetStartSeconds(f64),
    SetDurationSeconds(f64),
    MeasureAndMatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspOverviewOp {
    ToggleFft(bool),
    SetFftSize(usize),
    TogglePeakHold(bool),
    TogglePause(bool),
    ToggleQuickTuning,
    ToggleDiagnostics,
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqResponseView {
    #[default]
    Dsp,
    Headphone,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DspEqOp {
    ToggleAutoPreamp(bool),
    SavePreset(String),
    RenamePreset(String,String),
    DeletePreset(String),
    UpdatePreset(String,String),
    RestoreBuiltinPresets,
    ToggleOpra, ToggleOpraSearch, RefreshOpra, DisableOpra,
    ImportAutoEqCsv,
    ClearAutoEqCsv,
    SetResponseView(EqResponseView),
    ApplySnapshot(f64, Vec<EqBandModel>),
    EditBands(Vec<(usize, EqBandModel)>),
    AddBandAt(f64, f64),
    RemoveBands(Vec<usize>),
    AddBand,
    RemoveBand(usize),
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
    pub on_open_vst3_editor: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_close_vst3_editor: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_update_output_stage: Option<Rc<dyn Fn(DspOutputStageModel, &mut Window, &mut App)>>,
    pub on_toggle_eq: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_set_eq_mode: Option<Rc<dyn Fn(EqMode, &mut Window, &mut App)>>,
    pub on_set_eq_band_count: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_set_eq_preamp: Option<Rc<dyn Fn(f64, &mut Window, &mut App)>>,
    pub on_select_eq_band: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_update_eq_band: Option<Rc<dyn Fn(usize, EqBandModel, &mut Window, &mut App)>>,
    pub on_apply_eq_preset: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_eq_op: Option<Rc<dyn Fn(DspEqOp, &mut Window, &mut App)>>,
    pub on_search_opra: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_apply_opra: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_toggle_audition: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_switch_audition_branch: Option<Rc<dyn Fn(AuditionBranchView, &mut Window, &mut App)>>,
    pub on_toggle_dropdown: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App)>>,
    pub on_undo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_redo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_number_param: Option<Rc<dyn Fn(String, String, f64, &mut Window, &mut App)>>,
    pub on_revert: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_apply: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_node_param: Option<Rc<dyn Fn(String, String, serde_json::Value, &mut Window, &mut App)>>,
    pub on_reset_node_params: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_scene_op: Option<Rc<dyn Fn(DspSceneOp, &mut Window, &mut App)>>,
    pub on_library_op: Option<Rc<dyn Fn(DspLibraryOp, &mut Window, &mut App)>>,
    pub on_vst3_op: Option<Rc<dyn Fn(DspVst3Op, &mut Window, &mut App)>>,
    pub on_tedsp_op: Option<Rc<dyn Fn(DspTedspOp, &mut Window, &mut App)>>,
    pub on_audition_op: Option<Rc<dyn Fn(DspAuditionOp, &mut Window, &mut App)>>,
    pub on_overview_op: Option<Rc<dyn Fn(DspOverviewOp, &mut Window, &mut App)>>,
    pub on_set_buffer_draft: Option<Rc<dyn Fn(u32, &mut Window, &mut App)>>,
    pub on_apply_buffer: Option<Rc<dyn Fn(u32, &mut Window, &mut App)>>,
    pub on_open_detached: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_focus_detached: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_dock_detached: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

#[derive(Clone)]
struct EqUiLocalState {

    display_range_db: f64,
    clipboard: Option<(f64, Vec<EqBandModel>)>,
    seen_created_id:String,
    editing_preset_key: String,
    editing_preset_name: String,
    saving_preset: bool,
    preset_draft_name: String,
    show_measured_source: bool,
    show_target_response: bool,
    show_individual_filters: bool,
    show_combined_filter: bool,
    show_corrected_response: bool,
    preview_band: Option<(usize, EqBandModel)>,
}

impl Default for EqUiLocalState {
    fn default() -> Self {
        Self {

            display_range_db: 12.0,
            clipboard: None,
            seen_created_id:String::new(),editing_preset_key:String::new(),editing_preset_name:String::new(),
            saving_preset: false,
            preset_draft_name: String::new(),
            show_measured_source: true,
            show_target_response: true,
            show_individual_filters: true,
            show_combined_filter: true,
            show_corrected_response: true,
            preview_band: None,
        }
    }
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
    detached_host: bool,
    embedded_console: bool,
    style: StyleRefinement,
}

#[path="eq_preset_menu.rs"]
mod eq_preset_menu;
#[path="opra_panel.rs"] mod opra_panel;
#[path="eq_parameter_knob.rs"] mod eq_parameter_knob;
#[path="eq_parameter_edit.rs"] mod eq_parameter_edit;
#[path="eq_spectrum.rs"] mod eq_spectrum;
#[path="dsp_nova/mod.rs"] mod dsp_nova;
#[path="console_eq.rs"] mod console_eq;
#[path="console_rack.rs"] mod console_rack;

impl AudioWorkspaceView {
    pub fn new(id: impl Into<ElementId>, model: DspWorkspaceModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: DspWorkspaceActions::default(),
            detached_host: false,
            embedded_console: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: DspWorkspaceActions) -> Self {
        self.actions = actions;
        self
    }

    pub fn detached_host(mut self, detached: bool) -> Self {
        self.detached_host = detached;
        self
    }

    pub fn embedded_console(mut self, embedded: bool) -> Self {
        self.embedded_console = embedded;
        self
    }

    /// Returns `(is_detached_placeholder, header_detach_label)` for layout & unit verification.
    pub fn detached_view_layout(model: &DspWorkspaceModel, detached_host: bool) -> (bool, &'static str) {
        Self::detached_view_layout_for(model, detached_host, crate::UiLocale::ZhCn)
    }

    pub fn detached_view_layout_for(
        model: &DspWorkspaceModel,
        detached_host: bool,
        locale: crate::UiLocale,
    ) -> (bool, &'static str) {
        let placeholder = !detached_host && model.detached_window_open;
        let button_label = if detached_host {
            crate::l(locale, "❐  收回", "❐  Dock")
        } else {
            crate::l(locale, "❐  弹出窗口", "❐  Pop out")
        };
        (placeholder, button_label)
    }

    fn render_header(&self, pal: &WorkspacePalette, locale: crate::UiLocale) -> gpui::Div {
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
            let audit = id.clone();
            let mut el = div()
                .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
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

        let sample = |rate: u32| format!("{} kHz", rate as f64 / 1000.);
        let rate_khz = model
            .output_stage
            .actual_sample_rate_hz
            .filter(|hz| *hz > 0)
            .map(sample)
            .unwrap_or_else(|| "—".into());
        let src_khz = model
            .output_stage
            .source_sample_rate_hz
            .filter(|hz| *hz > 0)
            .map(sample)
            .unwrap_or_else(|| crate::l(locale, "无输入", "No input").into());
        let mode_text = if model.dirty {
            crate::l(locale, "有未保存更改", "Unsaved changes")
        } else if model.ack_revision.is_none() {
            crate::l(locale, "等待音频引擎", "Waiting for audio engine")
        } else if model.direct_mode || !model.dsp_enabled {
            crate::l(locale, "Direct 直通", "Direct")
        } else {
            crate::l(locale, "DSP 已激活", "DSP Active")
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
                                crate::l(locale, "总览", "Overview"),
                                tab == AudioWorkspaceTab::Overview,
                                false,
                                on_ov_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-eq", self.id),
                                crate::l(locale, "均衡器", "Equalizer"),
                                tab == AudioWorkspaceTab::Equalizer,
                                true,
                                on_eq_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-rack", self.id),
                                crate::l(locale, "效果链", "DSP Rack"),
                                tab == AudioWorkspaceTab::DspRack,
                                false,
                                on_rack_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-out", self.id),
                                crate::l(locale, "输出", "Output"),
                                tab == AudioWorkspaceTab::Output,
                                false,
                                on_out_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-lib", self.id),
                                crate::l(locale, "资料库", "Library"),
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
                            .child({
                                let open_sig = model.open_dropdown.as_deref() == Some("signal-path");
                                let on_sig = self.actions.on_toggle_dropdown.clone();
                                let sig_id = format!("{}-sigpath-btn", self.id);
                                let sig_audit = sig_id.clone();
                                div()
                                    .on_children_prepainted(move |b, _, cx| {
                                        crate::audit::record(sig_audit.clone(), b, cx);
                                    })
                                    .id(ElementId::Name(SharedString::from(sig_id)))
                                    .px(px(11.0))
                                    .h(px(28.0))
                                    .rounded(px(7.0))
                                    .bg(if open_sig { rgba(0x3b82f624) } else { pill_bg })
                                    .border_1()
                                    .border_color(if open_sig { rgb(0x3b82f6) } else { border_c })
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(if open_sig { ink } else { muted })
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_sig {
                                            cb((!open_sig).then(|| "signal-path".into()), w, a);
                                        }
                                    })
                                    .child(crate::l(locale, "☍  信号路径", "☍  Signal Path"))
                            })
                            .child({
                                let (_, det_label) =
                                    Self::detached_view_layout_for(model, self.detached_host, locale);
                                let on_pop = if self.detached_host {
                                    self.actions
                                        .on_dock_detached
                                        .clone()
                                        .or_else(|| self.actions.on_open_detached.clone())
                                } else {
                                    self.actions.on_open_detached.clone()
                                };
                                let det_id = format!("{}-detach-btn", self.id);
                                let det_audit = det_id.clone();
                                let pop_audit = format!("{}-popout-btn", self.id);
                                div()
                                    .on_children_prepainted(move |b, _, cx| {
                                        crate::audit::record(det_audit.clone(), b.clone(), cx);
                                        crate::audit::record(pop_audit.clone(), b, cx);
                                    })
                                    .id(ElementId::Name(SharedString::from(det_id)))
                                    .px(px(11.0))
                                    .h(px(28.0))
                                    .rounded(px(7.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_pop {
                                            cb(w, a);
                                        }
                                    })
                                    .child(det_label)
                            }),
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
                            .child(src_khz.clone())
                            .child(div().text_color(muted.opacity(0.45)).child("›"))
                            .child(mode_text)
                            .child(div().text_color(muted.opacity(0.45)).child("›"))
                            .child(if locale.is_en() {
                                format!("Output  {rate_khz}")
                            } else {
                                format!("输出  {rate_khz}")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted.opacity(0.75))
                            .child(
                                model
                                    .ack_revision
                                    .map(|rev| format!("ACK  {rev}"))
                                    .unwrap_or_default(),
                            ),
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
                                .child(
                                    (if !model.status_message.is_empty() {
                                        model.status_message.as_str()
                                    } else if model.dirty {
                                        crate::l(
                                            locale,
                                            "草稿尚未应用，请在机架中保存或还原。",
                                            "Draft changes not yet applied. Save or revert in the rack.",
                                        )
                                    } else if model.direct_mode || !model.dsp_enabled {
                                        crate::l(
                                            locale,
                                            "ⓘ  Direct 正在旁路音效，退出直通后才能听到调整。",
                                            "ⓘ  Direct mode is bypassing effects; disable Direct to hear adjustments.",
                                        )
                                    } else {
                                        crate::l(locale, "ⓘ  DSP 已启用。", "ⓘ  DSP enabled.")
                                    })
                                    .to_owned(),
                                ),
                        ),
                    )
                },
            )
            .when(model.open_dropdown.as_deref() == Some("signal-path"), |this| {
                let active_nodes = model
                    .nodes
                    .iter()
                    .filter(|n| n.enabled && !model.direct_mode && model.dsp_enabled)
                    .map(|n| n.kind.localized_label(locale))
                    .collect::<Vec<_>>()
                    .join(" → ");
                let stages = if active_nodes.is_empty() {
                    crate::l(
                        locale,
                        "Direct 直通（无活跃 DSP 节点）",
                        "Direct (no active DSP nodes)",
                    )
                    .to_string()
                } else {
                    active_nodes
                };
                let headroom_txt = if model.output_stage.headroom_enabled {
                    if locale.is_en() {
                        format!("Headroom {:.1} dB", model.output_stage.headroom_gain_db)
                    } else {
                        format!("余量 {:.1} dB", model.output_stage.headroom_gain_db)
                    }
                } else {
                    crate::l(locale, "余量关闭", "Headroom off").into()
                };
                this.child(
                    div().w_full().px(px(28.0)).pt(px(8.0)).child(
                        div()
                            .w_full()
                            .px(px(14.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "实时信号路径", "Live Signal Path")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!(
                                            "Source ({src_khz}) → {stages} → OutputStage ({}, {}, {}) → Output ({rate_khz})",
                                            model.output_stage.target_rate_mode.localized_label(locale),
                                            model.output_stage.resampler_quality.localized_label(locale),
                                            headroom_txt,
                                        )
                                    } else {
                                        format!(
                                            "源 ({src_khz}) → {stages} → OutputStage ({}, {}, {}) → 输出 ({rate_khz})",
                                            model.output_stage.target_rate_mode.label(),
                                            model.output_stage.resampler_quality.label(),
                                            headroom_txt,
                                        )
                                    }),
                            ),
                    ),
                )
            })
    }

    fn render_dsp_rack(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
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
                            .child(if !model.status_message.is_empty() {
                                model.status_message.clone()
                            } else if model.dirty {
                                crate::l(locale, "未保存更改", "Unsaved changes").into()
                            } else if model.ack_revision.is_some() {
                                crate::l(locale, "已保存", "Saved").into()
                            } else {
                                crate::l(locale, "尚未读取效果链", "Chain not loaded yet").into()
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let undo_id = format!("{}-undo-btn", self.id);
                        let undo_audit = undo_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(undo_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(undo_id)))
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
                            .child("↺")
                    })
                    .child({
                        let redo_id = format!("{}-redo-btn", self.id);
                        let redo_audit = redo_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(redo_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(redo_id)))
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
                            .child("↻")
                    })
                    .child(
                        div()
                            .on_children_prepainted(|b, _, cx| {
                                crate::audit::record("rack-revert".into(), b, cx)
                            })
                            .id("rack-revert")
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, {
                                let cb = self.actions.on_revert.clone();
                                move |_, w, cx| {
                                    if let Some(cb) = &cb {
                                        cb(w, cx)
                                    }
                                }
                            })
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
                            .child(crate::l(locale, "还原", "Revert")),
                    )
                    .child({
                        let open_ab = model.audition.active
                            || model.open_dropdown.as_deref() == Some("audition-panel");
                        let on_ab_panel = self.actions.on_toggle_dropdown.clone();
                        let ab_id = format!("{}-ab-toggle-btn", self.id);
                        let ab_audit = ab_id.clone();
                        let aud_audit = format!("{}-audition-btn", self.id);
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(ab_audit.clone(), b.clone(), cx);
                                crate::audit::record(aud_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(ab_id)))
                            .px(px(10.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(if open_ab { rgba(0x3b82f624) } else { subtle_bg })
                            .border_1()
                            .border_color(if open_ab { rgb(0x3b82f6) } else { border_c })
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(if open_ab { ink } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ab_panel {
                                    cb((!open_ab).then(|| "audition-panel".into()), w, a);
                                }
                            })
                            .child(crate::l(locale, "A/B 对比", "A/B Audition"))
                    })
                    .child({
                        let on_exp = self.actions.on_tedsp_op.clone();
                        BohrButton::new(
                            format!("{}-tedsp-export", self.id),
                            crate::l(locale, "导出 .tedsp", "Export .tedsp"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_exp {
                                    cb(DspTedspOp::Export, w, a);
                                }
                            })
                    })
                    .child({
                        let on_imp = self.actions.on_tedsp_op.clone();
                        BohrButton::new(
                            format!("{}-tedsp-import", self.id),
                            crate::l(locale, "导入 .tedsp", "Import .tedsp"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_imp {
                                    cb(DspTedspOp::Import, w, a);
                                }
                            })
                    })
                    .child({
                        let open_more = model.open_dropdown.as_deref() == Some("rack-more");
                        let on_more = self.actions.on_toggle_dropdown.clone();
                        let more_id = format!("{}-more-btn", self.id);
                        let more_audit = more_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(more_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(more_id)))
                            .px(px(8.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(if open_more { rgba(0xffffff14) } else { subtle_bg })
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_color(if open_more { ink } else { muted })
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_more {
                                    cb((!open_more).then(|| "rack-more".into()), w, a);
                                }
                            })
                            .child("⋯")
                    })
                    .child(
                        div()
                            .on_children_prepainted(|b, _, cx| {
                                crate::audit::record("rack-save".into(), b, cx)
                            })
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
                            .child(crate::l(locale, "保存更改", "Save changes")),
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
                                    .child(crate::l(locale, "场景", "Scenes")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(model.scenes.len().to_string()),
                            ),
                    )
                    .child({
                        let on_create_sc = self.actions.on_scene_op.clone();
                        let sc_add_id = format!("{}-sc-add", self.id);
                        let sc_add_audit = sc_add_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(sc_add_audit.clone(), b.clone(), cx);
                                crate::audit::record("dsp-scene-add".into(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(sc_add_id)))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .text_size(px(15.0))
                            .text_color(ink)
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_create_sc {
                                    cb(DspSceneOp::Create, w, a);
                                }
                            })
                            .child("+")
                    }),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(px(17.0))
                    .text_color(muted)
                    .child(
                        crate::l(
                            locale,
                            "引擎按优先级自动选择匹配当前设备与格式的场景，也可以固定使用其中一个。",
                            "The engine picks the highest-priority scene matching your device and format, or you can pin one.",
                        ),
                    ),
            );

        for sc in &model.scenes {
            let sid = sc.id.clone();
            let selected = sc.id == model.selected_scene_id;
            let is_pinned = sc.pinned || model.pinned_scene_id.as_deref() == Some(sc.id.as_str());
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
                            .child(div().size(px(6.5)).rounded_full().bg(if !sc.enabled {
                                muted.opacity(0.4)
                            } else if is_pinned {
                                rgb(0x3b82f6)
                            } else {
                                rgb(0x22c55e)
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if sc.enabled { ink } else { muted })
                                            .child(if locale.is_en() && sc.name == "默认桌面声学场景" {
                                                "Default Acoustic Scene".to_string()
                                            } else {
                                                sc.name.clone()
                                            }),
                                    )
                                    .child(
                                        div().text_size(px(10.5)).text_color(if !sc.enabled {
                                            muted
                                        } else if is_pinned {
                                            rgb(0x60a5fa)
                                        } else {
                                            rgb(0x4ade80)
                                        }).child(
                                            if !sc.enabled {
                                                crate::l(locale, "已禁用", "Disabled")
                                            } else if is_pinned {
                                                crate::l(locale, "已固定", "Pinned")
                                            } else if selected && model.dirty {
                                                crate::l(locale, "未保存更改", "Unsaved changes")
                                            } else if selected && model.ack_revision.is_some() {
                                                crate::l(locale, "已应用", "Applied")
                                            } else {
                                                crate::l(locale, "待命", "Standby")
                                            },
                                        ),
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
        let open_sc_mgr = model.open_dropdown.as_deref() == Some("scene-mgr");
        let on_sc_mgr = self.actions.on_toggle_dropdown.clone();
        let sc_mgr_id = format!("{}-sc-mgr-btn", self.id);
        let sc_mgr_audit = sc_mgr_id.clone();
        let sel_sc_del = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id);
        let sid_quick_del = sel_sc_del.map(|s| s.id.clone()).unwrap_or_default();
        let can_quick_del = model.scenes.len() > 1 && !sid_quick_del.is_empty();
        let on_quick_del = self.actions.on_scene_op.clone();
        scenes_col = scenes_col
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .mt(px(4.0))
                    .child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(sc_mgr_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(sc_mgr_id)))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(if open_sc_mgr { ink } else { muted })
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_sc_mgr {
                                    cb((!open_sc_mgr).then(|| "scene-mgr".into()), w, a);
                                }
                            })
                            .child(if open_sc_mgr {
                                crate::l(locale, "场景管理  ⌃", "Manage scenes  ⌃")
                            } else {
                                crate::l(locale, "场景管理  ⌄", "Manage scenes  ⌄")
                            }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-scene-delete", self.id),
                            crate::l(locale, "删除", "Delete"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .disabled(!can_quick_del)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_quick_del {
                                    cb(DspSceneOp::Delete(sid_quick_del.clone()), w, a);
                                }
                            }),
                    ),
            )
            .when(open_sc_mgr, |col| {
                let sel_sc = model
                    .scenes
                    .iter()
                    .find(|s| s.id == model.selected_scene_id);
                let sid = sel_sc.map(|s| s.id.clone()).unwrap_or_default();
                let sc_en = sel_sc.is_some_and(|s| s.enabled);
                let on_dup = self.actions.on_scene_op.clone();
                let on_en = self.actions.on_scene_op.clone();
                let sid_dup = sid.clone();
                let sid_en = sid.clone();
                col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .p(px(8.0))
                        .rounded(px(8.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border_c)
                        .child(
                            BohrButton::new(
                                format!("{}-sc-dup", self.id),
                                crate::l(locale, "复制当前场景", "Duplicate scene"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .disabled(sid_dup.is_empty())
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_dup {
                                        cb(DspSceneOp::Duplicate(sid_dup.clone()), w, a);
                                    }
                                }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-sc-tog", self.id),
                                if sc_en {
                                    crate::l(locale, "禁用此场景", "Disable scene")
                                } else {
                                    crate::l(locale, "启用此场景", "Enable scene")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(sid_en.is_empty())
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_en {
                                    cb(DspSceneOp::ToggleEnabled(sid_en.clone(), !sc_en), w, a);
                                }
                            }),
                        ),
                )
            });

        // Middle column: Signal Chain timeline (`信号链` + `01..N` zero-overlap rows!)
        let active_processing = model.nodes.iter().filter(|n| n.active).count();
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
                            .child(crate::l(locale, "信号链", "Signal Chain")),
                    )
                    .child(div().text_size(px(11.0)).text_color(muted).child(if locale.is_en() {
                        format!(
                            "{} nodes · {} active",
                            model.nodes.len(),
                            active_processing
                        )
                    } else {
                        format!(
                            "{} 个节点 · {} 个处理中",
                            model.nodes.len(),
                            active_processing
                        )
                    })),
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
                                    .child(crate::l(locale, "输入", "Input")),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(crate::l(locale, "场景与自动匹配", "Scene & auto-match")),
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

            let node_processing = !model.dirty
                && !(model.direct_mode
                    || !model.dsp_enabled
                    || node.bypassed
                    || !node.enabled
                    || !node.active);
            let state_text = if model.dirty {
                crate::l(locale, "待保存", "Pending")
            } else if !node_processing {
                crate::l(locale, "已旁路", "Bypassed")
            } else {
                crate::l(locale, "处理中", "Active")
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
                                .border_color(if node_processing {
                                    rgb(0x22c55e)
                                } else {
                                    muted.opacity(0.6)
                                })
                                .bg(if node_processing {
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
                                        .child(node.kind.localized_label(locale)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(if node_processing {
                                                    rgb(0x4ade80)
                                                } else {
                                                    muted
                                                })
                                                .child(state_text),
                                        )
                                        .when(
                                            node.kind == DspNodeKind::Vst3Plugin && node.vst3_editor_open,
                                            |el| {
                                                el.child(super::badge_pill(
                                                    crate::l(locale, "界面已打开", "UI open"),
                                                    pal.primary,
                                                    pal.primary_soft,
                                                ))
                                            },
                                        ),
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
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(format!("rack-up-{idx}"), b, cx)
                                })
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
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(format!("rack-down-{idx}"), b, cx)
                                })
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
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(format!("rack-toggle-{idx}"), b, cx)
                                })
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
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(format!("rack-remove-{idx}"), b, cx)
                                })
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
        let choices = DSP_NODE_CATALOG
            .iter()
            .filter(|e| !e.singleton || !model.nodes.iter().any(|n| n.kind == e.kind))
            .map(|e| SelectOption::new(e.id, e.kind.localized_label(locale)))
            .collect::<Vec<_>>();
        let on_add = self.actions.on_add_node.clone();
        let on_open = self.actions.on_toggle_dropdown.clone();
        let on_rack_scan_vst3 = self.actions.on_scan_vst3.clone();
        chain_col = chain_col
            .child(chain_nodes_wrap)
            .child(
                BohrSelect::new(
                    "rack-add",
                    crate::l(locale, "＋ 添加处理器", "+ Add processor"),
                    choices,
                )
                    .open(model.open_dropdown.as_deref() == Some("rack-add"))
                    .on_toggle(move |open, w, cx| {
                        if let Some(cb) = &on_open {
                            cb(open.then(|| "rack-add".into()), w, cx)
                        }
                    })
                    .on_select(move |id, w, cx| {
                        if let Some(kind) = DSP_NODE_CATALOG
                            .iter()
                            .find(|c| c.id == id.as_ref())
                            .map(|c| c.kind)
                            && let Some(cb) = &on_add
                        {
                            cb(kind, w, cx)
                        }
                    }),
            )
            .child(
                BohrButton::new(
                    format!("{}-rack-vst3-scan", self.id),
                    crate::l(locale, "扫描 VST3 插件", "Scan VST3 plugins"),
                )
                    .size(BohrButtonSize::Sm)
                    .variant(BohrButtonVariant::Secondary)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_rack_scan_vst3 {
                            cb(w, a);
                        }
                    }),
            );

        let current_scene = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id);
        let current_scene_name = current_scene
            .map(|s| {
                if locale.is_en() && s.name == "默认桌面声学场景" {
                    "Default Acoustic Scene".to_string()
                } else {
                    s.name.clone()
                }
            })
            .unwrap_or_else(|| crate::l(locale, "当前效果链", "Current chain").to_string());
        let is_current_pinned = current_scene.is_some_and(|s| {
            s.pinned || model.pinned_scene_id.as_deref() == Some(s.id.as_str())
        });
        let rule_summary_text = current_scene
            .map(|s| {
                let mut parts = Vec::new();
                if let Some(d) = &s.rules.device_match {
                    parts.push(if locale.is_en() {
                        format!("Device:{d}")
                    } else {
                        format!("设备:{d}")
                    });
                }
                if let Some(b) = &s.rules.backend_match {
                    parts.push(if locale.is_en() {
                        format!("Backend:{b}")
                    } else {
                        format!("后端:{b}")
                    });
                }
                if let Some(l) = &s.rules.layout_match {
                    parts.push(if locale.is_en() {
                        format!("Layout:{l}")
                    } else {
                        format!("声道:{l}")
                    });
                }
                if let Some(k) = &s.rules.source_kind {
                    parts.push(if locale.is_en() {
                        format!("Format:{k}")
                    } else {
                        format!("格式:{k}")
                    });
                }
                if s.rules.min_sample_rate_hz.is_some() || s.rules.max_sample_rate_hz.is_some() {
                    parts.push(format!(
                        "{}:{}-{}",
                        crate::l(locale, "采样率", "Rate"),
                        s.rules
                            .min_sample_rate_hz
                            .map(|v| format!("{v}Hz"))
                            .unwrap_or_else(|| "0".into()),
                        s.rules
                            .max_sample_rate_hz
                            .map(|v| format!("{v}Hz"))
                            .unwrap_or_else(|| "∞".into()),
                    ));
                }
                if parts.is_empty() {
                    crate::l(locale, "任意设备与格式", "Any device & format").to_string()
                } else {
                    parts.join(" · ")
                }
            })
            .unwrap_or_else(|| crate::l(locale, "任意设备与格式", "Any device & format").to_string());

        let on_pin_scene = self.actions.on_scene_op.clone();
        let on_unpin_scene = self.actions.on_scene_op.clone();
        let pin_sid = model.selected_scene_id.clone();

        let right_workspace = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            // Scene top metadata bar (`Default ● 正在播放 | 优先级 0 | 保存后会重新应用 [rules]` + `[固定使用此场景] [恢复自动匹配]`)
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
                                    .child(if model.dirty {
                                        crate::l(locale, "待保存", "Pending")
                                    } else if model.ack_revision.is_some() {
                                        crate::l(locale, "已应用", "Applied")
                                    } else {
                                        crate::l(locale, "待命", "Standby")
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted.opacity(0.4))
                                    .child("|"),
                            )
                            .child(
                                div().text_size(px(11.0)).text_color(muted).child(
                                    current_scene
                                        .map(|s| {
                                            if locale.is_en() {
                                                format!("Priority {}", s.priority)
                                            } else {
                                                format!("优先级 {}", s.priority)
                                            }
                                        })
                                        .unwrap_or_else(|| {
                                            crate::l(locale, "无固定场景", "No pinned scene")
                                                .to_string()
                                        }),
                                ),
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
                                    .child(crate::l(
                                        locale,
                                        "保存后会重新应用",
                                        "Re-applies on save",
                                    )),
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
                                    .child(rule_summary_text),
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
                                        "{}-sc-pin",
                                        self.id
                                    ))))
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(if is_current_pinned {
                                        rgba(0x3b82f624)
                                    } else {
                                        subtle_bg
                                    })
                                    .border_1()
                                    .border_color(if is_current_pinned {
                                        rgb(0x3b82f6)
                                    } else {
                                        border_c
                                    })
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(ink)
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_pin_scene {
                                            cb(DspSceneOp::Pin(Some(pin_sid.clone())), w, a);
                                        }
                                    })
                                    .child(if is_current_pinned {
                                        crate::l(locale, "⌖  已固定此场景", "⌖  Pinned")
                                    } else {
                                        crate::l(locale, "⌖  固定使用此场景", "⌖  Pin scene")
                                    }),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-sc-unpin",
                                        self.id
                                    ))))
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(if model.pinned_scene_id.is_some() {
                                        ink
                                    } else {
                                        muted
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_unpin_scene {
                                            cb(DspSceneOp::Pin(None), w, a);
                                        }
                                    })
                                    .child(crate::l(
                                        locale,
                                        "↻  恢复自动匹配",
                                        "↻  Restore auto-match",
                                    )),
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
                            .child(self.render_selected_node_inspector(pal, locale)),
                    ),
            );

        let show_more = model.open_dropdown.as_deref() == Some("rack-more");
        let show_audition =
            model.audition.active || model.open_dropdown.as_deref() == Some("audition-panel");

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .child(save_bar)
            .when(show_more, |this| {
                let on_exp = self.actions.on_tedsp_op.clone();
                let on_imp = self.actions.on_tedsp_op.clone();
                this.child(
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
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child(crate::l(
                                    locale,
                                    "场景包导入与导出 (.tedsp 含完整性校验)",
                                    "Scene pack import & export (.tedsp with integrity check)",
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    BohrButton::new(
                                        format!("{}-more-tedsp-export", self.id),
                                        crate::l(locale, "导出场景包 (.tedsp)", "Export pack (.tedsp)"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_exp {
                                                cb(DspTedspOp::Export, w, a);
                                            }
                                        }),
                                )
                                .child(
                                    BohrButton::new(
                                        format!("{}-more-tedsp-import", self.id),
                                        crate::l(locale, "导入场景包 (.tedsp)", "Import pack (.tedsp)"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_imp {
                                                cb(DspTedspOp::Import, w, a);
                                            }
                                        }),
                                ),
                        ),
                )
            })
            .when(show_audition, |this| {
                let aud = &model.audition;
                let on_branch_a = self.actions.on_switch_audition_branch.clone();
                let on_branch_b = self.actions.on_switch_audition_branch.clone();
                let on_exit = self.actions.on_toggle_audition.clone();
                let on_measure = self.actions.on_audition_op.clone();
                let on_start = self.actions.on_audition_op.clone();
                let on_dur = self.actions.on_audition_op.clone();
                let branch_is_a = aud.branch == AuditionBranchView::RawA;
                let start_s = aud.start_seconds;
                let dur_s = aud.duration_seconds;
                let fmt_lufs = |v: Option<f64>| {
                    v.map(|n| format!("{n:.2} LUFS")).unwrap_or_else(|| "—".into())
                };
                let fmt_tp = |v: Option<f64>| {
                    v.map(|n| format!("{n:.2} dBTP")).unwrap_or_else(|| "—".into())
                };
                this.child(
                    div()
                        .w_full()
                        .px(px(16.0))
                        .py(px(12.0))
                        .rounded(px(9.0))
                        .bg(panel_bg)
                        .border_1()
                        .border_color(if aud.active { rgb(0x3b82f6) } else { border_c })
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
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child(crate::l(
                                                    locale,
                                                    "等响度 A/B 盲听对比",
                                                    "Equal-Loudness A/B Audition",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .child(
                                                    if locale.is_en() && aud.status_label == "未启用等响度对比" {
                                                        "Equal-loudness comparison off".to_string()
                                                    } else {
                                                        aud.status_label.clone()
                                                    },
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
                                            BohrButton::new(
                                                format!("{}-aud-measure", self.id),
                                                crate::l(locale, "测量并匹配响度", "Measure & match"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Primary)
                                                .disabled(aud.busy || aud.unsupported_reason.is_some())
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_measure {
                                                        cb(DspAuditionOp::MeasureAndMatch, w, a);
                                                    }
                                                }),
                                        )
                                        .child(
                                            BohrButton::new(
                                                format!("{}-aud-a", self.id),
                                                crate::l(locale, "A · 原始直通", "A · Raw Bypass"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .active(aud.active && branch_is_a)
                                                .disabled(!aud.active || aud.busy)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_branch_a {
                                                        cb(AuditionBranchView::RawA, w, a);
                                                    }
                                                }),
                                        )
                                        .child(
                                            BohrButton::new(
                                                format!("{}-aud-b", self.id),
                                                crate::l(locale, "B · 处理链", "B · Processed"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .active(aud.active && !branch_is_a)
                                                .disabled(!aud.active || aud.busy)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_branch_b {
                                                        cb(AuditionBranchView::ProcessedB, w, a);
                                                    }
                                                }),
                                        )
                                        .when(aud.active, |el| {
                                            el.child(
                                                BohrButton::new(
                                                    format!("{}-aud-exit", self.id),
                                                    crate::l(locale, "退出对比", "Exit A/B"),
                                                )
                                                    .size(BohrButtonSize::Sm)
                                                    .variant(BohrButtonVariant::Secondary)
                                                    .on_click(move |_, w, a| {
                                                        if let Some(cb) = &on_exit {
                                                            cb(false, w, a);
                                                        }
                                                    }),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .flex_wrap()
                                .gap(px(12.0))
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(if locale.is_en() {
                                    format!("Start {start_s:.0}s · Window {dur_s:.0}s")
                                } else {
                                    format!("起点 {start_s:.0}s · 窗口 {dur_s:.0}s")
                                })
                                .child(
                                    BohrButton::new(format!("{}-aud-s0", self.id), "0s")
                                        .size(BohrButtonSize::Sm)
                                        .active((start_s - 0.0).abs() < 0.1)
                                        .on_click({
                                            let cb = on_start.clone();
                                            move |_, w, a| {
                                                if let Some(cb) = &cb {
                                                    cb(DspAuditionOp::SetStartSeconds(0.0), w, a);
                                                }
                                            }
                                        }),
                                )
                                .child(
                                    BohrButton::new(format!("{}-aud-s30", self.id), "30s")
                                        .size(BohrButtonSize::Sm)
                                        .active((start_s - 30.0).abs() < 0.1)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_start {
                                                cb(DspAuditionOp::SetStartSeconds(30.0), w, a);
                                            }
                                        }),
                                )
                                .child(
                                    BohrButton::new(format!("{}-aud-d10", self.id), "10s")
                                        .size(BohrButtonSize::Sm)
                                        .active((dur_s - 10.0).abs() < 0.1)
                                        .on_click({
                                            let cb = on_dur.clone();
                                            move |_, w, a| {
                                                if let Some(cb) = &cb {
                                                    cb(DspAuditionOp::SetDurationSeconds(10.0), w, a);
                                                }
                                            }
                                        }),
                                )
                                .child(
                                    BohrButton::new(format!("{}-aud-d15", self.id), "15s")
                                        .size(BohrButtonSize::Sm)
                                        .active((dur_s - 15.0).abs() < 0.1)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_dur {
                                                cb(DspAuditionOp::SetDurationSeconds(15.0), w, a);
                                            }
                                        }),
                                )
                                .child(if locale.is_en() {
                                    format!(
                                        "A: {} ({}) | B: {} ({}) | Offset {:+.2} dB",
                                        fmt_lufs(aud.branch_a_lufs),
                                        fmt_tp(aud.branch_a_true_peak_db),
                                        fmt_lufs(aud.branch_b_lufs),
                                        fmt_tp(aud.branch_b_true_peak_db),
                                        aud.compensation_gain_db,
                                    )
                                } else {
                                    format!(
                                        "A: {} ({}) | B: {} ({}) | 补偿 {:+.2} dB",
                                        fmt_lufs(aud.branch_a_lufs),
                                        fmt_tp(aud.branch_a_true_peak_db),
                                        fmt_lufs(aud.branch_b_lufs),
                                        fmt_tp(aud.branch_b_true_peak_db),
                                        aud.compensation_gain_db,
                                    )
                                }),
                        )
                        .when_some(aud.unsupported_reason.clone(), |el, reason| {
                            el.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(0xf59e0b))
                                    .child(if locale.is_en() {
                                        format!("Unavailable: {reason}")
                                    } else {
                                        format!("不可对比：{reason}")
                                    }),
                            )
                        }),
                )
            })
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

    fn inspector_header_layout(model: &DspWorkspaceModel, has_selected_node: bool) -> (bool, bool) {
        let is_rules_tab = model.rack_inspector_tab == DspRackInspectorTab::SceneRules;
        let show_node_reset = !is_rules_tab && has_selected_node;
        (is_rules_tab, show_node_reset)
    }

    fn render_selected_node_inspector(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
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
        let (is_rules_tab, show_node_reset) = Self::inspector_header_layout(model, selected.is_some());
        let on_tab_params = self.actions.on_scene_op.clone();
        let on_tab_rules = self.actions.on_scene_op.clone();
        let on_reset_node = self.actions.on_reset_node_params.clone();
        let reset_node_id = selected.map(|n| n.id.clone());

        let segmented = div()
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
                    .child({
                        let audit_id = format!("{}-insp-params", self.id);
                        let id_rec = audit_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .bg(if !is_rules_tab {
                                rgba(0xffffff12)
                            } else {
                                rgba(0x00000000)
                            })
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(if !is_rules_tab {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if !is_rules_tab { ink } else { muted })
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_tab_params {
                                    cb(DspSceneOp::SetInspectorTab(DspRackInspectorTab::Params), w, a);
                                }
                            })
                            .child(crate::l(locale, "处理器参数", "Processor Parameters"))
                    })
                    .child({
                        let audit_id = format!("{}-insp-rules", self.id);
                        let id_rec = audit_id.clone();
                        let alias_id = format!("{}-scene-rule-tab", self.id);
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b.clone(), cx);
                                crate::audit::record(alias_id.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .bg(if is_rules_tab {
                                rgba(0xffffff12)
                            } else {
                                rgba(0x00000000)
                            })
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(if is_rules_tab {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_rules_tab { ink } else { muted })
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_tab_rules {
                                    cb(DspSceneOp::SetInspectorTab(DspRackInspectorTab::SceneRules), w, a);
                                }
                            })
                            .child(crate::l(locale, "场景规则", "Scene Rules"))
                    }),
            )
            .when(show_node_reset, |this| {
                let Some(nid_reset) = reset_node_id.clone() else {
                    return this;
                };
                let audit_id = format!("{}-node-reset", self.id);
                let id_rec = audit_id.clone();
                let on_reset_node = on_reset_node.clone();
                this.child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            crate::audit::record(id_rec.clone(), b, cx);
                        })
                        .id(ElementId::Name(SharedString::from(audit_id)))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                            if let Some(cb) = &on_reset_node {
                                cb(nid_reset.clone(), w, a);
                            }
                        })
                        .child(crate::l(locale, "↻  重置参数", "↻  Reset params")),
                )
            });

        if is_rules_tab {
            return div()
                .flex()
                .flex_col()
                .gap(px(18.0))
                .child(segmented)
                .child(self.render_scene_rules_inspector(pal, locale));
        }

        let Some(node) = selected else {
            return div()
                .flex()
                .flex_col()
                .gap(px(18.0))
                .child(segmented)
                .child(section_heading(
                    crate::l(locale, "处理器参数", "Processor Parameters"),
                    crate::l(
                        locale,
                        "从左侧信号链选择一个节点以查看或编辑其参数",
                        "Select a node from the signal chain on the left to view or edit its parameters",
                    ),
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
            .child(segmented)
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
                                            .child(node.kind.category().localized_label(locale)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(node.kind.localized_label(locale)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(node.kind.localized_description(locale)),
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
                                    crate::l(locale, "处理中", "Active")
                                } else {
                                    crate::l(locale, "已旁路", "Bypassed")
                                },
                            )),
                    ),
            );

        let num_param = |c: &mut gpui::Div, key: &'static str, title: &'static str, unit: &'static str, default: f64, min: f64, max: f64, step: f64| {
            let cb = self.actions.on_number_param.clone();
            let id = node.id.clone();
            *c = std::mem::replace(c, div()).child(labeled_slider_row(
                format!("{}-p-{key}", self.id),
                title,
                unit,
                node.params.get(key).and_then(|v| v.as_f64()).unwrap_or(default),
                min,
                max,
                step,
                false,
                move |v, w, cx| {
                    if let Some(cb) = &cb {
                        cb(id.clone(), key.to_owned(), v, w, cx);
                    }
                },
                pal,
            ));
        };

        match node.kind {
            DspNodeKind::ReplayGain => {
                let mode_val = node.params.get("mode").and_then(|v| v.as_str()).unwrap_or("track").to_string();
                let open_rg = model.open_dropdown.as_deref() == Some("rg-mode");
                let on_tog_rg = self.actions.on_toggle_dropdown.clone();
                let on_mode = self.actions.on_node_param.clone();
                let nid_m = node.id.clone();
                container = container.child(labeled_select_row(
                    format!("{}-rg-mode", self.id),
                    crate::l(locale, "响度模式", "ReplayGain mode"),
                    crate::l(
                        locale,
                        "选择音轨增益、专辑增益或关闭标签应用",
                        "Choose track gain, album gain, or disable tag gain",
                    ),
                    mode_val,
                    vec![
                        SelectOption::new("track", crate::l(locale, "曲目 (Track)", "Track")),
                        SelectOption::new("album", crate::l(locale, "专辑 (Album)", "Album")),
                        SelectOption::new("off", crate::l(locale, "仅前级增益", "Preamp only")),
                    ],
                    open_rg,
                    false,
                    move |open, w, a| {
                        if let Some(cb) = &on_tog_rg {
                            cb(open.then(|| "rg-mode".into()), w, a);
                        }
                    },
                    move |v, w, a| {
                        if let Some(cb) = &on_mode {
                            cb(nid_m.clone(), "mode".into(), serde_json::json!(v.as_ref()), w, a);
                        }
                    },
                    pal,
                ));
                num_param(
                    &mut container,
                    "preampDb",
                    crate::l(locale, "前级增益", "Preamp"),
                    "dB",
                    0.,
                    -24.,
                    24.,
                    0.1,
                );
                num_param(
                    &mut container,
                    "fallbackDb",
                    crate::l(locale, "无响度标签时的增益", "Fallback gain"),
                    "dB",
                    0.,
                    -24.,
                    24.,
                    0.1,
                );
                let clip_on = node.params.get("clip").and_then(|v| v.as_bool()).unwrap_or(true);
                let on_clip = self.actions.on_node_param.clone();
                let nid_c = node.id.clone();
                container = container.child(labeled_switch_row(
                    format!("{}-rg-clip", self.id),
                    crate::l(locale, "防削波保护 (Clip Prevention)", "Clip prevention"),
                    crate::l(
                        locale,
                        "当正增益导致峰值超过 0 dBFS 时自动回退",
                        "Automatically reduce positive gain when peaks would exceed 0 dBFS",
                    ),
                    clip_on,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_clip {
                            cb(nid_c.clone(), "clip".into(), serde_json::json!(v), w, a);
                        }
                    },
                    pal,
                ));
            }
            DspNodeKind::Crossfeed => {
                let algo = node.params.get("algorithm").and_then(|v| v.as_str()).unwrap_or("custom").to_string();
                let open_cf = model.open_dropdown.as_deref() == Some("cf-algo");
                let on_tog_cf = self.actions.on_toggle_dropdown.clone();
                let on_algo = self.actions.on_node_param.clone();
                let nid_a = node.id.clone();
                container = container.child(labeled_select_row(
                    format!("{}-cf-algo", self.id),
                    crate::l(locale, "算法预设", "Crossfeed preset"),
                    crate::l(
                        locale,
                        "选择耳机交叉馈电曲线模型",
                        "Choose headphone crossfeed curve model",
                    ),
                    algo,
                    vec![
                        SelectOption::new("custom", crate::l(locale, "自定义 (Custom)", "Custom")),
                        SelectOption::new("cmoy", "Chu Moy"),
                        SelectOption::new("meier", "Jan Meier"),
                        SelectOption::new("jmeier", "Meier II"),
                    ],
                    open_cf,
                    false,
                    move |open, w, a| {
                        if let Some(cb) = &on_tog_cf {
                            cb(open.then(|| "cf-algo".into()), w, a);
                        }
                    },
                    move |v, w, a| {
                        if let Some(cb) = &on_algo {
                            cb(nid_a.clone(), "algorithm".into(), serde_json::json!(v.as_ref()), w, a);
                        }
                    },
                    pal,
                ));
                num_param(
                    &mut container,
                    "strength",
                    crate::l(locale, "交叉馈电强度", "Strength"),
                    "",
                    0.35,
                    0.,
                    1.,
                    0.01,
                );
                num_param(
                    &mut container,
                    "delayMs",
                    crate::l(locale, "延时", "Delay"),
                    "ms",
                    0.35,
                    0.05,
                    2.,
                    0.01,
                );
                num_param(
                    &mut container,
                    "cutoffHz",
                    crate::l(locale, "截止频率", "Cutoff"),
                    "Hz",
                    700.,
                    80.,
                    4000.,
                    10.,
                );
            }
            DspNodeKind::Convolver => {
                let nid_ir = node.id.clone();
                let on_ir = self.actions.on_import_convolver_ir.clone();
                let path_text = if node.convolver.impulse_path.is_empty() {
                    crate::l(locale, "未加载脉冲响应 (IR)", "No impulse response (IR) loaded")
                        .to_string()
                } else {
                    node.convolver.impulse_path.clone()
                };
                let ir_assets: Vec<SelectOption> = model
                    .assets
                    .iter()
                    .filter(|a| a.kind == "convolverIr")
                    .map(|a| SelectOption::new(a.id.clone(), format!("{} ({})", a.name, a.file_name)))
                    .collect();
                let open_ir_lib = model.open_dropdown.as_deref() == Some("conv-ir-asset");
                let on_tog_ir_lib = self.actions.on_toggle_dropdown.clone();
                let on_bind_ir = self.actions.on_library_op.clone();
                let nid_bind = node.id.clone();

                container = container
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().text_size(px(12.0)).text_color(muted).child(path_text))
                            .child(
                                BohrButton::new(
                                    format!("{}-ir-load", self.id),
                                    crate::l(locale, "加载 IR 文件", "Load IR file"),
                                )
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
                    .when(!ir_assets.is_empty(), |el| {
                        el.child(labeled_select_row(
                            format!("{}-conv-asset", self.id),
                            crate::l(locale, "资料库 IR 绑定", "Library IR binding"),
                            crate::l(
                                locale,
                                "直接从已导入的脉冲响应资料中选择",
                                "Pick directly from imported IR assets",
                            ),
                            node.convolver.impulse_asset_id.clone(),
                            ir_assets,
                            open_ir_lib,
                            false,
                            move |open, w, a| {
                                if let Some(cb) = &on_tog_ir_lib {
                                    cb(open.then(|| "conv-ir-asset".into()), w, a);
                                }
                            },
                            move |asset_id, w, a| {
                                if let Some(cb) = &on_bind_ir {
                                    cb(DspLibraryOp::BindAsset(asset_id.to_string(), nid_bind.clone()), w, a);
                                }
                            },
                            pal,
                        ))
                    })
                    .child(labeled_slider_row(
                        format!("{}-conv-wet", self.id),
                        crate::l(locale, "湿声比例 (Wet)", "Wet mix"),
                        "",
                        node.convolver.wet,
                        0.0,
                        1.0,
                        0.01,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.wet = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_slider_row(
                        format!("{}-conv-dry", self.id),
                        crate::l(locale, "干声直通 (Dry)", "Dry mix"),
                        "",
                        node.convolver.dry,
                        0.0,
                        1.0,
                        0.01,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.dry = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_slider_row(
                        format!("{}-conv-gain", self.id),
                        crate::l(locale, "卷积增益 (Gain)", "Gain"),
                        "dB",
                        node.convolver.gain_db,
                        -24.0,
                        12.0,
                        0.1,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.gain_db = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_slider_row(
                        format!("{}-conv-delay", self.id),
                        crate::l(locale, "前置延时 (Delay)", "Pre-delay"),
                        "ms",
                        node.convolver.delay_ms,
                        0.0,
                        200.0,
                        0.5,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.delay_ms = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_switch_row(
                        format!("{}-conv-pol", self.id),
                        crate::l(locale, "极性反转 (Polarity Invert)", "Polarity invert"),
                        crate::l(locale, "将卷积输出反相 180°", "Invert convolver output by 180°"),
                        node.convolver.polarity_inverted,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.polarity_inverted = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_select_row(
                        format!("{}-conv-part", self.id),
                        crate::l(locale, "分区块大小 (Partition Size)", "Partition size"),
                        crate::l(
                            locale,
                            "较小分块降低延迟，较大分块降低 CPU 占用",
                            "Smaller partitions lower latency; larger ones reduce CPU usage",
                        ),
                        node.convolver.partition_size.to_string(),
                        [256_u32, 512, 1024, 2048, 4096]
                            .into_iter()
                            .map(|n| SelectOption::new(n.to_string(), format!("{n} frames")))
                            .collect(),
                        model.open_dropdown.as_deref() == Some("conv-part"),
                        false,
                        {
                            let on_tog = self.actions.on_toggle_dropdown.clone();
                            move |open, w, a| {
                                if let Some(cb) = &on_tog {
                                    cb(open.then(|| "conv-part".into()), w, a);
                                }
                            }
                        },
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.partition_size = v.parse().unwrap_or(1024);
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_select_row(
                        format!("{}-conv-routing", self.id),
                        crate::l(locale, "声道路由模式", "Channel routing mode"),
                        crate::l(
                            locale,
                            "控制单/立体声/多声道脉冲响应映射方式",
                            "Control mono/stereo/multichannel IR mapping",
                        ),
                        match node.convolver.routing_mode {
                            ConvolverRoutingMode::Diagonal => "diagonal",
                            ConvolverRoutingMode::MonoToMany => "monoToMany",
                            ConvolverRoutingMode::Matrix => "matrix",
                        },
                        vec![
                            SelectOption::new(
                                "diagonal",
                                crate::l(locale, "对角直通 (Diagonal)", "Diagonal"),
                            ),
                            SelectOption::new(
                                "monoToMany",
                                crate::l(locale, "单声道分配 (Mono → Many)", "Mono → Many"),
                            ),
                            SelectOption::new(
                                "matrix",
                                crate::l(locale, "自定义路由矩阵 (Matrix)", "Custom Matrix"),
                            ),
                        ],
                        model.open_dropdown.as_deref() == Some("conv-routing"),
                        false,
                        {
                            let on_tog = self.actions.on_toggle_dropdown.clone();
                            move |open, w, a| {
                                if let Some(cb) = &on_tog {
                                    cb(open.then(|| "conv-routing".into()), w, a);
                                }
                            }
                        },
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.routing_mode = match v.as_ref() {
                                        "monoToMany" => ConvolverRoutingMode::MonoToMany,
                                        "matrix" => ConvolverRoutingMode::Matrix,
                                        _ => ConvolverRoutingMode::Diagonal,
                                    };
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .when(node.convolver.routing_mode == ConvolverRoutingMode::Matrix, |el| {
                        let mat = if node.convolver.matrix.len() >= 2 && node.convolver.matrix[0].len() >= 2 && node.convolver.matrix[1].len() >= 2 {
                            node.convolver.matrix.clone()
                        } else {
                            vec![vec![1.0, 0.0], vec![0.0, 1.0]]
                        };
                        let mut box_el = div().flex().flex_col().gap(px(6.0));
                        for (r, r_lbl) in [(0usize, "L"), (1usize, "R")] {
                            for (c_idx, c_lbl) in [(0usize, "L"), (1usize, "R")] {
                                let conv = node.convolver.clone();
                                let nid = node.id.clone();
                                let cb = self.actions.on_update_convolver.clone();
                                let m_copy = mat.clone();
                                box_el = box_el.child(labeled_slider_row(
                                    format!("{}-conv-m-{r}-{c_idx}", self.id),
                                    if locale.is_en() {
                                        format!("Matrix {r_lbl} → {c_lbl}")
                                    } else {
                                        format!("矩阵 {r_lbl} → {c_lbl}")
                                    },
                                    "",
                                    mat[r][c_idx],
                                    -1.0,
                                    1.0,
                                    0.05,
                                    false,
                                    move |v, w, a| {
                                        if let Some(cb) = &cb {
                                            let mut next = conv.clone();
                                            let mut next_m = m_copy.clone();
                                            next_m[r][c_idx] = v;
                                            next.matrix = next_m;
                                            cb(nid.clone(), next, w, a);
                                        }
                                    },
                                    pal,
                                ));
                            }
                        }
                        el.child(box_el)
                    });
            }
            DspNodeKind::StereoField => {
                let sf = &node.stereo_field;
                let nid = &node.id;
                let fields: [(&str, &str, f64, f64, f64, f64, fn(&mut StereoFieldView, f64)); 4] = [
                    (
                        crate::l(locale, "立体声宽度", "Stereo width"),
                        "x",
                        sf.width,
                        0.0,
                        2.5,
                        0.05,
                        |s, v| s.width = v,
                    ),
                    (
                        crate::l(locale, "声像平衡", "Balance"),
                        "",
                        sf.balance,
                        -1.0,
                        1.0,
                        0.02,
                        |s, v| s.balance = v,
                    ),
                    (
                        crate::l(locale, "中置增益 (Mid)", "Mid gain"),
                        "dB",
                        sf.mid_gain_db,
                        -12.0,
                        12.0,
                        0.2,
                        |s, v| s.mid_gain_db = v,
                    ),
                    (
                        crate::l(locale, "侧翼增益 (Side)", "Side gain"),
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
            DspNodeKind::DynamicEqualizer => {
                let bands_count = node
                    .params
                    .get("bands")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                let first_band = node
                    .params
                    .get("bands")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({
                        "frequency": 1000.0,
                        "gainDb": 0.0,
                        "q": 1.4,
                        "thresholdDb": -24.0,
                        "ratio": 2.0,
                        "attackMs": 10.0,
                        "releaseMs": 100.0,
                        "enabled": true
                    }));
                let add_band = self.actions.on_node_param.clone();
                let nid_add = node.id.clone();
                let mut current_bands = node
                    .params
                    .get("bands")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                if current_bands.is_empty() {
                    current_bands.push(first_band.clone());
                }
                container = container.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(12.0)).text_color(muted).child(if locale.is_en() {
                            format!("Dynamic bands: {bands_count} (editing primary band #1)")
                        } else {
                            format!("动态频段数：{bands_count}（调节主动态频段 #1）")
                        }))
                        .child(
                            BohrButton::new(
                                format!("{}-dyneq-add", self.id),
                                crate::l(locale, "＋ 添加/初始化频段", "+ Add / init band"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click({
                                    let bands_before = current_bands.clone();
                                    let base = first_band.clone();
                                    move |_, w, a| {
                                        if let Some(cb) = &add_band {
                                            let mut next = bands_before.clone();
                                            if bands_count > 0 {
                                                next.push(base.clone());
                                            }
                                            cb(nid_add.clone(), "bands".into(), serde_json::Value::Array(next), w, a);
                                        }
                                    }
                                }),
                        ),
                );
                for &(k, title, unit, def, min, max, step) in &[
                    ("frequency", crate::l(locale, "中心频率", "Center frequency"), "Hz", 1000.0, 20.0, 20000.0, 10.0),
                    ("gainDb", crate::l(locale, "最大动态增益", "Max dynamic gain"), "dB", 0.0, -18.0, 18.0, 0.2),
                    ("q", crate::l(locale, "带宽 Q", "Q factor"), "", 1.4, 0.2, 12.0, 0.1),
                    ("thresholdDb", crate::l(locale, "触发阈值", "Threshold"), "dB", -24.0, -60.0, 0.0, 0.5),
                    ("ratio", crate::l(locale, "动态比率", "Ratio"), ":1", 2.0, 1.0, 12.0, 0.2),
                    ("attackMs", crate::l(locale, "启动时间", "Attack"), "ms", 10.0, 0.5, 100.0, 0.5),
                    ("releaseMs", crate::l(locale, "释放时间", "Release"), "ms", 100.0, 10.0, 1000.0, 5.0),
                ] {
                    let cur_v = first_band.get(k).and_then(|v| v.as_f64()).unwrap_or(def);
                    let cb = self.actions.on_node_param.clone();
                    let nid = node.id.clone();
                    let next_bands = current_bands.clone();
                    container = container.child(labeled_slider_row(
                        format!("{}-dyneq-{k}", self.id),
                        title,
                        unit,
                        cur_v,
                        min,
                        max,
                        step,
                        false,
                        move |val, w, a| {
                            if let Some(cb) = &cb {
                                let mut updated = next_bands.clone();
                                if let Some(obj) = updated[0].as_object_mut() {
                                    obj.insert(k.to_string(), serde_json::json!(val));
                                }
                                cb(nid.clone(), "bands".into(), serde_json::Value::Array(updated), w, a);
                            }
                        },
                        pal,
                    ));
                }
            }
            DspNodeKind::ChannelMatrix => {
                let layout = node.params.get("layout").and_then(|v| v.as_str()).unwrap_or("stereo").to_string();
                let open_cm = model.open_dropdown.as_deref() == Some("cm-layout");
                let on_tog_cm = self.actions.on_toggle_dropdown.clone();
                let on_layout = self.actions.on_node_param.clone();
                let nid_l = node.id.clone();
                container = container.child(labeled_select_row(
                    format!("{}-cm-layout", self.id),
                    crate::l(locale, "目标声道布局", "Target channel layout"),
                    crate::l(
                        locale,
                        "定义混音矩阵输出通道映射",
                        "Define mixer matrix output channel mapping",
                    ),
                    layout,
                    vec![
                        SelectOption::new("stereo", crate::l(locale, "立体声 (Stereo 2.0)", "Stereo 2.0")),
                        SelectOption::new("mono", crate::l(locale, "单声道混缩 (Mono)", "Mono downmix")),
                        SelectOption::new("5.1", crate::l(locale, "环绕 5.1", "Surround 5.1")),
                        SelectOption::new("7.1", crate::l(locale, "环绕 7.1", "Surround 7.1")),
                    ],
                    open_cm,
                    false,
                    move |open, w, a| {
                        if let Some(cb) = &on_tog_cm {
                            cb(open.then(|| "cm-layout".into()), w, a);
                        }
                    },
                    move |v, w, a| {
                        if let Some(cb) = &on_layout {
                            cb(nid_l.clone(), "layout".into(), serde_json::json!(v.as_ref()), w, a);
                        }
                    },
                    pal,
                ));
                let mut mat = node
                    .params
                    .get("matrix")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect::<Vec<_>>())
                    .unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0]);
                while mat.len() < 4 {
                    mat.push(0.0);
                }
                for (idx, lbl) in [
                    (0, crate::l(locale, "L → L 增益", "L → L gain")),
                    (1, crate::l(locale, "R → L 串音", "R → L cross")),
                    (2, crate::l(locale, "L → R 串音", "L → R cross")),
                    (3, crate::l(locale, "R → R 增益", "R → R gain")),
                ] {
                    let cb = self.actions.on_node_param.clone();
                    let nid = node.id.clone();
                    let mat_copy = mat.clone();
                    container = container.child(labeled_slider_row(
                        format!("{}-cm-m-{idx}", self.id),
                        lbl,
                        "",
                        mat[idx],
                        -1.0,
                        1.0,
                        0.05,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &cb {
                                let mut next = mat_copy.clone();
                                next[idx] = v;
                                cb(nid.clone(), "matrix".into(), serde_json::json!(next), w, a);
                            }
                        },
                        pal,
                    ));
                }
            }
            DspNodeKind::ChannelStrip => {
                let mut chs = node
                    .params
                    .get("channels")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_else(|| {
                        vec![
                            serde_json::json!({"gainDb": 0.0, "delayMs": 0.0, "polarityInverted": false, "muted": false}),
                            serde_json::json!({"gainDb": 0.0, "delayMs": 0.0, "polarityInverted": false, "muted": false}),
                        ]
                    });
                while chs.len() < 2 {
                    chs.push(serde_json::json!({"gainDb": 0.0, "delayMs": 0.0, "polarityInverted": false, "muted": false}));
                }
                for (idx, ch_lbl) in [
                    (0usize, crate::l(locale, "左声道 (L)", "Left (L)")),
                    (1usize, crate::l(locale, "右声道 (R)", "Right (R)")),
                ] {
                    let gain = chs[idx].get("gainDb").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let delay = chs[idx].get("delayMs").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let pol = chs[idx].get("polarityInverted").and_then(|v| v.as_bool()).unwrap_or(false);
                    let muted_ch = chs[idx].get("muted").and_then(|v| v.as_bool()).unwrap_or(false);
                    let cb_g = self.actions.on_node_param.clone();
                    let cb_d = self.actions.on_node_param.clone();
                    let cb_p = self.actions.on_node_param.clone();
                    let cb_m = self.actions.on_node_param.clone();
                    let nid = node.id.clone();
                    let chs_g = chs.clone();
                    let chs_d = chs.clone();
                    let chs_p = chs.clone();
                    let chs_m = chs.clone();
                    container = container
                        .child(labeled_slider_row(
                            format!("{}-cs-g-{idx}", self.id),
                            format!("{ch_lbl} {}", crate::l(locale, "增益", "Gain")),
                            "dB",
                            gain,
                            -24.0,
                            12.0,
                            0.1,
                            false,
                            move |v, w, a| {
                                if let Some(cb) = &cb_g {
                                    let mut next = chs_g.clone();
                                    if let Some(o) = next[idx].as_object_mut() {
                                        o.insert("gainDb".into(), serde_json::json!(v));
                                    }
                                    cb(nid.clone(), "channels".into(), serde_json::Value::Array(next), w, a);
                                }
                            },
                            pal,
                        ))
                        .child(labeled_slider_row(
                            format!("{}-cs-d-{idx}", self.id),
                            format!("{ch_lbl} {}", crate::l(locale, "延时", "Delay")),
                            "ms",
                            delay,
                            0.0,
                            50.0,
                            0.1,
                            false,
                            {
                                let nid = node.id.clone();
                                move |v, w, a| {
                                    if let Some(cb) = &cb_d {
                                        let mut next = chs_d.clone();
                                        if let Some(o) = next[idx].as_object_mut() {
                                            o.insert("delayMs".into(), serde_json::json!(v));
                                        }
                                        cb(nid.clone(), "channels".into(), serde_json::Value::Array(next), w, a);
                                    }
                                }
                            },
                            pal,
                        ))
                        .child(labeled_switch_row(
                            format!("{}-cs-p-{idx}", self.id),
                            format!("{ch_lbl} {}", crate::l(locale, "反相", "Invert")),
                            crate::l(locale, "反转该声道极性", "Invert channel polarity"),
                            pol,
                            false,
                            {
                                let nid = node.id.clone();
                                move |v, w, a| {
                                    if let Some(cb) = &cb_p {
                                        let mut next = chs_p.clone();
                                        if let Some(o) = next[idx].as_object_mut() {
                                            o.insert("polarityInverted".into(), serde_json::json!(v));
                                        }
                                        cb(nid.clone(), "channels".into(), serde_json::Value::Array(next), w, a);
                                    }
                                }
                            },
                            pal,
                        ))
                        .child(labeled_switch_row(
                            format!("{}-cs-m-{idx}", self.id),
                            format!("{ch_lbl} {}", crate::l(locale, "静音", "Mute")),
                            crate::l(locale, "静音此通道输出", "Mute this channel"),
                            muted_ch,
                            false,
                            {
                                let nid = node.id.clone();
                                move |v, w, a| {
                                    if let Some(cb) = &cb_m {
                                        let mut next = chs_m.clone();
                                        if let Some(o) = next[idx].as_object_mut() {
                                            o.insert("muted".into(), serde_json::json!(v));
                                        }
                                        cb(nid.clone(), "channels".into(), serde_json::Value::Array(next), w, a);
                                    }
                                }
                            },
                            pal,
                        ));
                }
            }
            DspNodeKind::BassManagement => {
                num_param(
                    &mut container,
                    "crossoverHz",
                    crate::l(locale, "分频频率 (Crossover)", "Crossover"),
                    "Hz",
                    80.0,
                    40.0,
                    250.0,
                    2.0,
                );
                num_param(
                    &mut container,
                    "lfeGainDb",
                    crate::l(locale, "低音通道增益 (LFE)", "LFE gain"),
                    "dB",
                    0.0,
                    -12.0,
                    12.0,
                    0.2,
                );
            }
            DspNodeKind::Gate => {
                num_param(
                    &mut container,
                    "thresholdDb",
                    crate::l(locale, "噪声门阈值", "Gate threshold"),
                    "dB",
                    -60.0,
                    -90.0,
                    0.0,
                    0.5,
                );
                num_param(
                    &mut container,
                    "attackMs",
                    crate::l(locale, "开启时间 (Attack)", "Attack"),
                    "ms",
                    2.0,
                    0.1,
                    50.0,
                    0.2,
                );
                num_param(
                    &mut container,
                    "releaseMs",
                    crate::l(locale, "关闭时间 (Release)", "Release"),
                    "ms",
                    120.0,
                    10.0,
                    1000.0,
                    5.0,
                );
            }
            DspNodeKind::Compressor => {
                num_param(
                    &mut container,
                    "thresholdDb",
                    crate::l(locale, "压缩阈值", "Threshold"),
                    "dB",
                    -18.0,
                    -60.0,
                    0.0,
                    0.5,
                );
                num_param(
                    &mut container,
                    "ratio",
                    crate::l(locale, "压缩比 (Ratio)", "Ratio"),
                    ":1",
                    2.0,
                    1.0,
                    20.0,
                    0.2,
                );
                num_param(
                    &mut container,
                    "attackMs",
                    crate::l(locale, "启动时间 (Attack)", "Attack"),
                    "ms",
                    15.0,
                    0.1,
                    100.0,
                    0.5,
                );
                num_param(
                    &mut container,
                    "releaseMs",
                    crate::l(locale, "释放时间 (Release)", "Release"),
                    "ms",
                    180.0,
                    10.0,
                    1000.0,
                    5.0,
                );
                num_param(
                    &mut container,
                    "makeupDb",
                    crate::l(locale, "补偿增益 (Makeup)", "Makeup gain"),
                    "dB",
                    0.0,
                    -12.0,
                    24.0,
                    0.2,
                );
            }
            DspNodeKind::MultibandCompressor => {
                let xover = node
                    .params
                    .get("crossoversHz")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_f64())
                    .unwrap_or(240.0);
                let cb_x = self.actions.on_node_param.clone();
                let nid_x = node.id.clone();
                container = container.child(labeled_slider_row(
                    format!("{}-mbc-xover", self.id),
                    crate::l(locale, "低/高频分频点", "Low/High crossover"),
                    "Hz",
                    xover,
                    60.0,
                    4000.0,
                    10.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &cb_x {
                            cb(nid_x.clone(), "crossoversHz".into(), serde_json::json!([v]), w, a);
                        }
                    },
                    pal,
                ));
                let mut bands = node
                    .params
                    .get("bands")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_else(|| {
                        vec![
                            serde_json::json!({"thresholdDb": -18.0, "ratio": 2.0, "attackMs": 15.0, "releaseMs": 180.0, "makeupDb": 0.0, "enabled": true}),
                            serde_json::json!({"thresholdDb": -18.0, "ratio": 2.0, "attackMs": 15.0, "releaseMs": 180.0, "makeupDb": 0.0, "enabled": true}),
                        ]
                    });
                while bands.len() < 2 {
                    bands.push(serde_json::json!({"thresholdDb": -18.0, "ratio": 2.0, "attackMs": 15.0, "releaseMs": 180.0, "makeupDb": 0.0, "enabled": true}));
                }
                for (b_idx, b_lbl) in [
                    (0usize, crate::l(locale, "低频段", "Low band")),
                    (1usize, crate::l(locale, "中高频段", "Mid/High band")),
                ] {
                    let b_en = bands[b_idx].get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                    let cb_en = self.actions.on_node_param.clone();
                    let nid_en = node.id.clone();
                    let bands_en = bands.clone();
                    container = container.child(labeled_switch_row(
                        format!("{}-mbc-en-{b_idx}", self.id),
                        if locale.is_en() {
                            format!("{b_lbl} enabled")
                        } else {
                            format!("{b_lbl} 启用")
                        },
                        crate::l(locale, "开关该频段的动态压缩", "Toggle dynamics for this band"),
                        b_en,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &cb_en {
                                let mut next = bands_en.clone();
                                if let Some(o) = next[b_idx].as_object_mut() {
                                    o.insert("enabled".into(), serde_json::json!(v));
                                }
                                cb(nid_en.clone(), "bands".into(), serde_json::Value::Array(next), w, a);
                            }
                        },
                        pal,
                    ));
                    for &(k, title, unit, def, min, max, step) in &[
                        ("thresholdDb", crate::l(locale, "阈值", "Threshold"), "dB", -18.0, -60.0, 0.0, 0.5),
                        ("ratio", crate::l(locale, "比率", "Ratio"), ":1", 2.0, 1.0, 20.0, 0.2),
                        ("makeupDb", crate::l(locale, "补偿增益", "Makeup"), "dB", 0.0, -12.0, 24.0, 0.2),
                    ] {
                        let cur = bands[b_idx].get(k).and_then(|v| v.as_f64()).unwrap_or(def);
                        let cb_p = self.actions.on_node_param.clone();
                        let nid_p = node.id.clone();
                        let bands_p = bands.clone();
                        container = container.child(labeled_slider_row(
                            format!("{}-mbc-{b_idx}-{k}", self.id),
                            format!("{b_lbl} {title}"),
                            unit,
                            cur,
                            min,
                            max,
                            step,
                            false,
                            move |v, w, a| {
                                if let Some(cb) = &cb_p {
                                    let mut next = bands_p.clone();
                                    if let Some(o) = next[b_idx].as_object_mut() {
                                        o.insert(k.into(), serde_json::json!(v));
                                    }
                                    cb(nid_p.clone(), "bands".into(), serde_json::Value::Array(next), w, a);
                                }
                            },
                            pal,
                        ));
                    }
                }
            }
            DspNodeKind::LoudnessContour => {
                num_param(
                    &mut container,
                    "amount",
                    crate::l(locale, "等响度补偿强度", "Contour amount"),
                    "",
                    0.0,
                    0.0,
                    1.0,
                    0.02,
                );
                num_param(
                    &mut container,
                    "referenceVolume",
                    crate::l(locale, "参考听音音量", "Reference volume"),
                    "",
                    0.75,
                    0.1,
                    1.0,
                    0.02,
                );
            }
            DspNodeKind::TruePeakLimiter => {
                num_param(
                    &mut container,
                    "ceilingDb",
                    crate::l(locale, "真峰值上限 (Ceiling)", "True-peak ceiling"),
                    "dBTP",
                    -0.1,
                    -6.0,
                    0.0,
                    0.05,
                );
                num_param(
                    &mut container,
                    "attackMs",
                    crate::l(locale, "启动时间", "Attack"),
                    "ms",
                    0.2,
                    0.05,
                    20.0,
                    0.05,
                );
                num_param(
                    &mut container,
                    "releaseMs",
                    crate::l(locale, "释放时间", "Release"),
                    "ms",
                    80.0,
                    10.0,
                    500.0,
                    5.0,
                );
                num_param(
                    &mut container,
                    "lookaheadMs",
                    crate::l(locale, "前瞻窗口 (Lookahead)", "Lookahead"),
                    "ms",
                    1.0,
                    0.0,
                    10.0,
                    0.2,
                );
            }
            DspNodeKind::NativePlugin => {
                let lib_path = node
                    .params
                    .get("libraryPath")
                    .and_then(|v| v.as_str())
                    .unwrap_or_else(|| crate::l(locale, "未加载", "Not loaded"))
                    .to_string();
                let plug_id = node.params.get("pluginId").and_then(|v| v.as_str()).unwrap_or("default").to_string();
                container = container
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!("Library: {lib_path} · Plugin ID: {plug_id}")
                                    } else {
                                        format!("扩展库：{lib_path} · 插件 ID：{plug_id}")
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-nat-lib", self.id),
                                    crate::l(locale, "前往资料库管理", "Manage in Library"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click({
                                        let cb = self.actions.on_select_tab.clone();
                                        move |_, w, a| {
                                            if let Some(cb) = &cb {
                                                cb(AudioWorkspaceTab::Library, w, a);
                                            }
                                        }
                                    }),
                            ),
                    );
                num_param(
                    &mut container,
                    "wet",
                    crate::l(locale, "混合比例 (Wet)", "Wet mix"),
                    "",
                    1.0,
                    0.0,
                    1.0,
                    0.01,
                );
                num_param(
                    &mut container,
                    "gainDb",
                    crate::l(locale, "输出增益", "Output gain"),
                    "dB",
                    0.0,
                    -24.0,
                    24.0,
                    0.2,
                );
            }
            DspNodeKind::Meter => {
                let target_lufs = node.params.get("targetLufs").and_then(|v| v.as_f64()).unwrap_or(-14.0);
                let cb_t = self.actions.on_number_param.clone();
                let nid_t = node.id.clone();
                container = container
                    .child(labeled_slider_row(
                        format!("{}-meter-target", self.id),
                        crate::l(locale, "参考目标响度", "Target loudness"),
                        "LUFS",
                        target_lufs,
                        -23.0,
                        0.0,
                        0.5,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &cb_t {
                                cb(nid_t.clone(), "targetLufs".into(), v, w, a);
                            }
                        },
                        pal,
                    ))
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(if locale.is_en() {
                                format!(
                                    "Integrated: {} · Momentary: {} · True Peak: {}",
                                    model.overview.lufs_integrated.map(|v| format!("{v:.1} LUFS")).unwrap_or_else(|| "—".into()),
                                    model.overview.lufs_momentary.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                    model.overview.true_peak_db.map(|v| format!("{v:.2} dBTP")).unwrap_or_else(|| "—".into()),
                                )
                            } else {
                                format!(
                                    "综合: {} · 瞬时: {} · 真峰值: {}",
                                    model.overview.lufs_integrated.map(|v| format!("{v:.1} LUFS")).unwrap_or_else(|| "—".into()),
                                    model.overview.lufs_momentary.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                    model.overview.true_peak_db.map(|v| format!("{v:.2} dBTP")).unwrap_or_else(|| "—".into()),
                                )
                            })
                            .child(
                                BohrButton::new(
                                    format!("{}-meter-ov", self.id),
                                    crate::l(locale, "查看总览仪表", "Open Overview"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click({
                                        let cb = self.actions.on_select_tab.clone();
                                        move |_, w, a| {
                                            if let Some(cb) = &cb {
                                                cb(AudioWorkspaceTab::Overview, w, a);
                                            }
                                        }
                                    }),
                            ),
                    );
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
                let selected_entry = model.vst3_catalog.iter().find(|e| e.catalog_id == selected_id);
                let nid_assign = node.id.clone();
                let on_assign = self.actions.on_assign_vst3.clone();
                let on_tog_drop = self.actions.on_toggle_dropdown.clone();
                let open = model.open_dropdown.as_deref() == Some("vst3-slot");
                let state_assets: Vec<SelectOption> = model
                    .assets
                    .iter()
                    .filter(|a| matches!(a.kind.as_str(), "vst3Preset" | "vst3State"))
                    .map(|a| SelectOption::new(a.id.clone(), format!("{} ({})", a.name, a.kind)))
                    .collect();
                let open_state_drop = model.open_dropdown.as_deref() == Some("vst3-state-asset");
                let on_tog_state_drop = self.actions.on_toggle_dropdown.clone();
                let on_vst3_op_state = self.actions.on_vst3_op.clone();
                let nid_state = node.id.clone();

                container = container
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                BohrSelect::new(format!("{}-vst3-sel", self.id), selected_id.clone(), opts)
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
                                BohrButton::new(
                                    format!("{}-vst3-scan", self.id),
                                    crate::l(locale, "扫描插件", "Scan plugins"),
                                )
                                    .variant(BohrButtonVariant::Secondary)
                                    .size(BohrButtonSize::Sm)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_scan {
                                            cb(w, a);
                                        }
                                    }),
                            ),
                    )
                    .when_some(selected_entry.cloned(), |el, entry| {
                        let on_unq = self.actions.on_vst3_op.clone();
                        let on_en_p = self.actions.on_vst3_op.clone();
                        let cid_u = entry.catalog_id.clone();
                        let cid_e = entry.catalog_id.clone();
                        let is_q = entry.quarantined || entry.status == "quarantined";
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .p(px(8.0))
                                .rounded(px(7.0))
                                .bg(subtle_bg)
                                .border_1()
                                .border_color(if is_q { rgb(0xf59e0b) } else { border_c })
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(if is_q { rgb(0xfbbf24) } else { muted })
                                        .child(if locale.is_en() {
                                            format!("{} · Status: {}", entry.path, entry.status)
                                        } else {
                                            format!("{} · 状态: {}", entry.path, entry.status)
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when(is_q, |b| {
                                            b.child(
                                                BohrButton::new(
                                                    format!("{}-vst3-unq", self.id),
                                                    crate::l(locale, "解除隔离", "Unquarantine"),
                                                )
                                                    .size(BohrButtonSize::Sm)
                                                    .variant(BohrButtonVariant::Secondary)
                                                    .on_click(move |_, w, a| {
                                                        if let Some(cb) = &on_unq {
                                                            cb(DspVst3Op::Unquarantine(cid_u.clone()), w, a);
                                                        }
                                                    }),
                                            )
                                        })
                                        .child(
                                            BohrButton::new(
                                                format!("{}-vst3-tog-en", self.id),
                                                if entry.enabled {
                                                    crate::l(locale, "禁用插件", "Disable")
                                                } else {
                                                    crate::l(locale, "启用插件", "Enable")
                                                },
                                            )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Secondary)
                                            .on_click(move |_, w, a| {
                                                if let Some(cb) = &on_en_p {
                                                    cb(DspVst3Op::SetPluginEnabled(cid_e.clone(), !entry.enabled), w, a);
                                                }
                                            }),
                                        ),
                                ),
                        )
                    })
                    .when(!state_assets.is_empty(), |el| {
                        el.child(labeled_select_row(
                            format!("{}-vst3-state-sel", self.id),
                            crate::l(locale, "VST3 预设 / 状态文件", "VST3 preset / state"),
                            crate::l(
                                locale,
                                "绑定资料库中的 .vstpreset / state 状态资产",
                                "Bind a .vstpreset / state asset from the library",
                            ),
                            node.vst3_state_asset_id.clone().unwrap_or_default(),
                            state_assets,
                            open_state_drop,
                            false,
                            move |open, w, a| {
                                if let Some(cb) = &on_tog_state_drop {
                                    cb(open.then(|| "vst3-state-asset".into()), w, a);
                                }
                            },
                            move |val, w, a| {
                                if let Some(cb) = &on_vst3_op_state {
                                    cb(DspVst3Op::AssignStateAsset(nid_state.clone(), Some(val.to_string())), w, a);
                                }
                            },
                            pal,
                        ))
                    })
                    .child({
                        let editor_state = vst3_editor_button_state_for(model, node, locale);
                        let on_open_gui = self.actions.on_open_vst3_editor.clone();
                        let on_close_gui = self.actions.on_close_vst3_editor.clone();
                        let nid_open = node.id.clone();
                        let nid_close = node.id.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        BohrButton::new(
                                            format!("{}-vst3-open-gui", self.id),
                                            editor_state.label,
                                        )
                                        .size(BohrButtonSize::Sm)
                                        .variant(if editor_state.is_open {
                                            BohrButtonVariant::Secondary
                                        } else {
                                            BohrButtonVariant::Primary
                                        })
                                        .disabled(!editor_state.enabled)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_open_gui {
                                                cb(nid_open.clone(), w, a);
                                            }
                                        }),
                                    )
                                    .when(editor_state.is_open, |el| {
                                        el.child(
                                            BohrButton::new(
                                                format!("{}-vst3-close-gui", self.id),
                                                crate::l(locale, "关闭界面", "Close UI"),
                                            )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Ghost)
                                            .on_click(move |_, w, a| {
                                                if let Some(cb) = &on_close_gui {
                                                    cb(nid_close.clone(), w, a);
                                                }
                                            }),
                                        )
                                    }),
                            )
                            .when_some(editor_state.hint, |el, hint| {
                                el.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .child(hint),
                                )
                            })
                    })
                    .child(self.render_vst3_parameters(node, pal, locale));
            }
            DspNodeKind::Equalizer => {
                let on_jump_eq = self.actions.on_select_tab.clone();
                container = container.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(12.0)).text_color(muted).child(if locale.is_en() {
                            format!(
                                "{} bands configured ({} mode)",
                                model.eq_bands.len(),
                                match model.eq_mode {
                                    EqMode::Graphic => "Graphic",
                                    EqMode::Parametric => "Parametric",
                                }
                            )
                        } else {
                            format!(
                                "当前已配置 {} 个频段 ({} 模式)",
                                model.eq_bands.len(),
                                match model.eq_mode {
                                    EqMode::Graphic => "图形",
                                    EqMode::Parametric => "参数",
                                }
                            )
                        }))
                        .child(
                            BohrButton::new(
                                format!("{}-jump-eq", self.id),
                                crate::l(locale, "前往均衡器标签", "Open Equalizer tab"),
                            )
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
        }
        let show_raw = model.open_dropdown.as_deref() == Some("rack-raw");
        let cb = self.actions.on_toggle_dropdown.clone();
        container
            .child(
                BohrButton::new(
                    "rack-raw-params",
                    if show_raw {
                        crate::l(locale, "▾  原始配置 · JSON", "▾  Raw config · JSON")
                    } else {
                        crate::l(locale, "▸  原始配置 · JSON", "▸  Raw config · JSON")
                    },
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &cb {
                        cb((!show_raw).then(|| "rack-raw".into()), w, cx)
                    }
                }),
            )
            .when(show_raw, |el| {
                el.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(serde_json::Value::Object(node.params.clone()).to_string()),
                )
            })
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
                    .child(if model.dirty {
                        crate::l(
                            locale,
                            "未保存更改，当前引擎仍使用上一次确认的效果链。",
                            "Unsaved changes; the engine still uses the last applied chain.",
                        )
                    } else if model.direct_mode
                        || !model.dsp_enabled
                        || !node.enabled
                        || node.bypassed
                    {
                        crate::l(locale, "当前处理器已旁路。", "This processor is bypassed.")
                    } else if node.active {
                        crate::l(locale, "当前处理器已生效。", "This processor is active.")
                    } else {
                        crate::l(locale, "当前处理器尚未激活。", "This processor is inactive.")
                    }),
            )
    }

    fn render_scene_rules_inspector(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let model = &self.model;
        let Some(scene) = model.scenes.iter().find(|s| s.id == model.selected_scene_id) else {
            return div().child(section_heading(
                crate::l(locale, "场景规则", "Scene Rules"),
                crate::l(locale, "未选中场景", "No scene selected"),
                pal,
            ));
        };
        let sid = scene.id.clone();
        let rules = &scene.rules;
        let on_scene = self.actions.on_scene_op.clone();
        let on_tog_drop = self.actions.on_toggle_dropdown.clone();

        let scene_display_name = if locale.is_en() && scene.name == "默认桌面声学场景" {
            "Default Acoustic Scene"
        } else {
            scene.name.as_str()
        };
        let mut container = div().flex().flex_col().gap(px(12.0));
        container = container
            .child(section_heading(
                if locale.is_en() {
                    format!("Auto-Match Rules · {scene_display_name}")
                } else {
                    format!("场景自动匹配规则 · {scene_display_name}")
                },
                crate::l(
                    locale,
                    "当满足以下条件且未被其他场景固定时，按优先级自动应用本场景",
                    "Automatically activates by priority when conditions match and no other scene is pinned",
                ),
                pal,
            ))
            .child(labeled_switch_row(
                format!("{}-sr-enabled", self.id),
                crate::l(locale, "参与自动场景匹配", "Include in auto-matching"),
                crate::l(
                    locale,
                    "关闭后此场景仅能通过手动切换或固定生效",
                    "When off, this scene can only be activated manually or by pinning",
                ),
                scene.enabled,
                false,
                {
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    move |v, w, a| {
                        if let Some(cb) = &cb {
                            cb(DspSceneOp::ToggleEnabled(sid.clone(), v), w, a);
                        }
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-sr-prio", self.id),
                crate::l(locale, "场景匹配优先级", "Scene priority"),
                "",
                scene.priority as f64,
                -10.0,
                100.0,
                1.0,
                false,
                {
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    move |v, w, a| {
                        if let Some(cb) = &cb {
                            cb(DspSceneOp::SetPriority(sid.clone(), v.round() as i32), w, a);
                        }
                    }
                },
                pal,
            ))
            .child({
                let cb = on_scene.clone();
                let sid = sid.clone();
                let base = rules.clone();
                let dev_val = rules.effective_device_ids().join(", ");
                let input_cb_base = base.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(crate::l(
                                locale,
                                "输出设备匹配 (deviceIds)",
                                "Output device match (deviceIds)",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "多个设备 ID 请用英文逗号分隔，留空表示任意设备",
                                "Separate multiple device IDs with commas; leave blank for any device",
                            )),
                    )
                    .child(
                        BohrInput::new(format!("{}-sr-devices", self.id), dev_val)
                            .placeholder(crate::l(
                                locale,
                                "例如: wasapi-main, usb-dac-1",
                                "e.g. wasapi-main, usb-dac-1",
                            ))
                            .on_change({
                                let cb = cb.clone();
                                let sid = sid.clone();
                                move |v, w, a| {
                                    if let Some(cb) = &cb {
                                        let mut next = input_cb_base.clone();
                                        let ids: Vec<String> = v
                                            .split(',')
                                            .map(|s| s.trim().to_string())
                                            .filter(|s| !s.is_empty())
                                            .collect();
                                        next.device_match = ids.first().cloned();
                                        next.device_ids = ids;
                                        cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                    }
                                }
                            }),
                    )
            })
            .child({
                let selected = rules.effective_backends();
                let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
                chips = chips.child(
                    BohrButton::new(
                        format!("{}-sr-backend-any", self.id),
                        crate::l(locale, "任意后端", "Any backend"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(if selected.is_empty() { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                        .on_click({
                            let cb = on_scene.clone();
                            let sid = sid.clone();
                            let base = rules.clone();
                            move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    next.backends.clear();
                                    next.backend_match = None;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }
                        }),
                );
                for (val, label) in [
                    ("wasapi", "WASAPI"),
                    ("asio", "ASIO"),
                    (
                        "wasapi-exclusive",
                        crate::l(locale, "WASAPI 独占", "WASAPI Exclusive"),
                    ),
                ] {
                    let active = selected.iter().any(|s| s.eq_ignore_ascii_case(val));
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    let base = rules.clone();
                    chips = chips.child(
                        BohrButton::new(format!("{}-sr-backend-{}", self.id, val), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    let mut list = next.effective_backends();
                                    if let Some(pos) = list.iter().position(|s| s.eq_ignore_ascii_case(val)) {
                                        list.remove(pos);
                                    } else {
                                        list.push(val.to_string());
                                    }
                                    next.backend_match = list.first().cloned();
                                    next.backends = list;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(crate::l(
                                locale,
                                "输出后端匹配 (可多选)",
                                "Output backend match (multi-select)",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "限定仅在特定音频驱动架构下激活，支持多后端同时勾选",
                                "Restrict activation to specific audio driver backends",
                            )),
                    )
                    .child(chips)
            })
            .child({
                let selected = rules.effective_channel_layouts();
                let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
                chips = chips.child(
                    BohrButton::new(
                        format!("{}-sr-layout-any", self.id),
                        crate::l(locale, "任意声道", "Any layout"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(if selected.is_empty() { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                        .on_click({
                            let cb = on_scene.clone();
                            let sid = sid.clone();
                            let base = rules.clone();
                            move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    next.channel_layouts.clear();
                                    next.layout_match = None;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }
                        }),
                );
                for (val, label) in [("mono", "Mono"), ("stereo", "Stereo"), ("5.1", "5.1"), ("7.1", "7.1")] {
                    let active = selected.iter().any(|s| s.eq_ignore_ascii_case(val));
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    let base = rules.clone();
                    chips = chips.child(
                        BohrButton::new(format!("{}-sr-layout-{}", self.id, val), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    let mut list = next.effective_channel_layouts();
                                    if let Some(pos) = list.iter().position(|s| s.eq_ignore_ascii_case(val)) {
                                        list.remove(pos);
                                    } else {
                                        list.push(val.to_string());
                                    }
                                    next.layout_match = list.first().cloned();
                                    next.channel_layouts = list;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(crate::l(
                                locale,
                                "声道布局匹配 (可多选)",
                                "Channel layout match (multi-select)",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "按曲目输入声道数量自动切换场景",
                                "Switch scene based on track input channel layout",
                            )),
                    )
                    .child(chips)
            })
            .child({
                let selected = rules.effective_source_kinds();
                let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
                chips = chips.child(
                    BohrButton::new(
                        format!("{}-sr-kind-any", self.id),
                        crate::l(locale, "任意格式", "Any format"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(if selected.is_empty() { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                        .on_click({
                            let cb = on_scene.clone();
                            let sid = sid.clone();
                            let base = rules.clone();
                            move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    next.source_kinds.clear();
                                    next.source_kind = None;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }
                        }),
                );
                for (val, label) in [("pcm", "PCM"), ("dsd", "DSD")] {
                    let active = selected.iter().any(|s| s.eq_ignore_ascii_case(val));
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    let base = rules.clone();
                    chips = chips.child(
                        BohrButton::new(format!("{}-sr-kind-{}", self.id, val), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    let mut list = next.effective_source_kinds();
                                    if let Some(pos) = list.iter().position(|s| s.eq_ignore_ascii_case(val)) {
                                        list.remove(pos);
                                    } else {
                                        list.push(val.to_string());
                                    }
                                    next.source_kind = list.first().cloned();
                                    next.source_kinds = list;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(crate::l(
                                locale,
                                "音频信号格式 (可多选)",
                                "Signal format match (multi-select)",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "区分 PCM 与 DSD 直通/转换内容",
                                "Distinguish between PCM and DSD content",
                            )),
                    )
                    .child(chips)
            })
            .child(labeled_select_row(
                format!("{}-sr-minrate", self.id),
                crate::l(locale, "最低采样率", "Minimum sample rate"),
                crate::l(
                    locale,
                    "曲目采样率不低于该阈值时触发",
                    "Matches when track sample rate is at or above this value",
                ),
                rules.min_sample_rate_hz.map(|n| n.to_string()).unwrap_or_default(),
                vec![
                    SelectOption::new("", crate::l(locale, "不限", "No limit")),
                    SelectOption::new("44100", "44.1 kHz"),
                    SelectOption::new("48000", "48 kHz"),
                    SelectOption::new("88200", "88.2 kHz"),
                    SelectOption::new("96000", "96 kHz"),
                    SelectOption::new("192000", "192 kHz"),
                ],
                model.open_dropdown.as_deref() == Some("sr-minrate"),
                false,
                {
                    let on_tog = on_tog_drop.clone();
                    move |open, w, a| {
                        if let Some(cb) = &on_tog {
                            cb(open.then(|| "sr-minrate".into()), w, a);
                        }
                    }
                },
                {
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    let base = rules.clone();
                    move |v, w, a| {
                        if let Some(cb) = &cb {
                            let mut next = base.clone();
                            next.min_sample_rate_hz = v.parse().ok();
                            cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                        }
                    }
                },
                pal,
            ))
            .child(labeled_select_row(
                format!("{}-sr-maxrate", self.id),
                crate::l(locale, "最高采样率", "Maximum sample rate"),
                crate::l(
                    locale,
                    "曲目采样率不超过该阈值时触发",
                    "Matches when track sample rate is at or below this value",
                ),
                rules.max_sample_rate_hz.map(|n| n.to_string()).unwrap_or_default(),
                vec![
                    SelectOption::new("", crate::l(locale, "不限", "No limit")),
                    SelectOption::new("48000", "48 kHz"),
                    SelectOption::new("96000", "96 kHz"),
                    SelectOption::new("192000", "192 kHz"),
                    SelectOption::new("384000", "384 kHz"),
                ],
                model.open_dropdown.as_deref() == Some("sr-maxrate"),
                false,
                move |open, w, a| {
                    if let Some(cb) = &on_tog_drop {
                        cb(open.then(|| "sr-maxrate".into()), w, a);
                    }
                },
                {
                    let cb = on_scene;
                    let base = rules.clone();
                    move |v, w, a| {
                        if let Some(cb) = &cb {
                            let mut next = base.clone();
                            next.max_sample_rate_hz = v.parse().ok();
                            cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                        }
                    }
                },
                pal,
            ));
        container
    }

    fn render_vst3_parameters(
        &self,
        node: &DspNodeView,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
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
                        BohrButton::new(
                            format!("{}-vst3-prev", self.id),
                            crate::l(locale, "上一页", "Previous"),
                        )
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
                            .child(if locale.is_en() {
                                format!(
                                    "{} / {} · {} params",
                                    page + 1,
                                    page_count,
                                    visible.len()
                                )
                            } else {
                                format!(
                                    "{} / {} · {} 个参数",
                                    page + 1,
                                    page_count,
                                    visible.len()
                                )
                            }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-vst3-next", self.id),
                            crate::l(locale, "下一页", "Next"),
                        )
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
        let locale = crate::ActiveLocaleState::current(cx);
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
        let on_tog_aud = self.actions.on_toggle_audition.clone();
        let on_tog_drop = self.actions.on_toggle_dropdown.clone();
        let on_eq_op = self.actions.on_eq_op.clone();

        let eq_ui = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-eq-ui", self.id))),
            cx,
            |_, _| EqUiLocalState::default(),
        );
        if !model.eq_last_created_id.is_empty() && eq_ui.read(cx).seen_created_id!=model.eq_last_created_id{
            eq_ui.update(cx,|st,_|{st.seen_created_id=model.eq_last_created_id.clone();st.preset_draft_name.clear();st.saving_preset=false;});
        }
        let eq_ui_snap = eq_ui.read(cx).clone();
        let is_ab_active = model.audition.active;
        let show_preset_menu = model.open_dropdown.as_deref() == Some("eq-preset");

        let next_preset_id = model
            .eq_presets
            .iter()
            .position(|p| p.id == model.active_eq_preset_id)
            .map(|i| (i + 1) % model.eq_presets.len().max(1))
            .and_then(|i| model.eq_presets.get(i))
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "flat".into());
        let active_preset_label = model
            .eq_presets
            .iter()
            .find(|p| p.id == model.active_eq_preset_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| crate::l(locale, "选择预设", "Select preset").into());

        // Toolbar (`[图形 | 参数]  ↺ ↻  A B A → B  [选择预设 v] [○ 自动增益补偿] [重置] [另存为]` + right `[已关闭/已开启 switch]`)
        let band_count = || {
                        let count = model.eq_bands.len();
                        let on_10 = self.actions.on_set_eq_band_count.clone();
                        let on_32 = self.actions.on_set_eq_band_count.clone();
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
                                        "{}-eq-10b",
                                        self.id
                                    ))))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if count <= 10 { rgba(0xffffff16) } else { rgba(0x00000000) })
                                    .text_size(px(11.0))
                                    .text_color(if count <= 10 { ink } else { muted })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_10 {
                                            cb(10, w, a);
                                        }
                                    })
                                    .child(crate::l(locale, "10 段", "10-Band")),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-eq-32b",
                                        self.id
                                    ))))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if count > 10 { rgba(0xffffff16) } else { rgba(0x00000000) })
                                    .text_size(px(11.0))
                                    .text_color(if count > 10 { ink } else { muted })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_32 {
                                            cb(32, w, a);
                                        }
                                    })
                                    .child(crate::l(locale, "32 段", "32-Band")),
                            )
                    };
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
            .when(self.embedded_console, |d| d.p_0().pb(px(20.)).mb(px(24.)).rounded_none()
                .bg(gpui::Hsla::transparent_black()).border_0().border_b_1().border_color(border_c))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .when(self.embedded_console, |d| d.w_full().flex_wrap().gap(px(12.)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .p(px(2.0))
                            .rounded(px(7.0))
                            .bg(rgba(0xffffff08))
                            .border_1()
                            .border_color(border_c)
                            .when(self.embedded_console, |d| d.hidden())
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
                                    .child(crate::l(locale, "图形", "Graphic")),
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
                                    .child(crate::l(locale, "参数", "Parametric")),
                            ),
                    )
                    .when(!self.embedded_console, |d| d.child(band_count()))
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
                    .child({
                        let active_a = !model.audition.active
                            || model.audition.branch == AuditionBranchView::RawA;
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ab-a",
                                self.id
                            ))))
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(if active_a { rgba(0x2563eb26) } else { rgba(0x00000000) })
                            .text_size(px(11.5))
                            .font_weight(if active_a { FontWeight::BOLD } else { FontWeight::NORMAL })
                            .text_color(if active_a { rgb(0x60a5fa) } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ab_a {
                                    cb(AuditionBranchView::RawA, w, a);
                                }
                            })
                            .child("A")
                    })
                    .child({
                        let active_b = model.audition.active
                            && model.audition.branch == AuditionBranchView::ProcessedB;
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ab-b",
                                self.id
                            ))))
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(if active_b { rgba(0x2563eb26) } else { rgba(0x00000000) })
                            .text_size(px(11.5))
                            .font_weight(if active_b { FontWeight::BOLD } else { FontWeight::NORMAL })
                            .text_color(if active_b { rgb(0x60a5fa) } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ab_b {
                                    cb(AuditionBranchView::ProcessedB, w, a);
                                }
                            })
                            .child("B")
                    })
                    .child({
                        let on_tog_aud = on_tog_aud.clone();
                        let audit_id = format!("{}-eq-ab-tog", self.id);
                        let aud_alias = format!("{}-eq-audition", self.id);
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(aud_alias.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(if is_ab_active { rgba(0x3b82f628) } else { rgba(0x00000000) })
                            .text_size(px(11.5))
                            .text_color(if is_ab_active { rgb(0x60a5fa) } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                let next_on = !is_ab_active;
                                if let Some(cb) = &on_tog_aud {
                                    cb(next_on, w, a);
                                }
                            })
                            .child("A → B")
                    })
                    .child({
                        let on_tog_drop = on_tog_drop.clone();
                        let on_pre_cycle = on_pre_cycle.clone();
                        let audit_id = format!("{}-eq-preset", self.id);
                        let id_rec = audit_id.clone();
                        let label = if self.embedded_console || model.active_eq_preset_id.is_empty() {
                            crate::l(locale, "选择预设  ⌄", "Select preset  ⌄").to_string()
                        } else {
                            format!("{active_preset_label}  ⌄")
                        };
                        div().flex().flex_col().child(div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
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
                                if let Some(cb) = &on_tog_drop {
                                    cb((!show_preset_menu).then(|| "eq-preset".into()), w, a);
                                } else if let Some(cb) = &on_pre_cycle {
                                    cb(next_preset_id.clone(), w, a);
                                }
                            })
                            .child(label)).when(show_preset_menu, |el|el.child(self.render_eq_catalog(&eq_ui, &eq_ui_snap, panel_bg, border_c, locale)))
                    })
                    .when(self.embedded_console, |d| {
                        let cb=self.actions.on_set_eq_mode.clone();
                        d.child(
                            BohrButton::new(
                                "rhine-eq-advanced",
                                crate::l(locale, "高级设置", "Advanced"),
                            )
                            .size(BohrButtonSize::Sm)
                            .on_click(move|_,w,cx|{ if let Some(cb)=&cb {cb(EqMode::Parametric,w,cx)} }),
                        )
                    })
                    .child({
                        
                        let on_eq_op = on_eq_op.clone();
                        let is_auto = model.eq_auto_preamp;
                        let audit_id = format!("{}-eq-auto-preamp", self.id);
                        let id_rec = audit_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(if is_auto { rgba(0x2563eb26) } else { pill_bg })
                            .border_1()
                            .border_color(if is_auto { rgba(0x3b82f688) } else { rgba(0x3b82f630) })
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(if is_auto { rgb(0x60a5fa) } else { ink })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                let next = !is_auto;
                                if let Some(cb) = &on_eq_op {
                                    cb(DspEqOp::ToggleAutoPreamp(next), w, a);
                                }
                            })
                            .child(if is_auto {
                                crate::l(locale, "●  自动增益补偿", "●  Auto Preamp")
                            } else {
                                crate::l(locale, "○  自动增益补偿", "○  Auto Preamp")
                            })
                    })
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
                            .child(crate::l(locale, "重置", "Reset")),
                    )
                    .child({
                        let eq_save = eq_ui.clone();
                        let saving = eq_ui_snap.saving_preset;
                        let audit_id = format!("{}-eq-save-as", self.id);
                        let id_rec = audit_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(if saving { rgba(0x2563eb26) } else { pill_bg })
                            .border_1()
                            .border_color(rgba(0x3b82f630))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, a| {
                                eq_save.update(a, |st, cx| {
                                    st.saving_preset = !st.saving_preset;
                                    if st.saving_preset && st.preset_draft_name.is_empty() {
                                        st.preset_draft_name.clear();
                                    }
                                    cx.notify();
                                });
                            })
                            .child(crate::l(locale, "另存为", "Save as"))
                    }),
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
                    .when(self.embedded_console, |d| d.hidden())
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(if model.eq_enabled { ink } else { muted })
                            .child(if model.eq_enabled {
                                crate::l(locale, "已开启", "On")
                            } else {
                                crate::l(locale, "已关闭", "Off")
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

        // EqualizerPage's graph surface follows html[data-theme], while its
        // response color inherits the terminal accent. The two tones can differ.
        let mut graph_palette = *pal;
        if self.embedded_console && let Some(confirmed) = crate::ActiveThemeState::try_global(cx) {
            graph_palette.is_dark = confirmed.palette.is_dark;
            graph_palette.card_bg = confirmed.palette.card_bg;
            graph_palette.card_border = confirmed.palette.card_border;
        }
        let curve_card = self.render_eq_curve_canvas(window, cx, &graph_palette);
        let bottom_panel = self.render_graphic_fader_bank(&graph_palette);

        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .when(self.embedded_console, |d| d.px_0().gap(px(30.)).text_color(pal.fg))
            .child(toolbar)
            
            .when(eq_ui_snap.saving_preset, |this| {
                let eq_in = eq_ui.clone();
                let eq_btn = eq_ui.clone();
                let eq_cancel = eq_ui.clone();
                let on_save_cb = self.actions.on_eq_op.clone();
                this.child(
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
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .child(
                                    BohrInput::new(
                                        format!("{}-eq-save-input", self.id),
                                        eq_ui_snap.preset_draft_name.clone(),
                                    )
                                    .placeholder(crate::l(locale, "输入预设名称", "Enter preset name"))
                                    .on_change(move |v, _, a| {
                                        eq_in.update(a, |st, cx| {
                                            st.preset_draft_name = v;
                                            cx.notify();
                                        });
                                    }),
                                ),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-eq-save-confirm", self.id),
                                crate::l(locale, "保存预设", "Save preset"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Primary)
                                .on_click(move |_, w, a| {
                                    let name = eq_btn.read(a).preset_draft_name.trim().to_string();
                                    if let Some(cb) = &on_save_cb
                                    {
                                        cb(DspEqOp::SavePreset(name), w, a);
                                    }
                                    eq_btn.update(a, |st, cx| {
                                        st.saving_preset = false;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-eq-save-cancel", self.id),
                                crate::l(locale, "取消", "Cancel"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Ghost)
                                .on_click(move |_, _, a| {
                                    eq_cancel.update(a, |st, cx| {
                                        st.saving_preset = false;
                                        cx.notify();
                                    });
                                }),
                        ),
                )
            })
            .when(self.embedded_console, |d| {
                d.child(self.console_graphic_header(pal, locale))
                    .child(self.render_opra_browser(pal, locale, window, cx))
            })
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
                    .when(self.embedded_console, |d| d.bg(graph_palette.card_bg)
                        .border_color(graph_palette.card_border).rounded(px(16.)))
                    .child(curve_card)
                    .when(self.embedded_console, |d| d.child(band_count()))
                    .child(bottom_panel),
            );
        if self.embedded_console { self.console_graphic_frame(body,window,cx,pal) } else { body }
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

    fn paint_eq_response_curve(
        win: &mut Window,
        bounds: Bounds<Pixels>,
        points: &[EqResponsePoint],
        min_db: f64,
        max_db: f64,
        stroke_px: f32,
        color: gpui::Hsla,
        dashed: bool,
    ) {
        if points.len() < 2 {
            return;
        }
        let width = f32::from(bounds.size.width).max(1.0);
        let height = f32::from(bounds.size.height).max(1.0);
        let mut pb = PathBuilder::stroke(px(stroke_px));
        if dashed {
            pb = pb.dash_array(&[px(5.0), px(4.0)]);
        }
        for (i, pt) in points.iter().enumerate() {
            let x = bounds.origin.x + px(width * freq_to_log_ratio(pt.frequency) as f32);
            let y = bounds.origin.y
                + px(height * (1.0 - gain_to_unit_ratio(pt.db, min_db, max_db) as f32));
            let p = point(x, y);
            if i == 0 {
                pb.move_to(p);
            } else {
                pb.line_to(p);
            }
        }
        if let Ok(path) = pb.build() {
            win.paint_path(path, color);
        }
    }

    fn paint_fft_spectrum_curve(
        win: &mut Window,
        bounds: Bounds<Pixels>,
        bins: &[f64],
        sample_rate_hz: f64,
        stroke_px: f32,
        color: gpui::Hsla,
    ) {
        if bins.len() < 2 {
            return;
        }
        let w = f32::from(bounds.size.width).max(1.0);
        let h = f32::from(bounds.size.height).max(1.0);
        let nyquist = (sample_rate_hz * 0.5).max(EQ_MAX_FREQ_HZ);
        let mut pb = PathBuilder::stroke(px(stroke_px));
        let mut started = false;
        for (idx, &db) in bins.iter().enumerate() {
            let freq = (idx as f64 / (bins.len() - 1) as f64) * nyquist;
            if freq < EQ_MIN_FREQ_HZ {
                continue;
            }
            let x_r = freq_to_log_ratio(freq.min(EQ_MAX_FREQ_HZ)) as f32;
            let y_r = ((-db.clamp(-90.0, 0.0)) / 90.0) as f32;
            let pt = point(bounds.origin.x + px(w * x_r), bounds.origin.y + px(h * y_r));
            if !started {
                pb.move_to(pt);
                started = true;
            } else {
                pb.line_to(pt);
            }
        }
        if started && let Ok(path) = pb.build() {
            win.paint_path(path, color);
        }
    }

    fn render_headphone_fr_legend(
        &self,
        prefix: &str,
        eq_ui: &gpui::Entity<EqUiLocalState>,
        snap: &EqUiLocalState,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let dark = pal.is_dark;
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let border_c = if dark { rgba(0xffffff14) } else { rgba(0x0f172a14) };
        let pill = |key: &str,
                    label: &str,
                    swatch: gpui::Rgba,
                    enabled: bool,
                    toggle: fn(&mut EqUiLocalState)| {
            let eq = eq_ui.clone();
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{}-{prefix}-legend-{key}",
                    self.id
                ))))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(if enabled { border_c } else { rgba(0x00000000) })
                .bg(if enabled { rgba(0xffffff0a) } else { rgba(0x00000000) })
                .opacity(if enabled { 1.0 } else { 0.45 })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .text_size(px(10.5))
                .text_color(if enabled { ink } else { muted })
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, a| {
                    eq.update(a, |st, cx| {
                        toggle(st);
                        cx.notify();
                    });
                })
                .child(div().w(px(12.0)).h(px(2.0)).bg(swatch))
                .child(label.to_string())
        };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(pill(
                        "source",
                        crate::l(locale, "源频响 M(f)", "Source M(f)"),
                        rgb(0x38bdf8),
                        snap.show_measured_source,
                        |st| st.show_measured_source = !st.show_measured_source,
                    ))
                    .child(pill(
                        "target",
                        crate::l(locale, "目标曲线 T(f)", "Target T(f)"),
                        rgb(0x94a3b8),
                        snap.show_target_response,
                        |st| st.show_target_response = !st.show_target_response,
                    ))
                    .child(pill(
                        "bands",
                        crate::l(locale, "单个滤波 Hn(f)", "Filter Hn(f)"),
                        rgb(0xa78bfa),
                        snap.show_individual_filters,
                        |st| st.show_individual_filters = !st.show_individual_filters,
                    ))
                    .child(pill(
                        "combined",
                        crate::l(locale, "合并滤波 H(f)", "Combined H(f)"),
                        rgb(0xf59e0b),
                        snap.show_combined_filter,
                        |st| st.show_combined_filter = !st.show_combined_filter,
                    ))
                    .child(pill(
                        "corrected",
                        crate::l(locale, "滤波结果 R(f)", "Result R(f)"),
                        rgb(0x34d399),
                        snap.show_corrected_response,
                        |st| st.show_corrected_response = !st.show_corrected_response,
                    )),
            )
            .child(
                div()
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child(crate::l(
                        locale,
                        "R(f) = M(f) + H(f) · 排除数字前级 · 预计值，非校正后实测",
                        "R(f) = M(f) + H(f) · excludes digital preamp · predicted, not measured",
                    )),
            )
    }

    fn render_eq_curve_canvas(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let model = &self.model;
        let response_color = if self.embedded_console { pal.primary } else { hsla_from_rgb_u8(56, 189, 248, 0.96) };
        let mark_color = if self.embedded_console { pal.primary } else { hsla_from_rgb_u8(37, 99, 235, 1.0) };
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let eq_ui = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-eq-ui", self.id))),
            cx,
            |_, _| EqUiLocalState::default(),
        );
        if !model.eq_last_created_id.is_empty() && eq_ui.read(cx).seen_created_id!=model.eq_last_created_id{
            eq_ui.update(cx,|st,_|{st.seen_created_id=model.eq_last_created_id.clone();st.preset_draft_name.clear();st.saving_preset=false;});
        }
        let eq_ui_snap = eq_ui.read(cx).clone();
        let has_fr = model.headphone_fr.is_some();
        let effective_view = if has_fr {
            model.eq_response_view
        } else {
            EqResponseView::Dsp
        };
        let is_hp_view = effective_view == EqResponseView::Headphone;

        let curve = compute_composite_response(
            &model.eq_bands,
            model.eq_preamp_db,
            model.eq_mode,
            model.eq_sample_rate_hz,
            EQ_DEFAULT_POINT_COUNT,
        );
        let (hp_comparison, hp_band_curves): (
            Option<FrequencyResponseComparison>,
            Vec<Vec<EqResponsePoint>>,
        ) = if is_hp_view {
            if let Some(fr) = &model.headphone_fr {
                let acoustic_filter = compute_composite_response(
                    &model.eq_bands,
                    0.0,
                    model.eq_mode,
                    model.eq_sample_rate_hz,
                    EQ_DEFAULT_POINT_COUNT,
                );
                let freqs = sample_log_frequencies(
                    EQ_DEFAULT_POINT_COUNT,
                    EQ_MIN_FREQ_HZ,
                    EQ_MAX_FREQ_HZ,
                );
                let comparison =
                    compute_frequency_response_comparison(fr, &acoustic_filter, &freqs);
                let band_curves = if eq_ui_snap.show_individual_filters {
                    model
                        .eq_bands
                        .iter()
                        .filter(|b| is_eq_band_active(b, model.eq_mode))
                        .map(|b| compute_band_response(b, model.eq_mode, model.eq_sample_rate_hz, 97))
                        .collect()
                } else {
                    Vec::new()
                };
                (Some(comparison), band_curves)
            } else {
                (None, Vec::new())
            }
        } else {
            (None, Vec::new())
        };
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

        let ui_layers = eq_ui_snap.clone();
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

                        if is_hp_view {
                            if let Some(comp) = &hp_comparison {
                                if ui_layers.show_individual_filters {
                                    for bcurve in &hp_band_curves {
                                        Self::paint_eq_response_curve(
                                            win,
                                            bounds,
                                            bcurve,
                                            EQ_GAIN_MIN_DB,
                                            EQ_GAIN_MAX_DB,
                                            1.1,
                                            hsla_from_rgb_u8(167, 139, 250, 0.55),
                                            false,
                                        );
                                    }
                                }
                                if ui_layers.show_target_response {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.target,
                                        EQ_GAIN_MIN_DB,
                                        EQ_GAIN_MAX_DB,
                                        1.6,
                                        hsla_from_rgb_u8(148, 163, 184, 0.85),
                                        true,
                                    );
                                }
                                if ui_layers.show_measured_source {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.source,
                                        EQ_GAIN_MIN_DB,
                                        EQ_GAIN_MAX_DB,
                                        1.8,
                                        hsla_from_rgb_u8(56, 189, 248, 0.92),
                                        false,
                                    );
                                }
                                if ui_layers.show_combined_filter {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.combined_filter,
                                        EQ_GAIN_MIN_DB,
                                        EQ_GAIN_MAX_DB,
                                        2.0,
                                        hsla_from_rgb_u8(245, 158, 11, 0.95),
                                        true,
                                    );
                                }
                                if ui_layers.show_corrected_response {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.corrected,
                                        EQ_GAIN_MIN_DB,
                                        EQ_GAIN_MAX_DB,
                                        2.6,
                                        hsla_from_rgb_u8(52, 211, 153, 0.98),
                                        false,
                                    );
                                }
                            }
                        } else {
                            Self::paint_eq_response_curve(
                                win,
                                bounds,
                                &curve,
                                EQ_GAIN_MIN_DB,
                                EQ_GAIN_MAX_DB,
                                2.0,
                                response_color,
                                false,
                            );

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
                                    win.paint_path(path, mark_color);
                                }
                                let inner = circle_pts(cx_f, cy_f, 2.8);
                                let mut pb_in = PathBuilder::fill();
                                pb_in.add_polygon(&inner, true);
                                if let Ok(path) = pb_in.build() {
                                    win.paint_path(path, hsla_from_rgb_u8(255, 255, 255, 1.0));
                                }
                            }
                        }

                        if !is_hp_view {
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
                        }
                    },
                )
                .size_full(),
            )
            .when(!is_hp_view, |this| {
                this.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, w, a| {
                    let rect = *b_down.lock();
                    let rw = f32::from(rect.size.width).max(1.0) as f64;
                    let rh = f32::from(rect.size.height).max(1.0) as f64;
                    let click_x =
                        (f32::from(ev.position.x - rect.origin.x) as f64 / rw).clamp(0.0, 1.0);
                    let click_y = 1.0
                        - (f32::from(ev.position.y - rect.origin.y) as f64 / rh).clamp(0.0, 1.0);

                    if let Some((best_idx, _)) =
                        bands_for_down.iter().enumerate().min_by(|(_, a), (_, b)| {
                            let da = (freq_to_log_ratio(a.frequency) - click_x).hypot(
                                gain_to_unit_ratio(a.gain, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
                                    - click_y,
                            );
                            let db = (freq_to_log_ratio(b.frequency) - click_x).hypot(
                                gain_to_unit_ratio(b.gain, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
                                    - click_y,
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
                })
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

        let on_eq_op = self.actions.on_eq_op.clone();
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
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
                                    .p(px(2.0))
                                    .rounded(px(7.0))
                                    .bg(rgba(0xffffff08))
                                    .border_1()
                                    .border_color(border_c)
                                    .child({
                                        let on_view = on_eq_op.clone();
                                        let active = effective_view == EqResponseView::Dsp;
                                        let audit_id = format!("{}-eq-resp-dsp", self.id);
                                        let id_rec = audit_id.clone();
                                        div()
                                            .on_children_prepainted(move |b, _, cx| {
                                                crate::audit::record(id_rec.clone(), b, cx);
                                            })
                                            .id(ElementId::Name(SharedString::from(audit_id)))
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(if active { rgba(0x2563eb26) } else { rgba(0x00000000) })
                                            .text_size(px(11.5))
                                            .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                                            .text_color(if active { rgb(0x60a5fa) } else { muted })
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                if let Some(cb) = &on_view {
                                                    cb(DspEqOp::SetResponseView(EqResponseView::Dsp), w, a);
                                                }
                                            })
                                            .child(crate::l(locale, "DSP 响应", "DSP Response"))
                                    })
                                    .child({
                                        let on_view = on_eq_op.clone();
                                        let active = is_hp_view;
                                        let audit_id = format!("{}-eq-resp-hp", self.id);
                                        let id_rec = audit_id.clone();
                                        div()
                                            .on_children_prepainted(move |b, _, cx| {
                                                crate::audit::record(id_rec.clone(), b, cx);
                                            })
                                            .id(ElementId::Name(SharedString::from(audit_id)))
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(if active { rgba(0x2563eb26) } else { rgba(0x00000000) })
                                            .text_size(px(11.5))
                                            .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                                            .text_color(if active { rgb(0x60a5fa) } else { muted })
                                            .when(!has_fr, |this| this.opacity(0.42).cursor_default())
                                            .when(has_fr, |this| {
                                                this.cursor_pointer().on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_, w, a| {
                                                        if let Some(cb) = &on_view {
                                                            cb(
                                                                DspEqOp::SetResponseView(
                                                                    EqResponseView::Headphone,
                                                                ),
                                                                w,
                                                                a,
                                                            );
                                                        }
                                                    },
                                                )
                                            })
                                            .child(crate::l(locale, "耳机频响", "Headphone FR"))
                                    }),
                            )
                            .when_some(model.headphone_fr.as_ref(), |this, fr| {
                                let on_clear = on_eq_op.clone();
                                this.child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(rgba(0xffffff08))
                                        .border_1()
                                        .border_color(border_c)
                                        .text_size(px(10.5))
                                        .text_color(ink)
                                        .child(if locale.is_en() {
                                            format!(
                                                "{} · AutoEq {} col",
                                                fr.source_name,
                                                fr.source_column.localized_label(locale)
                                            )
                                        } else {
                                            format!(
                                                "{} · AutoEq {} 列",
                                                fr.source_name,
                                                fr.source_column.label()
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-eq-autoeq-clear",
                                            self.id
                                        ))))
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(rgba(0xffffff08))
                                        .border_1()
                                        .border_color(border_c)
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_clear {
                                                cb(DspEqOp::ClearAutoEqCsv, w, a);
                                            }
                                        })
                                        .child(crate::l(locale, "清除", "Clear")),
                                )
                            }),
                    )
                    .child({
                        let on_imp = on_eq_op.clone();
                        let audit_id = format!("{}-eq-autoeq-csv", self.id);
                        let id_rec = audit_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(mark_color)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_imp {
                                    cb(DspEqOp::ImportAutoEqCsv, w, a);
                                }
                            })
                            .child(crate::l(locale, "导入 AutoEq CSV", "Import AutoEq CSV"))
                    }),
            )
            .when_some(model.fr_import_error.as_ref(), |this, err| {
                this.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(0xf87171))
                        .child(err.clone()),
                )
            })
            .child(if is_hp_view {
                self.render_headphone_fr_legend("eq", &eq_ui, &eq_ui_snap, pal, locale)
            } else {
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
                            .child(div().w(px(14.0)).h(px(2.0)).bg(mark_color))
                            .child(crate::l(locale, "总 DSP 合成", "Combined DSP")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().w(px(14.0)).h(px(2.0)).bg(rgb(0x38bdf8)))
                            .child(crate::l(locale, "手动 EQ (含前级)", "Manual EQ (w/ preamp)")),
                    )
            })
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

    /// `总览` tab matching Electron `44_dsp_overview.png`:
    /// Direct status bar + 2-column Real-Time FFT Spectrum Analyzer + EBU R128 Loudness Meter
    /// + collapsible `常用调音` & `详细诊断` drawers.
    fn render_overview_tab(&self, pal: &WorkspacePalette, locale: crate::UiLocale, window: &mut Window, cx: &mut App) -> gpui::Div {
        let model = &self.model;
        let ov = &model.overview;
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

        let spectrum_state = window.use_keyed_state(format!("{}-overview-spectrum", self.id), cx, |_, _| eq_spectrum::Spectrum::default());
        let spectrum_frame = eq_spectrum::frame(&spectrum_state, &format!("{}-overview", self.id), model, ov.fft_enabled, window, cx);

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
                eq_spectrum::paint(win, bounds, &spectrum_frame, true, rgb(0x3b82f6).into());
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

        let meter_row = |code: &'static str, lbl: &'static str, val_db: Option<f64>| {
            let ratio = val_db
                .map(|db| ((db.clamp(-60.0, 0.0) + 60.0) / 60.0) as f32)
                .unwrap_or(0.0);
            let val_txt = val_db
                .map(|db| format!("{db:.1}"))
                .unwrap_or_else(|| "—".into());
            let fill_c = if val_db.is_some_and(|db| db > -1.0) {
                rgb(0xef4444)
            } else {
                rgb(0x22c55e)
            };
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
                        .bg(rgba(0xffffff12))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio))
                                .rounded_full()
                                .bg(fill_c),
                        ),
                )
                .child(
                    div()
                        .w(px(34.0))
                        .text_size(px(10.5))
                        .text_color(muted)
                        .child(val_txt),
                )
        };

        let next_fft_size = match ov.fft_size {
            2048 => 4096,
            4096 => 8192,
            _ => 2048,
        };
        let on_ov_refresh = self.actions.on_overview_op.clone();
        let on_ov_fft = self.actions.on_overview_op.clone();
        let on_ov_size = self.actions.on_overview_op.clone();
        let on_ov_peak = self.actions.on_overview_op.clone();
        let on_ov_pause = self.actions.on_overview_op.clone();
        let on_ov_tune = self.actions.on_overview_op.clone();
        let on_ov_diag = self.actions.on_overview_op.clone();
        let fft_on = ov.fft_enabled;
        let peak_on = ov.peak_hold;
        let paused = ov.paused;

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
                    // Top status bar (`● DSP 正在处理` | `处理耗时 x ms | 输出延迟 y ms | ↻`)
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
                                                crate::l(locale, "DSP 正在处理", "DSP Active")
                                            } else {
                                                crate::l(locale, "Direct 直通中", "Direct Bypass")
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
                                    .child(if locale.is_en() {
                                        format!(
                                            "Process  {} ms",
                                            ov.process_ms_label()
                                        )
                                    } else {
                                        format!(
                                            "处理耗时  {} ms",
                                            ov.process_ms_label()
                                        )
                                    })
                                    .child(div().text_color(muted.opacity(0.35)).child("|"))
                                    .child(if locale.is_en() {
                                        format!(
                                            "Output latency  {} ms",
                                            model.output_stage.output_latency_ms
                                                .map(|v| format!("{v:.1}"))
                                                .unwrap_or_else(|| "—".into())
                                        )
                                    } else {
                                        format!(
                                            "输出延迟  {} ms",
                                            model.output_stage.output_latency_ms
                                                .map(|v| format!("{v:.1}"))
                                                .unwrap_or_else(|| "—".into())
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(ElementId::Name(SharedString::from(format!(
                                                "{}-ov-refresh",
                                                self.id
                                            ))))
                                            .cursor_pointer()
                                            .text_size(px(13.0))
                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                if let Some(cb) = &on_ov_refresh {
                                                    cb(DspOverviewOp::Refresh, w, a);
                                                }
                                            })
                                            .child("↻"),
                                    ),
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
                                                            .bg(if fft_on && !ov.spectrum_db.is_empty() {
                                                                rgb(0x22c55e)
                                                            } else {
                                                                muted.opacity(0.65)
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child(crate::l(locale, "频谱", "Spectrum")),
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
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-ov-fft",
                                                                self.id
                                                            ))))
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .cursor_pointer()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some(cb) = &on_ov_fft {
                                                                    cb(DspOverviewOp::ToggleFft(!fft_on), w, a);
                                                                }
                                                            })
                                                            .child(
                                                                div()
                                                                    .w(px(24.0))
                                                                    .h(px(13.0))
                                                                    .rounded_full()
                                                                    .bg(if fft_on { rgb(0xffffff) } else { rgba(0xffffff22) })
                                                                    .px(px(2.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .when(fft_on, |el| el.justify_end())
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
                                                                    .text_color(if fft_on { ink } else { muted })
                                                                    .child("FFT"),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-ov-fftsz",
                                                                self.id
                                                            ))))
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .cursor_pointer()
                                                            .flex()
                                                            .items_center()
                                                            .text_size(px(11.0))
                                                            .text_color(ink)
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some(cb) = &on_ov_size {
                                                                    cb(DspOverviewOp::SetFftSize(next_fft_size), w, a);
                                                                }
                                                            })
                                                            .child(if locale.is_en() {
                                                                format!("{} pts  ⌄", ov.fft_size)
                                                            } else {
                                                                format!("{} 点  ⌄", ov.fft_size)
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-ov-peak",
                                                                self.id
                                                            ))))
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(if peak_on { rgba(0x3b82f624) } else { subtle_bg })
                                                            .border_1()
                                                            .border_color(if peak_on { rgb(0x3b82f6) } else { border_c })
                                                            .cursor_pointer()
                                                            .flex()
                                                            .items_center()
                                                            .text_size(px(11.0))
                                                            .text_color(if peak_on { ink } else { muted })
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some(cb) = &on_ov_peak {
                                                                    cb(DspOverviewOp::TogglePeakHold(!peak_on), w, a);
                                                                }
                                                            })
                                                            .child(crate::l(locale, "峰值保持", "Peak hold")),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-ov-pause",
                                                                self.id
                                                            ))))
                                                            .size(px(28.0))
                                                            .rounded(px(7.0))
                                                            .bg(if paused { rgba(0x3b82f624) } else { subtle_bg })
                                                            .border_1()
                                                            .border_color(if paused { rgb(0x3b82f6) } else { border_c })
                                                            .cursor_pointer()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_size(px(10.5))
                                                            .text_color(if paused { ink } else { muted })
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some(cb) = &on_ov_pause {
                                                                    cb(DspOverviewOp::TogglePause(!paused), w, a);
                                                                }
                                                            })
                                                            .child(if paused { "▶" } else { "||" }),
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
                                                    .when(!ov.fft_enabled || ov.spectrum_db.is_empty(), |el| {
                                                        el.child(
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
                                                                        .child(if ov.fft_enabled {
                                                                            crate::l(
                                                                                locale,
                                                                                "播放音乐，查看声音的实时轮廓",
                                                                                "Play music to view the live spectrum",
                                                                            )
                                                                        } else {
                                                                            crate::l(
                                                                                locale,
                                                                                "频谱分析已关闭",
                                                                                "Spectrum analyzer is off",
                                                                            )
                                                                        }),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(11.0))
                                                                        .text_color(muted.opacity(0.72))
                                                                        .child(crate::l(
                                                                            locale,
                                                                            "对数频率 · 0 至 -90 dBFS",
                                                                            "Log frequency · 0 to -90 dBFS",
                                                                        )),
                                                                ),
                                                        )
                                                    }),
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
                                            .child(if paused {
                                                crate::l(locale, "频谱分析已暂停", "Spectrum analyzer paused")
                                            } else if !ov.spectrum_db.is_empty() {
                                                crate::l(locale, "实时频谱信号采集中", "Live spectrum active")
                                            } else {
                                                crate::l(locale, "等待音频信号", "Waiting for audio signal")
                                            })
                                            .child(if locale.is_en() {
                                                format!(
                                                    "Peak {}  ·  RMS {} dBFS",
                                                    ov.peak_db.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                                    ov.rms_db.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                                )
                                            } else {
                                                format!(
                                                    "峰值 {}  ·  RMS {} dBFS",
                                                    ov.peak_db.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                                    ov.rms_db.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                                )
                                            }),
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
                                                    .child(crate::l(locale, "响度", "Loudness")),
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
                                                    .child(
                                                        ov.lufs_integrated
                                                            .map(|v| format!("{v:.1}"))
                                                            .unwrap_or_else(|| "—".into()),
                                                    ),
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
                                                            .child(crate::l(locale, "综合响度", "Integrated")),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(12.0))
                                            .child(meter_row("M", crate::l(locale, "瞬时", "Momentary"), ov.lufs_momentary))
                                            .child(meter_row("S", crate::l(locale, "短时", "Short-term"), ov.lufs_short_term))
                                            .child(meter_row("TP", crate::l(locale, "真峰值", "True Peak"), ov.true_peak_db))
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
                                                            .child(crate::l(locale, "响度范围", "LRA")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child(ov.lra_lu.map(|v| format!("{v:.1} LU")).unwrap_or_else(|| "—".into())),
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
                                                            .child(crate::l(locale, "削波", "Clips")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(if ov.clip_count.is_some_and(|v| v > 0) {
                                                                rgb(0xef4444)
                                                            } else {
                                                                ink
                                                            })
                                                            .child(ov.clip_count.map(|v| v.to_string()).unwrap_or_else(|| "—".into())),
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
                                                            .child(crate::l(locale, "声道相关性", "Correlation")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child(ov.correlation.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into())),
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
                                                            .left(gpui::relative(
                                                                ((ov.correlation.unwrap_or_default().clamp(-1.0, 1.0) + 1.0) * 0.5) as f32,
                                                            ))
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
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ov-tune-hdr",
                                self.id
                            ))))
                            .w_full()
                            .px(px(18.0))
                            .py(px(15.0))
                            .border_t_1()
                            .border_color(border_c)
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ov_tune {
                                    cb(DspOverviewOp::ToggleQuickTuning, w, a);
                                }
                            })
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
                                            .child(crate::l(locale, "常用调音", "Quick Tuning")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(crate::l(
                                                locale,
                                                "声场、音量与播放衔接 · 实时调节",
                                                "Soundfield, gain & transitions · live adjustment",
                                            )),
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
                                    .child(if model.dsp_enabled && !model.direct_mode {
                                        crate::l(locale, "•  DSP 已激活", "•  DSP Active")
                                    } else {
                                        crate::l(locale, "•  DSP 已旁路", "•  DSP Bypassed")
                                    })
                                    .child(if ov.show_quick_tuning { "⌃" } else { "⌄" }),
                            ),
                    )
                    .when(ov.show_quick_tuning, |el| {
                        let on_preamp = self.actions.on_set_eq_preamp.clone();
                        let on_jump_rack = self.actions.on_select_tab.clone();
                        el.child(
                            div()
                                .px(px(18.0))
                                .pb(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(labeled_slider_row(
                                    format!("{}-ov-preamp", self.id),
                                    crate::l(locale, "均衡器前级增益", "EQ Preamp Gain"),
                                    "dB",
                                    model.eq_preamp_db,
                                    -18.0,
                                    18.0,
                                    0.2,
                                    false,
                                    move |v, w, a| {
                                        if let Some(cb) = &on_preamp {
                                            cb(v, w, a);
                                        }
                                    },
                                    pal,
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child(if locale.is_en() {
                                            format!(
                                                "{} active nodes",
                                                model.nodes.iter().filter(|n| n.enabled).count()
                                            )
                                        } else {
                                            format!(
                                                "活跃节点 {} 个",
                                                model.nodes.iter().filter(|n| n.enabled).count()
                                            )
                                        })
                                        .child(
                                            BohrButton::new(
                                                format!("{}-ov-gorack", self.id),
                                                crate::l(
                                                    locale,
                                                    "打开效果链调节全部节点",
                                                    "Open DSP Rack for all nodes",
                                                ),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_jump_rack {
                                                        cb(AudioWorkspaceTab::DspRack, w, a);
                                                    }
                                                }),
                                        ),
                                ),
                        )
                    })
                    // Collapsible `详细诊断` row
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ov-diag-hdr",
                                self.id
                            ))))
                            .w_full()
                            .px(px(18.0))
                            .py(px(15.0))
                            .border_t_1()
                            .border_color(border_c)
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ov_diag {
                                    cb(DspOverviewOp::ToggleDiagnostics, w, a);
                                }
                            })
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
                                            .child(crate::l(locale, "详细诊断", "Diagnostics")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(crate::l(
                                                locale,
                                                "链路检查、节点耗时与引擎数据",
                                                "Chain checks, node timings & engine telemetry",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(if ov.show_diagnostics { "⌃" } else { "⌄" }),
                            ),
                    )
                    .when(ov.show_diagnostics, |el| {
                        let mut box_el = div()
                            .px(px(18.0))
                            .pb(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(if locale.is_en() {
                                format!(
                                    "ACK revision: {} · Effective resampler: {}",
                                    model.ack_revision.map(|r| r.to_string()).unwrap_or_else(|| "—".into()),
                                    if model.output_stage.effective_resampler.is_empty() {
                                        model.output_stage.resampler_quality.localized_label(locale)
                                    } else {
                                        model.output_stage.effective_resampler.as_str()
                                    },
                                )
                            } else {
                                format!(
                                    "ACK 版本: {} · 有效重采样器: {}",
                                    model.ack_revision.map(|r| r.to_string()).unwrap_or_else(|| "—".into()),
                                    if model.output_stage.effective_resampler.is_empty() {
                                        model.output_stage.resampler_quality.label()
                                    } else {
                                        model.output_stage.effective_resampler.as_str()
                                    },
                                )
                            });
                        for (name, ms, active) in &ov.node_timings {
                            box_el = box_el.child(format!(
                                "• {name}: {} ({})",
                                ms.map(|v| format!("{v:.3} ms")).unwrap_or_else(|| "—".into()),
                                if *active {
                                    crate::l(locale, "活跃", "active")
                                } else {
                                    crate::l(locale, "旁路", "bypassed")
                                }
                            ));
                        }
                        el.child(box_el)
                    }),
            )
    }

    /// Studio Parametric EQ layout matching Electron `45_eq_parametric.png`:
    /// top bar (`↺ ↻ [A] B A→B [图形 | 参数]`, centered `[选择预设 ⌄]`, right `[⏻ 已旁路] ⋯`),
    /// log-frequency interactive canvas with numbered colored nodes + right `BAND 01` rotary dial inspector
    /// + analyzer strip + `手动 EQ 频段` table.
    fn render_parametric_eq_tab(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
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
        let on_upd_band = self.actions.on_update_eq_band.clone();
        let on_sel_band = self.actions.on_select_eq_band.clone();
        let on_preamp = self.actions.on_set_eq_preamp.clone();
        let on_pre_cycle = self.actions.on_apply_eq_preset.clone();
        let on_tog_drop = self.actions.on_toggle_dropdown.clone();
        let on_tog_aud = self.actions.on_toggle_audition.clone();
        let on_ab_branch = self.actions.on_switch_audition_branch.clone();
        let on_eq_op = self.actions.on_eq_op.clone();
        let on_ov_op = self.actions.on_overview_op.clone();
        let eq_next = !model.eq_enabled;

        let eq_ui = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-eq-ui", self.id))),
            cx,
            |_, _| EqUiLocalState::default(),
        );
        if !model.eq_last_created_id.is_empty() && eq_ui.read(cx).seen_created_id!=model.eq_last_created_id{
            eq_ui.update(cx,|st,_|{st.seen_created_id=model.eq_last_created_id.clone();st.preset_draft_name.clear();st.saving_preset=false;});
        }
        let eq_ui_snap = eq_ui.read(cx).clone();
        let range_db = if eq_ui_snap.display_range_db >= 20.0 { 24.0 } else { 12.0 };
        let parameter_editor = window.use_keyed_state(format!("{}-parameter-editor", self.id), cx, |w, cx| {
            eq_parameter_edit::Editor::new(&self.model.eq_bands, self.model.selected_band_idx, w, cx)
        });
        parameter_editor.update(cx, |s, cx| s.sync(&self.model.eq_bands, self.model.selected_band_idx, on_eq_op.clone(), on_sel_band.clone(), range_db, window, cx));
        let mut shown_model = self.model.clone();
        if let Some(bands) = &parameter_editor.read(cx).preview { shown_model.eq_bands = bands.clone(); }
        let model = &shown_model;
        let selected_bands = parameter_editor.read(cx).selected.clone();
        let show_inspector = parameter_editor.read(cx).inspector_visible();
        let edit = parameter_editor.clone();
        let on_upd_band: Option<Rc<dyn Fn(usize, EqBandModel, &mut Window, &mut App)>> = Some(Rc::new(move |i, next, w, cx| {
            edit.update(cx, |s, cx| {
                if let Some(old) = s.bands.get(i) { let patch = eq_parameter_edit::Patch::difference(old, &next); s.edit(i, patch, w, cx); }
            });
        }));
        let edit = parameter_editor.clone(); let operation = on_eq_op.clone();
        let on_eq_op: Option<Rc<dyn Fn(DspEqOp, &mut Window, &mut App)>> = Some(Rc::new(move |op, w, cx| {
            if let DspEqOp::RemoveBand(i) = op { edit.update(cx, |s, cx| s.remove(i, w, cx)); }
            else { edit.update(cx, |s, cx| s.finish(w, cx)); if let Some(cb) = &operation { cb(op, w, cx); } }
        }));
        let has_fr = model.headphone_fr.is_some();
        let effective_view = if has_fr {
            model.eq_response_view
        } else {
            EqResponseView::Dsp
        };
        let is_hp_view = effective_view == EqResponseView::Headphone;

        let spectrum_state = window.use_keyed_state(format!("{}-peq-spectrum", self.id), cx, |_, _| eq_spectrum::Spectrum::default());
        let spectrum_frame = eq_spectrum::frame(&spectrum_state, &format!("{}-peq", self.id), model, !is_hp_view && model.overview.fft_enabled, window, cx);
        let spectrum_range = spectrum_frame.range;
        let sr_hz = model
            .output_stage
            .actual_sample_rate_hz
            .map(|r| r as f64)
            .unwrap_or(model.eq_sample_rate_hz);
        let show_peq_preset = model.open_dropdown.as_deref() == Some("peq-preset");
        let show_peq_more = model.open_dropdown.as_deref() == Some("peq-more");
        let active_preset_label = model
            .eq_presets
            .iter()
            .find(|p| p.id == model.active_eq_preset_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| crate::l(locale, "选择预设", "Select preset").into());
        let next_preset_id = model
            .eq_presets
            .iter()
            .position(|p| p.id == model.active_eq_preset_id)
            .map(|i| (i + 1) % model.eq_presets.len().max(1))
            .and_then(|i| model.eq_presets.get(i))
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "flat".into());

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

        let sel_idx = parameter_editor.read(cx).primary.unwrap_or(0);
        let sel_band = parameter_editor.read(cx).primary.and_then(|i| model.eq_bands.get(i)).cloned();
        let sel_freq = sel_band.as_ref().map(|b| b.frequency).unwrap_or(31.0);
        let sel_gain = sel_band.as_ref().map(|b| b.gain).unwrap_or(0.0);
        let sel_q = sel_band.as_ref().map(|b| b.q).unwrap_or(1.0);
        let sel_enabled = sel_band.as_ref().map(|b| b.enabled).unwrap_or(true);
        let sel_filter_type = sel_band.as_ref().map(|b| b.filter_type).unwrap_or(EqFilterType::Peak);
        let sel_filter = sel_filter_type.localized_label(locale);

        let bands_copy = model.eq_bands.clone();
        let individual_curves: Vec<_> = model.eq_bands.iter()
            .map(|band| {
                let mut shown = band.clone();
                shown.enabled = true;
                compute_band_response(&shown, model.eq_mode, model.eq_sample_rate_hz, EQ_DEFAULT_POINT_COUNT)
            })
            .collect();
        let curve = compute_composite_response(
            &model.eq_bands,
            model.eq_preamp_db,
            model.eq_mode,
            model.eq_sample_rate_hz,
            EQ_DEFAULT_POINT_COUNT,
        );
        let (hp_comparison, hp_band_curves): (
            Option<FrequencyResponseComparison>,
            Vec<Vec<EqResponsePoint>>,
        ) = if is_hp_view {
            if let Some(fr) = &model.headphone_fr {
                let acoustic_filter = compute_composite_response(
                    &model.eq_bands,
                    0.0,
                    model.eq_mode,
                    model.eq_sample_rate_hz,
                    EQ_DEFAULT_POINT_COUNT,
                );
                let freqs = sample_log_frequencies(
                    EQ_DEFAULT_POINT_COUNT,
                    EQ_MIN_FREQ_HZ,
                    EQ_MAX_FREQ_HZ,
                );
                let comparison =
                    compute_frequency_response_comparison(fr, &acoustic_filter, &freqs);
                let band_curves = if eq_ui_snap.show_individual_filters {
                    model
                        .eq_bands
                        .iter()
                        .filter(|b| is_eq_band_active(b, model.eq_mode))
                        .map(|b| compute_band_response(b, model.eq_mode, model.eq_sample_rate_hz, 97))
                        .collect()
                } else {
                    Vec::new()
                };
                (Some(comparison), band_curves)
            } else {
                (None, Vec::new())
            }
        } else {
            (None, Vec::new())
        };

        let circle_pts = |cx_f: f32, cy_f: f32, r: f32| -> Vec<Point<Pixels>> {
            (0..24)
                .map(|i| {
                    let a = (i as f32 / 24.0) * std::f32::consts::TAU;
                    point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()))
                })
                .collect()
        };

        let ui_layers = eq_ui_snap.clone();
        let selected_on_curve = selected_bands.clone();
        let plot_canvas = div()
            .relative()
            .size_full()
            .when(!is_hp_view, |this| this.cursor_pointer())
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, win, _| {
                        let w = f32::from(bounds.size.width).max(1.0);
                        let h = f32::from(bounds.size.height).max(1.0);
                        let step = range_db / 3.0;
                        let grid_vals = [-range_db, -2.0 * step, -step, 0.0, step, 2.0 * step, range_db];
                        for db in grid_vals {
                            let y = bounds.origin.y
                                + px(h * (1.0 - gain_to_unit_ratio(db, -range_db, range_db) as f32));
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

                        if is_hp_view {
                            if let Some(comp) = &hp_comparison {
                                if ui_layers.show_individual_filters {
                                    for bcurve in &hp_band_curves {
                                        Self::paint_eq_response_curve(
                                            win,
                                            bounds,
                                            bcurve,
                                            -range_db,
                                            range_db,
                                            1.1,
                                            hsla_from_rgb_u8(167, 139, 250, 0.55),
                                            false,
                                        );
                                    }
                                }
                                if ui_layers.show_target_response {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.target,
                                        -range_db,
                                        range_db,
                                        1.6,
                                        hsla_from_rgb_u8(148, 163, 184, 0.85),
                                        true,
                                    );
                                }
                                if ui_layers.show_measured_source {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.source,
                                        -range_db,
                                        range_db,
                                        1.8,
                                        hsla_from_rgb_u8(56, 189, 248, 0.92),
                                        false,
                                    );
                                }
                                if ui_layers.show_combined_filter {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.combined_filter,
                                        -range_db,
                                        range_db,
                                        2.0,
                                        hsla_from_rgb_u8(245, 158, 11, 0.95),
                                        true,
                                    );
                                }
                                if ui_layers.show_corrected_response {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.corrected,
                                        -range_db,
                                        range_db,
                                        2.6,
                                        hsla_from_rgb_u8(52, 211, 153, 0.98),
                                        false,
                                    );
                                }
                            }
                        } else {
                            eq_spectrum::paint(win, bounds, &spectrum_frame, false, hsla_from_rgb_u8(59, 130, 246, 1.));
                            for (idx, points) in individual_curves.iter().enumerate() {
                                let (r, g, b) = band_colors[idx % band_colors.len()];
                                let selected = selected_on_curve.contains(&idx);
                                let enabled = bands_copy[idx].enabled;
                                if enabled {
                                    let baseline = bounds.origin.y + px(h * 0.5);
                                    let mut polygon = vec![point(bounds.origin.x, baseline)];
                                    polygon.extend(points.iter().map(|p| point(
                                        bounds.origin.x + px(w * freq_to_log_ratio(p.frequency) as f32),
                                        bounds.origin.y + px(h * (1. - gain_to_unit_ratio(p.db, -range_db, range_db) as f32)),
                                    )));
                                    polygon.push(point(bounds.origin.x + px(w), baseline));
                                    let mut fill = PathBuilder::fill();
                                    fill.add_polygon(&polygon, true);
                                    if let Ok(path) = fill.build() {
                                        win.paint_path(path, hsla_from_rgb_u8(r, g, b, if selected { 0.31 } else { 0.16 }));
                                    }
                                }
                                Self::paint_eq_response_curve(win, bounds, points, -range_db, range_db,
                                    if selected { 1.4 } else { 1. },
                                    hsla_from_rgb_u8(r, g, b, if !enabled { 0.28 } else if selected { 1. } else { 0.63 }),
                                    !enabled);
                            }
                            Self::paint_eq_response_curve(
                                win,
                                bounds,
                                &curve,
                                -range_db,
                                range_db,
                                1.8,
                                hsla_from_rgb_u8(116, 148, 184, 0.78),
                                false,
                            );

                            for (idx, band) in bands_copy.iter().enumerate() {
                                let (cr, cg, cb) = band_colors[idx % band_colors.len()];
                                let cx_f = f32::from(bounds.origin.x)
                                    + w * freq_to_log_ratio(band.frequency) as f32;
                                let cy_f = f32::from(bounds.origin.y)
                                    + h * (1.0 - gain_to_unit_ratio(if band.filter_type.uses_gain() { band.gain } else { 0. }, -range_db, range_db) as f32);
                                if selected_on_curve.contains(&idx) {
                                    let halo = circle_pts(cx_f, cy_f, 10.5);
                                    let mut hpb = PathBuilder::fill();
                                    hpb.add_polygon(&halo, true);
                                    if let Ok(path) = hpb.build() {
                                        win.paint_path(path, hsla_from_rgb_u8(cr, cg, cb, 0.28));
                                    }
                                }
                                let dot = circle_pts(cx_f, cy_f, if selected_on_curve.contains(&idx) { 6.5 } else { 5.0 });
                                let mut dpb = PathBuilder::fill();
                                dpb.add_polygon(&dot, true);
                                if let Ok(path) = dpb.build() {
                                    win.paint_path(path, hsla_from_rgb_u8(cr, cg, cb, 0.85));
                                }
                            }


                        }
                    },
                )
                .size_full(),
            )
            .when(!is_hp_view && model.overview.fft_enabled, |this| this.child(
                div().absolute().inset_0().children([(0.04, "+10 dB".to_owned()), (0.34, format!("{} dB", 10 - spectrum_range as i32 / 2)), (0.92, format!("{} dB", 10 - spectrum_range as i32))].into_iter().map(|(top, label)| div().absolute().left(px(6.)).top(gpui::relative(top)).text_size(px(8.)).text_color(muted).child(label)))
            ))
            .when(!is_hp_view, |this| this.child(eq_parameter_edit::input_layer(parameter_editor.clone(), format!("{}-peq", self.id), ink.into(), pal.primary, window, cx)));


        let render_knob = |key: &'static str, parameter: eq_parameter_knob::Parameter, value: f64| {
            let preview = parameter_editor.clone(); let commit = parameter_editor.clone();
            div().child(eq_parameter_knob::Knob {
                id: format!("{}-knob-{key}-{sel_idx}", self.id), parameter, value,
                disabled: sel_band.is_none() || (parameter == eq_parameter_knob::Parameter::Gain && !sel_band.as_ref().is_some_and(|b| b.filter_type.uses_gain())),
                surface: pal.card_bg, raised: pal.card_bg, ink: ink.into(), accent: pal.primary,
                preview: Rc::new(move |value, w, cx| {
                    preview.update(cx, |s, _| {
                        if let Some(value) = value { s.preview_patch(sel_idx, eq_parameter_edit::Patch::number(parameter, value), w); }
                        else { s.preview = None; s.knob_base = None; }
                    });
                }),
                commit: Rc::new(move |value, w, cx| commit.update(cx, |s, cx| s.edit(sel_idx, eq_parameter_edit::Patch::number(parameter, value), w, cx))),
            })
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

        let add = on_eq_op.clone();
        let band_table = div().w_full().flex().flex_col()
            .child(div().flex().items_center().justify_between().px(px(16.)).py(px(10.)).text_size(px(12.)).text_color(ink)
                .child(crate::l(locale, "手动 EQ 频段 · 不含 OPRA 补偿", "Manual EQ Bands · Excludes OPRA"))
                .child(BohrButton::new(format!("{}-peq-add-band", self.id), crate::l(locale, "+ 添加频段", "+ Add band")).size(BohrButtonSize::Sm).disabled(model.eq_bands.len() >= 32).on_click(move |_, w, cx| {if let Some(cb) = &add {cb(DspEqOp::AddBand, w, cx);}})))
            .child(eq_parameter_edit::band_table(parameter_editor.clone(), &self.id.to_string(), pal, locale, window, cx));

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
                                .child({
                                    let on_ab_a = on_ab_branch.clone();
                                    let active_a = !model.audition.active
                                        || model.audition.branch == AuditionBranchView::RawA;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-ab-a",
                                            self.id
                                        ))))
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if active_a { rgba(0x2563eb26) } else { rgba(0x00000000) })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(if active_a { rgb(0x60a5fa) } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_ab_a {
                                                cb(AuditionBranchView::RawA, w, a);
                                            }
                                        })
                                        .child("A")
                                })
                                .child({
                                    let on_ab_b = on_ab_branch.clone();
                                    let active_b = model.audition.active
                                        && model.audition.branch == AuditionBranchView::ProcessedB;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-ab-b",
                                            self.id
                                        ))))
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if active_b { rgba(0x2563eb26) } else { rgba(0x00000000) })
                                        .text_size(px(11.0))
                                        .text_color(if active_b { rgb(0x60a5fa) } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_ab_b {
                                                cb(AuditionBranchView::ProcessedB, w, a);
                                            }
                                        })
                                        .child("B")
                                })
                                .child({
                                    let on_ab_t = on_tog_aud.clone();
                                    let is_ab = model.audition.active;
                                    let audit_id = format!("{}-peq-audition", self.id);
                                    div()
                                        .on_children_prepainted(move |b, _, cx| {
                                            crate::audit::record(audit_id.clone(), b, cx);
                                        })
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-ab-tog",
                                            self.id
                                        ))))
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if is_ab { rgba(0x3b82f628) } else { rgba(0x00000000) })
                                        .text_size(px(11.0))
                                        .text_color(if is_ab { rgb(0x60a5fa) } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_ab_t {
                                                cb(!is_ab, w, a);
                                            }
                                        })
                                        .child("A → B")
                                })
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
                                                .child(crate::l(locale, "图形", "Graphic")),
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
                                                .child(crate::l(locale, "参数", "Parametric")),
                                        ),
                                ),
                        )
                        .child({
                            let on_drop = on_tog_drop.clone();
                            let on_cyc = on_pre_cycle.clone();
                            let next_id = next_preset_id.clone();
                            let audit_id = format!("{}-peq-preset", self.id);
                            let id_rec = audit_id.clone();
                            let label = crate::l(locale, "选择预设  ⌄", "Select preset  ⌄").to_string();
                            div().flex().flex_col().child(div()
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(id_rec.clone(), b, cx);
                                })
                                .id(ElementId::Name(SharedString::from(audit_id)))
                                .px(px(14.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(ink.opacity(0.05))
                                .border_1()
                                .border_color(gpui::Hsla::transparent_black())
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .cursor_pointer()
                                .role(gpui::Role::Button).tab_index(0).aria_label(label.clone()).aria_expanded(show_peq_preset)
                                .hover(|d|d.bg(subtle_bg)).focus_visible(|d|d.border_color(pal.primary))
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_drop {
                                        cb((!show_peq_preset).then(|| "peq-preset".into()), w, a);
                                    } else if let Some(cb) = &on_cyc {
                                        cb(next_id.clone(), w, a);
                                    }
                                })
                                .child(label)).when(show_peq_preset, |el|el.child(self.render_eq_catalog(&eq_ui, &eq_ui_snap, panel_bg, border_c, locale)))
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child({
                                    let on_tog_eq = on_tog_eq.clone();
                                    let audit_id = format!("{}-peq-bypass", self.id);
                                    let id_rec = audit_id.clone();
                                    let eq_on = model.eq_enabled;
                                    div()
                                        .on_children_prepainted(move |b, _, cx| {
                                            crate::audit::record(id_rec.clone(), b, cx);
                                        })
                                        .id(ElementId::Name(SharedString::from(audit_id)))
                                        .text_size(px(11.5))
                                        .text_color(if eq_on { ink } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_tog_eq {
                                                cb(eq_next, w, a);
                                            }
                                        })
                                        .child(if eq_on {
                                            crate::l(locale, "⏻  已开启", "⏻  On")
                                        } else {
                                            crate::l(locale, "⏻  已旁路", "⏻  Bypassed")
                                        })
                                })
                                .child({
                                    let on_drop = on_tog_drop.clone();
                                    let audit_id = format!("{}-peq-more", self.id);
                                    let id_rec = audit_id.clone();
                                    div()
                                        .on_children_prepainted(move |b, _, cx| {
                                            crate::audit::record(id_rec.clone(), b, cx);
                                        })
                                        .id(ElementId::Name(SharedString::from(audit_id)))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_drop {
                                                cb((!show_peq_more).then(|| "peq-more".into()), w, a);
                                            }
                                        })
                                        .child("⋯")
                                }),
                        ),
                )
                
                .when(show_peq_more, |this| {
                    let eq_save_tog = eq_ui.clone();
                    let on_pre_flat = on_pre_cycle.clone();
                    let on_add_b = on_eq_op.clone();
                    let on_close = on_tog_drop.clone();
                    let on_close2 = on_tog_drop.clone();
                    this.child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-more-save", self.id),
                                    crate::l(locale, "另存为预设", "Save as preset"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        eq_save_tog.update(a, |st, cx| {
                                            st.saving_preset = true;
                                            if st.preset_draft_name.is_empty() {
                                                st.preset_draft_name.clear();
                                            }
                                            cx.notify();
                                        });
                                        if let Some(cb) = &on_close {
                                            cb(None, w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-more-reset", self.id),
                                    crate::l(locale, "重置为平坦", "Reset to flat"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_pre_flat {
                                            cb("flat".to_string(), w, a);
                                        }
                                        if let Some(cb) = &on_close2 {
                                            cb(None, w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-more-add", self.id),
                                    crate::l(locale, "+ 添加频段", "+ Add band"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_add_b {
                                            cb(DspEqOp::AddBand, w, a);
                                        }
                                    }),
                            ),
                    )
                })
                .when(eq_ui_snap.saving_preset, |this| {
                    let eq_in = eq_ui.clone();
                    let eq_ok = eq_ui.clone();
                    let eq_no = eq_ui.clone();
                    let on_save = on_eq_op.clone();
                    this.child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div().flex_1().child(
                                    BohrInput::new(
                                        format!("{}-peq-save-input", self.id),
                                        eq_ui_snap.preset_draft_name.clone(),
                                    )
                                    .placeholder(crate::l(locale, "输入预设名称", "Enter preset name"))
                                    .on_change(move |v, _, a| {
                                        eq_in.update(a, |st, cx| {
                                            st.preset_draft_name = v;
                                            cx.notify();
                                        });
                                    }),
                                ),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-save-ok", self.id),
                                    crate::l(locale, "保存", "Save"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, w, a| {
                                        let name = eq_ok.read(a).preset_draft_name.trim().to_string();
                                        if !name.is_empty()
                                            && let Some(cb) = &on_save
                                        {
                                            cb(DspEqOp::SavePreset(name), w, a);
                                        }
                                        eq_ok.update(a, |st, cx| {
                                            st.saving_preset = false;
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-save-no", self.id),
                                    crate::l(locale, "取消", "Cancel"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_, _, a| {
                                        eq_no.update(a, |st, cx| {
                                            st.saving_preset = false;
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                })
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
                                                        .child(if locale.is_en() {
                                                            format!(
                                                                "{} / 32 bands",
                                                                model.eq_bands.len()
                                                            )
                                                        } else {
                                                            format!(
                                                                "{} / 32 频段",
                                                                model.eq_bands.len()
                                                            )
                                                        }),
                                                )
                                                .child({
                                                    let on_tog = on_tog_eq.clone();
                                                    let eq_on = model.eq_enabled;
                                                    div()
                                                        .id(ElementId::Name(SharedString::from(format!(
                                                            "{}-peq-badge-bypass",
                                                            self.id
                                                        ))))
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(px(5.0))
                                                        .bg(subtle_bg)
                                                        .text_size(px(10.5))
                                                        .text_color(if eq_on { ink } else { muted })
                                                        .cursor_pointer()
                                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                            if let Some(cb) = &on_tog {
                                                                cb(!eq_on, w, a);
                                                            }
                                                        })
                                                        .child(if eq_on {
                                                            crate::l(locale, "EQ 已启用", "EQ Active")
                                                        } else {
                                                            crate::l(locale, "EQ 已旁路", "EQ Bypassed")
                                                        })
                                                })
                                                .when(!is_hp_view, |this| {
                                                    let eq_cp = eq_ui.clone();
                                                    let preamp_cp = model.eq_preamp_db;
                                                    let bands_cp = model.eq_bands.clone();
                                                    let eq_pa = eq_ui.clone();
                                                    let has_clip = eq_ui_snap.clipboard.is_some();
                                                    let on_apply_snap = on_eq_op.clone();
                                                    this.child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-peq-copy",
                                                                self.id
                                                            ))))
                                                            .px(px(8.0))
                                                            .py(px(3.0))
                                                            .rounded(px(5.0))
                                                            .bg(subtle_bg)
                                                            .text_size(px(10.5))
                                                            .text_color(ink)
                                                            .cursor_pointer()
                                                            .on_mouse_down(MouseButton::Left, move |_, _, a| {
                                                                let bands_cp = bands_cp.clone();
                                                                eq_cp.update(a, |st, cx| {
                                                                    st.clipboard = Some((preamp_cp, bands_cp));
                                                                    cx.notify();
                                                                });
                                                            })
                                                            .child(crate::l(locale, "复制", "Copy")),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-peq-paste",
                                                                self.id
                                                            ))))
                                                            .px(px(8.0))
                                                            .py(px(3.0))
                                                            .rounded(px(5.0))
                                                            .bg(subtle_bg)
                                                            .text_size(px(10.5))
                                                            .text_color(if has_clip { ink } else { muted })
                                                            .cursor_pointer()
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some((pre, bands)) = eq_pa.read(a).clipboard.clone()
                                                                    && let Some(cb) = &on_apply_snap
                                                                {
                                                                    cb(DspEqOp::ApplySnapshot(pre, bands), w, a);
                                                                }
                                                            })
                                                            .child(crate::l(locale, "粘贴", "Paste")),
                                                    )
                                                }),
                                        )
                                        .child({
                                            let eq_rng = eq_ui.clone();
                                            let rng_label = if range_db >= 20.0 { "±24 dB  ⌄" } else { "±12 dB  ⌄" };
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-range",
                                                    self.id
                                                ))))
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(px(6.0))
                                                .bg(subtle_bg)
                                                .border_1()
                                                .border_color(border_c)
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, _, a| {
                                                    eq_rng.update(a, |st, cx| {
                                                        st.display_range_db = if st.display_range_db >= 20.0 {
                                                            12.0
                                                        } else {
                                                            24.0
                                                        };
                                                        cx.notify();
                                                    });
                                                })
                                                .child(rng_label)
                                        }),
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
                                        .child({
                                            let mut axis = div()
                                                .w(px(28.0))
                                                .h_full()
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .text_size(px(9.5))
                                                .text_color(muted);
                                            let ticks = if range_db >= 20.0 {
                                                ["+24", "+16", "+8", "0", "-8", "-16", "-24"]
                                            } else {
                                                ["+12", "+8", "+4", "0", "-4", "-8", "-12"]
                                            };
                                            for t in ticks {
                                                axis = axis.child(t);
                                            }
                                            axis
                                        })
                                        .child(
                                            div()
                                                .w(px(10.0))
                                                .h_full()
                                                .rounded_full()
                                                .bg(rgba(0xffffff0a)),
                                        ),
                                )
                                .child(x_axis)
                                .when(is_hp_view, |this| {
                                    this.child(self.render_headphone_fr_legend("peq", &eq_ui, &eq_ui_snap, pal, locale))
                                })
                                .when(!is_hp_view, |this| {
                                    this.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child(crate::l(
                                                locale,
                                                "拖动节点 · Ctrl/⌘ 多选 · Shift 连选 · 拖空白框选",
                                                "Drag nodes to adjust frequency and gain",
                                            ))
                                            .child(if locale.is_en() {
                                                format!(
                                                    "BAND {:02} selected · Use knobs or table below to fine-tune",
                                                    sel_idx + 1
                                                )
                                            } else {
                                                format!(
                                                    "已选 {} · 双击空白添加",
                                                    selected_bands.len()
                                                )
                                            }),
                                    )
                                }),
                        )
                        // Right BAND 01 Rotary Knob Inspector
                        .child(
                            div()
                                .w(px(274.0))
                                .flex_shrink_0()
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .when(!show_inspector || is_hp_view, |d| d.hidden())
                                .gap(px(16.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(div().w(px(16.0)))
                                        .child({
                                            let b_opt = sel_band.clone();
                                            let on_tog = on_upd_band.clone();
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-insp-en",
                                                    self.id
                                                ))))
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(if sel_enabled { rgb(0x60a5fa) } else { muted })
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(mut b) = b_opt.clone()
                                                        && let Some(cb) = &on_tog
                                                    {
                                                        b.enabled = !b.enabled;
                                                        cb(sel_idx, b, w, a);
                                                    }
                                                })
                                                .child(format!("⏻  BAND {:02}", sel_idx + 1))
                                        })
                                        .child({
                                            let on_rm = on_eq_op.clone();
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-insp-rm",
                                                    self.id
                                                ))))
                                                .p(px(4.0))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_rm {
                                                        cb(DspEqOp::RemoveBand(sel_idx), w, a);
                                                    }
                                                })
                                                .child(ui_svg_icon(ui_svgs::TRASH, px(13.0), muted))
                                        }),
                                )
                                .child({
                                    let id = format!("{}-peq-insp-filter", self.id);
                                    let open = parameter_editor.read(cx).dropdown.as_deref() == Some(id.as_str());
                                    let band = sel_band.clone().unwrap_or_else(|| EqBandModel::peak(1000., 0., 1.));
                                    div().w(px(118.)).mx_auto().child(eq_parameter_edit::filter(parameter_editor.clone(), id, sel_idx, &band, pal, locale).disabled(sel_band.is_none()).open(open).w_full())
                                })
                                .child(
                                    div()
                                        .mx_auto()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .child(crate::l(
                                            locale,
                                            "上下拖动或滚轮调节 · Shift 精调 · 方向键微调",
                                            "Drag or scroll · Shift for precision · Arrow keys",
                                        )),
                                )
                                .child(div().w_full().h(px(1.0)).bg(border_c))
                                .child({
                                    let b_fd = sel_band.clone();
                                    let b_fu = sel_band.clone();
                                    let b_gd = sel_band.clone();
                                    let b_gu = sel_band.clone();
                                    let b_qd = sel_band.clone();
                                    let b_qu = sel_band.clone();
                                    let on_fd = on_upd_band.clone();
                                    let on_fu = on_upd_band.clone();
                                    let on_gd = on_upd_band.clone();
                                    let on_gu = on_upd_band.clone();
                                    let on_qd = on_upd_band.clone();
                                    let on_qu = on_upd_band.clone();
                                    let wrap_knob = |key: &'static str,
                                                     knob: gpui::Div,
                                                     dn: Box<dyn Fn(&mut Window, &mut App)>,
                                                     up: Box<dyn Fn(&mut Window, &mut App)>| {
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(knob)
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-knob-{key}-dn",
                                                                self.id
                                                            ))))
                                                            .px(px(6.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .text_size(px(10.5))
                                                            .text_color(muted)
                                                            .cursor_pointer()
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| dn(w, a))
                                                            .child("−"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-knob-{key}-up",
                                                                self.id
                                                            ))))
                                                            .px(px(6.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .text_size(px(10.5))
                                                            .text_color(muted)
                                                            .cursor_pointer()
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| up(w, a))
                                                            .child("+"),
                                                    ),
                                            )
                                    };
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_start()
                                        .gap(px(8.0))
                                        .child(wrap_knob(
                                            "freq",
                                            render_knob(
                                                "freq", eq_parameter_knob::Parameter::Frequency, sel_freq,
                                            ),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_fd.clone()
                                                    && let Some(cb) = &on_fd
                                                {
                                                    b.frequency = eq_parameter_knob::Parameter::Frequency.nudge(b.frequency,-1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_fu.clone()
                                                    && let Some(cb) = &on_fu
                                                {
                                                    b.frequency = eq_parameter_knob::Parameter::Frequency.nudge(b.frequency,1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                        ))
                                        .child(wrap_knob(
                                            "gain",
                                            render_knob(
                                                "gain", eq_parameter_knob::Parameter::Gain, sel_gain,
                                            ),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_gd.clone()
                                                    && let Some(cb) = &on_gd
                                                {
                                                    b.gain = eq_parameter_knob::Parameter::Gain.nudge(b.gain,-1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_gu.clone()
                                                    && let Some(cb) = &on_gu
                                                {
                                                    b.gain = eq_parameter_knob::Parameter::Gain.nudge(b.gain,1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                        ))
                                        .child(wrap_knob(
                                            "q",
                                            render_knob(
                                                "q", eq_parameter_knob::Parameter::Q, sel_q,
                                            ),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_qd.clone()
                                                    && let Some(cb) = &on_qd
                                                {
                                                    b.q = eq_parameter_knob::Parameter::Q.nudge(b.q,-1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_qu.clone()
                                                    && let Some(cb) = &on_qu
                                                {
                                                    b.q = eq_parameter_knob::Parameter::Q.nudge(b.q,1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                        ))
                                }),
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
                                .gap(px(12.0))
                                .child({
                                    let on_ov = on_ov_op.clone();
                                    let fft_on = model.overview.fft_enabled;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-fft",
                                            self.id
                                        ))))
                                        .text_color(if fft_on { rgb(0x60a5fa) } else { muted })
                                        .font_weight(FontWeight::BOLD)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_ov {
                                                cb(DspOverviewOp::ToggleFft(!fft_on), w, a);
                                            }
                                        })
                                        .child(if fft_on {
                                            crate::l(locale, "∿  分析器  开", "∿  Analyzer On")
                                        } else {
                                            crate::l(locale, "∿  分析器  关", "∿  Analyzer Off")
                                        })
                                })
                                .when(!is_hp_view && model.overview.fft_enabled, |d| d.child(eq_spectrum::controls(spectrum_state.clone(), &format!("{}-peq", self.id), model, on_ov_op.clone(), pal, locale, cx)))
                                .child({
                                    let on_view = on_eq_op.clone();
                                    let active = effective_view == EqResponseView::Dsp;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-resp-dsp",
                                            self.id
                                        ))))
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if active { rgba(0xffffff12) } else { rgba(0x00000000) })
                                        .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                                        .text_color(if active { ink } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_view {
                                                cb(DspEqOp::SetResponseView(EqResponseView::Dsp), w, a);
                                            }
                                        })
                                        .child(crate::l(locale, "DSP 响应", "DSP Response"))
                                })
                                .child({
                                    let on_view = on_eq_op.clone();
                                    let active = is_hp_view;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-resp-hp",
                                            self.id
                                        ))))
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if active { rgba(0xffffff12) } else { rgba(0x00000000) })
                                        .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                                        .text_color(if active { ink } else { muted })
                                        .when(!has_fr, |this| this.opacity(0.42).cursor_default())
                                        .when(has_fr, |this| {
                                            this.cursor_pointer().on_mouse_down(
                                                MouseButton::Left,
                                                move |_, w, a| {
                                                    if let Some(cb) = &on_view {
                                                        cb(
                                                            DspEqOp::SetResponseView(
                                                                EqResponseView::Headphone,
                                                            ),
                                                            w,
                                                            a,
                                                        );
                                                    }
                                                },
                                            )
                                        })
                                        .child(crate::l(locale, "耳机频响", "Headphone FR"))
                                })
                                .child({
                                    let on_csv = on_eq_op.clone();
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-autoeq-csv",
                                            self.id
                                        ))))
                                        .cursor_pointer()
                                        .text_color(rgb(0x60a5fa))
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_csv {
                                                cb(DspEqOp::ImportAutoEqCsv, w, a);
                                            }
                                        })
                                        .child(crate::l(locale, "导入 AutoEq CSV", "Import AutoEq CSV"))
                                })
                                .when_some(model.headphone_fr.as_ref(), |this, fr| {
                                    let on_clear = on_eq_op.clone();
                                    this.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(rgba(0xffffff08))
                                            .text_size(px(10.5))
                                            .text_color(ink)
                                            .child(if locale.is_en() {
                                                format!(
                                                    "{} · AutoEq {} col",
                                                    fr.source_name,
                                                    fr.source_column.localized_label(locale)
                                                )
                                            } else {
                                                format!(
                                                    "{} · AutoEq {} 列",
                                                    fr.source_name,
                                                    fr.source_column.label()
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id(ElementId::Name(SharedString::from(format!(
                                                "{}-peq-autoeq-clear",
                                                self.id
                                            ))))
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(rgba(0xffffff08))
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                if let Some(cb) = &on_clear {
                                                    cb(DspEqOp::ClearAutoEqCsv, w, a);
                                                }
                                            })
                                            .child(crate::l(locale, "清除", "Clear")),
                                    )
                                })
                                .child({
                                    
                                    let on_ap = on_eq_op.clone();
                                    let is_auto = model.eq_auto_preamp;
                                    let rec=format!("{}-peq-auto-preamp",self.id);
                                    div()
                                        .on_children_prepainted(move|b,_,cx|crate::audit::record(rec.clone(),b,cx))
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-auto-preamp",
                                            self.id
                                        ))))
                                        .cursor_pointer()
                                        .text_color(if is_auto { rgb(0x60a5fa) } else { muted })
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            let next = !is_auto;
                                            if let Some(cb) = &on_ap {
                                                cb(DspEqOp::ToggleAutoPreamp(next), w, a);
                                            }
                                        })
                                        .child(if is_auto {
                                            crate::l(locale, "●  自动补偿", "●  Auto Preamp")
                                        } else {
                                            crate::l(locale, "○  自动补偿", "○  Auto Preamp")
                                        })
                                })
                                .child({
                                    let on_pre_dn = on_preamp.clone();
                                    let on_pre_up = on_preamp.clone();
                                    let cur_pre = model.eq_preamp_db;
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-pre-dn",
                                                    self.id
                                                ))))
                                                .px(px(4.0))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_pre_dn {
                                                        cb((cur_pre - 0.5).clamp(EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB), w, a);
                                                    }
                                                })
                                                .child("−"),
                                        )
                                        .child(if locale.is_en() {
                                            format!("Preamp  {:.1}  dB", (cur_pre * 10.).round() / 10.)
                                        } else {
                                            format!("前级  {:.1}  dB", (cur_pre * 10.).round() / 10.)
                                        })
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-pre-up",
                                                    self.id
                                                ))))
                                                .px(px(4.0))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_pre_up {
                                                        cb((cur_pre + 0.5).clamp(EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB), w, a);
                                                    }
                                                })
                                                .child("+"),
                                        )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(0x4ade80))
                                .child(crate::l(locale, "•  DSP 已同步", "•  DSP Synced")),
                        ),
                )
                .when_some(model.fr_import_error.as_ref(), |this, err| {
                    this.child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(border_c)
                            .text_size(px(11.0))
                            .text_color(rgb(0xf87171))
                            .child(err.clone()),
                    )
                })
                .child(band_table),
        )
    }

    /// `输出` tab matching Electron `46_dsp_output.png`:
    /// Save bar + Left `场景输出设置` card (Headroom / 升频策略 / 输出采样率 / 重采样质量 / 安全限幅)
    /// + Right `设备缓冲` card (实际缓冲 / 输出延迟 / 设备采样率 / slider / 请求缓冲大小 / 应用缓冲).
    fn render_output_tab(&self, pal: &WorkspacePalette, locale: crate::UiLocale) -> gpui::Div {
        let model = &self.model;
        let out = &model.output_stage;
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

        let current_scene_name = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Default".to_string());

        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_revert = self.actions.on_revert.clone();
        let on_apply = self.actions.on_apply.clone();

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
                                crate::l(locale, "未保存更改", "Unsaved changes")
                            } else {
                                crate::l(locale, "已保存", "Saved")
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
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(crate::l(locale, "场景", "Scene")),
                    )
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
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(current_scene_name.clone()),
                    )
                    .child(
                        BohrButton::new(format!("{}-out-undo", self.id), "↺")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .disabled(!model.can_undo)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_undo {
                                    cb(w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-out-redo", self.id), "↻")
                            .size(BohrButtonSize::Sm)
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
                            format!("{}-out-revert", self.id),
                            crate::l(locale, "还原", "Revert"),
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_revert {
                                cb(w, a);
                            }
                        }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-out-apply", self.id),
                            crate::l(locale, "保存更改", "Save changes"),
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(if model.dirty {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_apply {
                                cb(w, a);
                            }
                        }),
                    ),
            );

        let emit_out = |next: DspOutputStageModel,
                        cb: &Option<Rc<dyn Fn(DspOutputStageModel, &mut Window, &mut App)>>,
                        w: &mut Window,
                        a: &mut App| {
            if let Some(cb) = cb {
                cb(next, w, a);
            }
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
                                    .child(crate::l(locale, "场景输出设置", "Scene Output Settings")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!("Belongs to scene \"{current_scene_name}\"; applied after saving changes.")
                                    } else {
                                        format!("属于场景「{current_scene_name}」，保存更改后应用。")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(if model.dirty {
                                crate::l(locale, "•  待保存", "•  Pending")
                            } else {
                                crate::l(locale, "•  已应用", "•  Applied")
                            }),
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
                            .child(crate::l(locale, "Headroom 数字余量管理", "Digital Headroom")),
                    )
                    .child(div().text_size(px(11.5)).text_color(muted).child(
                        crate::l(
                            locale,
                            "在 DSP 与重采样前预留衰减余量（推荐 -3.0 dB），消除插值过冲削波 (ISP)。",
                            "Reserve attenuation headroom before DSP and resampling (-3.0 dB recommended) to prevent inter-sample peak (ISP) clipping.",
                        ),
                    ))
                    .child(
                        BohrSwitch::new(
                            format!("{}-out-headroom", self.id),
                            out.headroom_enabled,
                        )
                        .size(BohrSwitchSize::Md)
                        .subtle_off(true)
                        .on_toggle({
                            let base = out.clone();
                            let cb = self.actions.on_update_output_stage.clone();
                            move |v, w, a| {
                                let mut next = base.clone();
                                next.headroom_enabled = v;
                                emit_out(next, &cb, w, a);
                            }
                        }),
                    )
                    .when(out.headroom_enabled, |el| {
                        let base = out.clone();
                        let cb = self.actions.on_update_output_stage.clone();
                        el.child(labeled_slider_row(
                            format!("{}-out-hr-db", self.id),
                            crate::l(locale, "余量衰减幅度", "Headroom attenuation"),
                            "dB",
                            out.headroom_gain_db,
                            -12.0,
                            0.0,
                            0.5,
                            false,
                            move |v, w, a| {
                                let mut next = base.clone();
                                next.headroom_gain_db = v;
                                emit_out(next, &cb, w, a);
                            },
                            pal,
                        ))
                    }),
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
                                    .child(crate::l(locale, "升频策略模式", "Upsampling Mode")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "跟随设备，或选择固定频率、最高 PCM 与整数倍升频。",
                                        "Follow device, or pick a fixed rate, max PCM, or integer multiple.",
                                    )),
                            ),
                    )
                    .child({
                        let mut bar = div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0));
                        for mode in DspOutputTargetRateMode::ALL {
                            let active = out.target_rate_mode == *mode;
                            let base = out.clone();
                            let cb = self.actions.on_update_output_stage.clone();
                            let m_copy = *mode;
                            bar = bar.child(
                                BohrButton::new(
                                    format!("{}-out-mode-{}", self.id, mode.as_str()),
                                    mode.localized_label(locale),
                                )
                                .size(BohrButtonSize::Sm)
                                .active(active)
                                .on_click(move |_, w, a| {
                                    let mut next = base.clone();
                                    next.target_rate_mode = m_copy;
                                    emit_out(next, &cb, w, a);
                                }),
                            );
                        }
                        bar
                    }),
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
                                    .child(crate::l(locale, "输出采样率", "Output Sample Rate")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "默认跟随设备；固定后由 DSP 重采样到目标采样率。",
                                        "Follows device by default; when fixed, DSP resamples to the target rate.",
                                    )),
                            ),
                    )
                    .child({
                        let mut bar = div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                BohrButton::new(
                                    format!("{}-out-sr-dev", self.id),
                                    crate::l(locale, "跟随设备", "Follow device"),
                                )
                                .size(BohrButtonSize::Sm)
                                .active(out.target_rate_mode == DspOutputTargetRateMode::Device)
                                .on_click({
                                    let base = out.clone();
                                    let cb = self.actions.on_update_output_stage.clone();
                                    move |_, w, a| {
                                        let mut next = base.clone();
                                        next.target_rate_mode = DspOutputTargetRateMode::Device;
                                        emit_out(next, &cb, w, a);
                                    }
                                }),
                            );
                        for (hz, lbl) in [
                            (44_100_u32, "44.1 kHz"),
                            (48_000, "48 kHz"),
                            (88_200, "88.2 kHz"),
                            (96_000, "96 kHz"),
                            (176_400, "176.4 kHz"),
                            (192_000, "192 kHz"),
                        ] {
                            let active = out.target_rate_mode == DspOutputTargetRateMode::Fixed
                                && out.fixed_sample_rate_hz == hz;
                            let base = out.clone();
                            let cb = self.actions.on_update_output_stage.clone();
                            bar = bar.child(
                                BohrButton::new(format!("{}-out-sr-{hz}", self.id), lbl)
                                    .size(BohrButtonSize::Sm)
                                    .active(active)
                                    .on_click(move |_, w, a| {
                                        let mut next = base.clone();
                                        next.target_rate_mode = DspOutputTargetRateMode::Fixed;
                                        next.fixed_sample_rate_hz = hz;
                                        emit_out(next, &cb, w, a);
                                    }),
                            );
                        }
                        bar
                    }),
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
                                    .child(crate::l(locale, "重采样质量", "Resampler Quality")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "仅在采样率改变时生效；更高质量需要更多计算资源。",
                                        "Applied only when sample rate changes; higher quality uses more CPU.",
                                    )),
                            ),
                    )
                    .child({
                        let mut bar = div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0));
                        for q in DspResamplerQuality::ALL {
                            let active = out.resampler_quality == *q;
                            let base = out.clone();
                            let cb = self.actions.on_update_output_stage.clone();
                            let q_copy = *q;
                            bar = bar.child(
                                BohrButton::new(
                                    format!("{}-out-qual-{}", self.id, q.as_str()),
                                    q.localized_label(locale),
                                )
                                .size(BohrButtonSize::Sm)
                                .active(active)
                                .on_click(move |_, w, a| {
                                    let mut next = base.clone();
                                    next.resampler_quality = q_copy;
                                    emit_out(next, &cb, w, a);
                                }),
                            );
                        }
                        bar
                    }),
            )
            // 相位与抖动
            .child(labeled_select_row(
                format!("{}-out-phase", self.id),
                crate::l(locale, "滤波器相位响应", "Filter Phase Response"),
                crate::l(locale, "线性相位、中间相位或最小相位滤波特征", "Linear, intermediate, or minimum-phase filter characteristic"),
                out.resampler_phase.as_str(),
                DspResamplerPhase::ALL
                    .iter()
                    .map(|p| SelectOption::new(p.as_str(), p.localized_label(locale)))
                    .collect(),
                model.open_dropdown.as_deref() == Some("out-phase"),
                false,
                {
                    let on_tog = self.actions.on_toggle_dropdown.clone();
                    move |open, w, a| {
                        if let Some(cb) = &on_tog {
                            cb(open.then(|| "out-phase".into()), w, a);
                        }
                    }
                },
                {
                    let base = out.clone();
                    let cb = self.actions.on_update_output_stage.clone();
                    move |v, w, a| {
                        if let Some(phase) = DspResamplerPhase::ALL.iter().copied().find(|p| p.as_str() == v.as_ref()) {
                            let mut next = base.clone();
                            next.resampler_phase = phase;
                            emit_out(next, &cb, w, a);
                        }
                    }
                },
                pal,
            ))
            .child(labeled_select_row(
                format!("{}-out-dither", self.id),
                crate::l(locale, "量化抖动 (Dither)", "Dither"),
                crate::l(locale, "降低 16-bit/24-bit 截断产生的量化失真", "Reduce quantization distortion when truncating to 16-bit/24-bit"),
                out.dither.as_str(),
                DspDitherMode::ALL
                    .iter()
                    .map(|d| SelectOption::new(d.as_str(), d.localized_label(locale)))
                    .collect(),
                model.open_dropdown.as_deref() == Some("out-dither"),
                false,
                {
                    let on_tog = self.actions.on_toggle_dropdown.clone();
                    move |open, w, a| {
                        if let Some(cb) = &on_tog {
                            cb(open.then(|| "out-dither".into()), w, a);
                        }
                    }
                },
                {
                    let base = out.clone();
                    let cb = self.actions.on_update_output_stage.clone();
                    move |v, w, a| {
                        if let Some(dither) = DspDitherMode::ALL.iter().copied().find(|d| d.as_str() == v.as_ref()) {
                            let mut next = base.clone();
                            next.dither = dither;
                            emit_out(next, &cb, w, a);
                        }
                    }
                },
                pal,
            ))
            // 安全限幅
            .child(labeled_switch_row(
                format!("{}-out-clamp", self.id),
                crate::l(locale, "安全限幅 (Safety Clamp)", "Safety Clamp"),
                crate::l(locale, "将 PCM 输出限制在数字满幅范围内，防止削波。", "Clamp PCM output to digital full scale to prevent clipping."),
                out.safety_clamp,
                false,
                {
                    let base = out.clone();
                    let cb = self.actions.on_update_output_stage.clone();
                    move |v, w, a| {
                        let mut next = base.clone();
                        next.safety_clamp = v;
                        emit_out(next, &cb, w, a);
                    }
                },
                pal,
            ));

        let req_buf = if model.requested_buffer_frames > 0 {
            model.requested_buffer_frames
        } else {
            out.requested_buffer_frames
        };
        let slider_val = if req_buf == 0 {
            1024.0
        } else {
            (req_buf as f64).clamp(64.0, 32768.0)
        };
        let on_buf_draft = self.actions.on_set_buffer_draft.clone();
        let on_buf_apply = self.actions.on_apply_buffer.clone();
        let on_tog_buf = self.actions.on_toggle_dropdown.clone();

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
                                    .child(crate::l(locale, "设备缓冲", "Device Buffer")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "在响应速度与播放稳定性之间取得平衡。",
                                        "Balance responsiveness and playback stability.",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x4ade80))
                            .child(crate::l(locale, "•  设备 · 立即应用", "•  Device · Immediate")),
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
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(locale, "实际缓冲", "Actual Buffer")),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(
                                        out.actual_buffer_frames
                                            .filter(|v| *v > 0)
                                            .map(|v| {
                                                if locale.is_en() {
                                                    format!("{v} frames")
                                                } else {
                                                    format!("{v} 帧")
                                                }
                                            })
                                            .unwrap_or_else(|| {
                                                crate::l(locale, "—  未报告", "—  Unreported").into()
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(locale, "输出延迟", "Output Latency")),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(
                                        out.output_latency_ms
                                            .filter(|v| *v > 0.0)
                                            .map(|v| format!("{v:.1} ms"))
                                            .unwrap_or_else(|| "—  ms".into()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(locale, "设备采样率", "Device Rate")),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(
                                        out.actual_sample_rate_hz
                                            .filter(|r| *r > 0)
                                            .map(|r| format!("{:.1} kHz", r as f64 / 1000.0))
                                            .unwrap_or_else(|| "— kHz".into()),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(labeled_slider_row(
                        format!("{}-out-buf-slider", self.id),
                        crate::l(locale, "缓冲帧数调节", "Buffer Frame Adjustment"),
                        crate::l(locale, "帧", "frames"),
                        slider_val,
                        64.0,
                        32768.0,
                        64.0,
                        false,
                        {
                            let cb = on_buf_draft.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    cb(v.round() as u32, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_between()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child(crate::l(locale, "64 · 更低延迟", "64 · Lower latency"))
                            .child(crate::l(locale, "32768 · 更高稳定性", "32768 · Higher stability")),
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
                            .child(crate::l(locale, "请求缓冲大小", "Requested Buffer Size")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                BohrSelect::new(
                                    format!("{}-out-buf-sel", self.id),
                                    req_buf.to_string(),
                                    [
                                        ("0", crate::l(locale, "自动 · 由驱动决定", "Auto · Driver default")),
                                        ("128", crate::l(locale, "128 帧", "128 frames")),
                                        ("256", crate::l(locale, "256 帧", "256 frames")),
                                        ("512", crate::l(locale, "512 帧", "512 frames")),
                                        ("1024", crate::l(locale, "1024 帧", "1024 frames")),
                                        ("2048", crate::l(locale, "2048 帧", "2048 frames")),
                                        ("4096", crate::l(locale, "4096 帧", "4096 frames")),
                                        ("8192", crate::l(locale, "8192 帧", "8192 frames")),
                                    ]
                                    .into_iter()
                                    .map(|(id, lbl)| SelectOption::new(id, lbl))
                                    .collect(),
                                )
                                .flex_1()
                                .open(model.open_dropdown.as_deref() == Some("out-buf"))
                                .on_toggle(move |open, w, a| {
                                    if let Some(cb) = &on_tog_buf {
                                        cb(open.then(|| "out-buf".into()), w, a);
                                    }
                                })
                                .on_select(move |val, w, a| {
                                    if let Some(cb) = &on_buf_draft
                                        && let Ok(n) = val.parse::<u32>()
                                    {
                                        cb(n, w, a);
                                    }
                                }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-out-buf-apply", self.id),
                                    crate::l(locale, "✓  应用缓冲", "✓  Apply Buffer"),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Primary)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_buf_apply {
                                        cb(req_buf, w, a);
                                    }
                                }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child(if req_buf == 0 {
                                crate::l(locale, "由驱动选择缓冲时长", "Buffer duration chosen by driver").to_string()
                            } else if locale.is_en() {
                                format!("Will request {req_buf}-frame hardware buffer")
                            } else {
                                format!("将请求 {req_buf} 帧硬件缓冲")
                            }),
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
                    .child(crate::l(
                        locale,
                        "ⓘ  应用缓冲会重新打开输出设备，播放可能短暂停止；驱动可能采用不同于请求的实际值。",
                        "ⓘ  Applying the buffer reopens the output device and may briefly pause playback; the driver may choose an actual value different from what was requested.",
                    )),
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
    fn render_library_tab(&self, pal: &WorkspacePalette, locale: crate::UiLocale) -> gpui::Div {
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
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_revert = self.actions.on_revert.clone();
        let on_apply = self.actions.on_apply.clone();

        let current_scene_name = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Default".to_string());
        let selected_node = model
            .selected_node_id
            .as_ref()
            .and_then(|id| model.nodes.iter().find(|n| &n.id == id))
            .or_else(|| model.nodes.first());
        let target_node_id = selected_node.map(|n| n.id.clone()).unwrap_or_default();
        let target_node_label = selected_node
            .map(|n| n.kind.localized_label(locale))
            .unwrap_or_else(|| crate::l(locale, "未选定节点", "No node selected"));
        let target_supports_bind = selected_node.is_some_and(|n| {
            matches!(
                n.kind,
                DspNodeKind::Equalizer | DspNodeKind::Convolver | DspNodeKind::Vst3Plugin
            )
        });

        let count_kind = |kind: &str| model.assets.iter().filter(|a| a.kind == kind).count();
        let query_lc = model.asset_query.trim().to_ascii_lowercase();
        let filtered_assets: Vec<&DspAssetSummary> = model
            .assets
            .iter()
            .filter(|a| model.asset_filter == "all" || a.kind == model.asset_filter)
            .filter(|a| {
                query_lc.is_empty()
                    || a.name.to_ascii_lowercase().contains(&query_lc)
                    || a.file_name.to_ascii_lowercase().contains(&query_lc)
            })
            .collect();

        let mut assets_panel = div().flex().flex_col().gap(px(8.0));
        if filtered_assets.is_empty() {
            assets_panel = assets_panel.child(
                div()
                    .w_full()
                    .h(px(180.0))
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
                            .child(if model.assets.is_empty() {
                                crate::l(locale, "资料库还是空的", "The library is empty")
                            } else {
                                crate::l(locale, "当前筛选下没有匹配的资料", "No matching assets under current filter")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(crate::l(
                                locale,
                                "导入房间 / 耳机的脉冲响应 (IR) 或 REW、Equalizer APO、AutoEq 校正文件。",
                                "Import room/headphone impulse responses (IR) or REW, Equalizer APO, or AutoEq correction files.",
                            )),
                    ),
            );
        } else {
            for asset in &filtered_assets {
                let aid_bind = asset.id.clone();
                let aid_del = asset.id.clone();
                let nid_bind = target_node_id.clone();
                let on_bind = self.actions.on_library_op.clone();
                let on_del = self.actions.on_library_op.clone();
                let kind_lbl = match asset.kind.as_str() {
                    "convolverIr" => crate::l(locale, "脉冲响应", "Impulse Response"),
                    "correctionProfile" => crate::l(locale, "EQ 校正", "EQ Correction"),
                    "vst3Preset" => crate::l(locale, "VST3 预设", "VST3 Preset"),
                    "vst3State" => crate::l(locale, "VST3 状态", "VST3 State"),
                    other => other,
                };
                assets_panel = assets_panel.child(
                    div()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(8.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border_c)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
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
                                        .child(asset.name.clone()),
                                )
                                .child(div().text_size(px(11.0)).text_color(muted).child(
                                    if locale.is_en() {
                                        format!(
                                            "{kind_lbl} · {} · {} KB · {} refs",
                                            asset.file_name,
                                            (asset.bytes / 1024).max(1),
                                            asset.ref_count
                                        )
                                    } else {
                                        format!(
                                            "{kind_lbl} · {} · {} KB · 引用 {} 次",
                                            asset.file_name,
                                            (asset.bytes / 1024).max(1),
                                            asset.ref_count
                                        )
                                    },
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    BohrButton::new(
                                        format!("{}-asset-bind-{}", self.id, asset.id),
                                        crate::l(locale, "绑定到当前节点", "Bind to selected node"),
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .disabled(target_node_id.is_empty())
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_bind {
                                            cb(DspLibraryOp::BindAsset(aid_bind.clone(), nid_bind.clone()), w, a);
                                        }
                                    }),
                                )
                                .child(
                                    BohrButton::new(
                                        format!("{}-asset-remove-{}", self.id, asset.id),
                                        crate::l(locale, "删除", "Delete"),
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_del {
                                            cb(DspLibraryOp::RemoveAsset(aid_del.clone()), w, a);
                                        }
                                    }),
                                ),
                        ),
                );
            }
        }

        let mut roots_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0));
        for root in &model.vst3_scan_roots {
            let root_del = root.clone();
            let on_rm_root = self.actions.on_vst3_op.clone();
            roots_row = roots_row.child(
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
                    .child(ThemeIcon::new(ThemeIconSlot::LibraryFolder).size(px(13.0)).color(muted))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(root.clone()),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!("{}-rm-root-{}", self.id, root))))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_rm_root {
                                    cb(DspVst3Op::RemoveRoot(root_del.clone()), w, a);
                                }
                            })
                            .child("×"),
                    ),
            );
        }
        let on_add_root = self.actions.on_vst3_op.clone();
        roots_row = roots_row.child(
            BohrButton::new(
                format!("{}-vst3-add-root", self.id),
                crate::l(locale, "＋ 添加目录", "+ Add folder"),
            )
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Secondary)
            .on_click(move |_, w, a| {
                if let Some(cb) = &on_add_root {
                    cb(DspVst3Op::AddRoot, w, a);
                }
            }),
        );

        let mut vst3_list = div().flex().flex_col().gap(px(8.0));
        if model.vst3_catalog.is_empty() {
            vst3_list = vst3_list.child(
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
                            .child(crate::l(locale, "尚未扫描结果", "No scan results yet")),
                    ),
            );
        } else {
            for slot in &model.vst3_catalog {
                let is_q = slot.quarantined || slot.status == "quarantined";
                let cid_unq = slot.catalog_id.clone();
                let cid_en = slot.catalog_id.clone();
                let on_unq = self.actions.on_vst3_op.clone();
                let on_en = self.actions.on_vst3_op.clone();
                let on_assign = self.actions.on_assign_vst3.clone();
                let cid_ass = slot.catalog_id.clone();
                let nid_ass = target_node_id.clone();
                let can_assign_vst3 = selected_node.is_some_and(|n| n.kind == DspNodeKind::Vst3Plugin);
                vst3_list = vst3_list.child(
                    div()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(8.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(if is_q { rgb(0xf59e0b) } else { border_c })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child(format!("{} · {}", slot.name, slot.vendor)),
                                        )
                                        .when(slot.has_editor, |el| {
                                            el.child(super::badge_pill(
                                                crate::l(locale, "原生界面", "Native UI"),
                                                pal.primary,
                                                pal.primary_soft,
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(if is_q { rgb(0xfbbf24) } else { muted })
                                        .child(if locale.is_en() {
                                            format!("{} · Status: {}", slot.path, slot.status)
                                        } else {
                                            format!("{} · 状态: {}", slot.path, slot.status)
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .when(is_q, |el| {
                                    el.child(
                                        BohrButton::new(
                                            format!("{}-lib-unq-{}", self.id, slot.catalog_id),
                                            crate::l(locale, "解除隔离", "Unquarantine"),
                                        )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_unq {
                                                cb(DspVst3Op::Unquarantine(cid_unq.clone()), w, a);
                                            }
                                        }),
                                    )
                                })
                                .child({
                                    let slot_enabled = slot.enabled;
                                    BohrButton::new(
                                        format!("{}-lib-en-{}", self.id, slot.catalog_id),
                                        if slot_enabled {
                                            crate::l(locale, "禁用", "Disable")
                                        } else {
                                            crate::l(locale, "启用", "Enable")
                                        },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_en {
                                            cb(DspVst3Op::SetPluginEnabled(cid_en.clone(), !slot_enabled), w, a);
                                        }
                                    })
                                })
                                .when(can_assign_vst3, |el| {
                                    el.child(
                                        BohrButton::new(
                                            format!("{}-lib-bindv3-{}", self.id, slot.catalog_id),
                                            crate::l(locale, "加载到节点", "Load into node"),
                                        )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Primary)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_assign {
                                                cb(nid_ass.clone(), cid_ass.clone(), w, a);
                                            }
                                        }),
                                    )
                                }),
                        ),
                );
            }
        }

        let on_imp_ir = self.actions.on_library_op.clone();
        let on_imp_eq = self.actions.on_library_op.clone();
        let on_imp_v3p = self.actions.on_library_op.clone();
        let on_imp_v3s = self.actions.on_library_op.clone();
        let on_search_assets = self.actions.on_library_op.clone();
        let on_tog_vst3 = self.actions.on_vst3_op.clone();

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
                                        crate::l(locale, "未保存更改", "Unsaved changes")
                                    } else {
                                        crate::l(locale, "已保存", "Saved")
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
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(crate::l(locale, "场景", "Scene")),
                            )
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
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(current_scene_name.clone()),
                            )
                            .child(
                                BohrButton::new(format!("{}-lib-undo", self.id), "↺")
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .disabled(!model.can_undo)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_undo {
                                            cb(w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(format!("{}-lib-redo", self.id), "↻")
                                    .size(BohrButtonSize::Sm)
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
                                    format!("{}-lib-revert", self.id),
                                    crate::l(locale, "还原", "Revert"),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_revert {
                                        cb(w, a);
                                    }
                                }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-lib-apply", self.id),
                                    crate::l(locale, "保存更改", "Save changes"),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(if model.dirty {
                                    BohrButtonVariant::Primary
                                } else {
                                    BohrButtonVariant::Secondary
                                })
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_apply {
                                        cb(w, a);
                                    }
                                }),
                            ),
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
                                            .bg(if target_supports_bind { rgb(0x22c55e) } else { rgba(0x00000000) })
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
                                                    .child(if locale.is_en() {
                                                        format!(
                                                            "Bind Target · {target_node_label} · {current_scene_name}"
                                                        )
                                                    } else {
                                                        format!(
                                                            "绑定目标 · {target_node_label} · {current_scene_name}"
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child(if target_supports_bind {
                                                        crate::l(
                                                            locale,
                                                            "可直接点击下方资料的「绑定到当前节点」应用到效果链。",
                                                            "Click \"Bind to selected node\" on any asset below to apply it to the signal chain.",
                                                        )
                                                    } else {
                                                        crate::l(
                                                            locale,
                                                            "当前节点不使用外部资料。选择参数均衡器、卷积或 VST3 节点即可绑定。",
                                                            "This node does not use external assets. Select a Parametric EQ, Convolver, or VST3 node to bind.",
                                                        )
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-lib-gorack", self.id),
                                    crate::l(locale, "前往效果链", "Go to Rack"),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_go_rack {
                                        cb(AudioWorkspaceTab::DspRack, w, a);
                                    }
                                }),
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
                                                    .child(crate::l(locale, "校正资料", "Correction Assets")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(muted)
                                                    .child(model.assets.len().to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-ir-import", self.id),
                                                    crate::l(locale, "+  导入 IR", "+  Import IR"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_imp_ir {
                                                        cb(DspLibraryOp::ImportIr, w, a);
                                                    }
                                                }),
                                            )
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-imp-eq", self.id),
                                                    crate::l(locale, "+  导入 EQ 校正", "+  Import EQ Correction"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_imp_eq {
                                                        cb(DspLibraryOp::ImportCorrection, w, a);
                                                    }
                                                }),
                                            )
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-imp-v3p", self.id),
                                                    crate::l(locale, "+  VST3 预设", "+  VST3 Preset"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_imp_v3p {
                                                        cb(DspLibraryOp::ImportVst3Asset("vst3Preset".into()), w, a);
                                                    }
                                                }),
                                            )
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-imp-v3s", self.id),
                                                    crate::l(locale, "+  VST3 状态", "+  VST3 State"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_imp_v3s {
                                                        cb(DspLibraryOp::ImportVst3Asset("vst3State".into()), w, a);
                                                    }
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child({
                                        let mut bar = div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(8.0));
                                        for (key, lbl, cnt) in [
                                            ("all", crate::l(locale, "全部", "All"), model.assets.len()),
                                            ("convolverIr", crate::l(locale, "脉冲响应", "Impulse Response"), count_kind("convolverIr")),
                                            ("correctionProfile", crate::l(locale, "EQ 校正", "EQ Correction"), count_kind("correctionProfile")),
                                            ("vst3Preset", crate::l(locale, "VST3 预设", "VST3 Preset"), count_kind("vst3Preset")),
                                            ("vst3State", crate::l(locale, "VST3 状态", "VST3 State"), count_kind("vst3State")),
                                        ] {
                                            let active = model.asset_filter == key;
                                            let on_f = self.actions.on_library_op.clone();
                                            let k_str = key.to_string();
                                            bar = bar.child(
                                                BohrButton::new(
                                                    format!("{}-lib-f-{key}", self.id),
                                                    format!("{lbl}  {cnt}"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .active(active)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_f {
                                                        cb(DspLibraryOp::SetFilter(k_str.clone()), w, a);
                                                    }
                                                }),
                                            );
                                        }
                                        bar
                                    })
                                    .child(
                                        div().w(px(230.0)).child(
                                            SearchField::new(
                                                format!("{}-lib-search", self.id),
                                                model.asset_query.clone(),
                                            )
                                            .placeholder(crate::l(locale, "搜索资料...", "Search assets..."))
                                            .on_change(move |q, w, a| {
                                                if let Some(cb) = &on_search_assets {
                                                    cb(DspLibraryOp::SetQuery(q), w, a);
                                                }
                                            }),
                                        ),
                                    ),
                            )
                            .child(assets_panel),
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
                                                    .child(crate::l(locale, "插件管理", "Plugin Manager")),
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
                                                        BohrSwitch::new(
                                                            format!("{}-lib-vst3-en", self.id),
                                                            model.vst3_enabled,
                                                        )
                                                        .size(BohrSwitchSize::Md)
                                                        .subtle_off(true)
                                                        .on_toggle(move |v, w, a| {
                                                            if let Some(cb) = &on_tog_vst3 {
                                                                cb(DspVst3Op::ToggleEnabled(v), w, a);
                                                            }
                                                        }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(muted)
                                                            .child(crate::l(locale, "启用 VST3", "Enable VST3")),
                                                    ),
                                            )
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-lib-scan-vst3", self.id),
                                                    crate::l(locale, "↻  扫描插件", "↻  Scan Plugins"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_scan_vst3 {
                                                        cb(w, a);
                                                    }
                                                }),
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
                                                    .child(crate::l(locale, "扫描目录", "Scan Folders")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child(crate::l(
                                                        locale,
                                                        "插件仅在这些目录中查找",
                                                        "Plugins are searched only in these folders",
                                                    )),
                                            ),
                                    )
                                    .child(roots_row),
                            )
                            .child(vst3_list),
                    ),
            )
    }
}

impl Styled for AudioWorkspaceView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl AudioWorkspaceView {
    fn render_detached_placeholder(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Stateful<gpui::Div> {
        let on_focus = self.actions.on_focus_detached.clone();
        let on_dock = self.actions.on_dock_detached.clone();
        let focus_id = format!("{}-focus-detached-btn", self.id);
        let focus_audit = focus_id.clone();
        let dock_id = format!("{}-dock-detached-btn", self.id);
        let dock_audit = dock_id.clone();
        let mark_border = if pal.is_dark {
            rgba(0xffffff24)
        } else {
            rgba(0x0f172a24)
        };

        div()
            .id(format!("{}-detached-placeholder", self.id))
            .size_full()
            .p(px(24.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(
                div()
                    .size(px(56.0))
                    .mb(px(6.0))
                    .rounded_full()
                    .border_1()
                    .border_color(mark_border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(19.0))
                    .text_color(pal.fg_muted)
                    .child("❐"),
            )
            .child(
                div()
                    .text_size(px(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.fg)
                    .child(crate::l(
                        locale,
                        "DSP 工作台已在独立窗口中打开",
                        "DSP Workbench is open in a separate window",
                    )),
            )
            .child(
                div()
                    .max_w(px(380.0))
                    .text_center()
                    .text_size(px(13.0))
                    .line_height(px(21.0))
                    .text_color(pal.fg_muted)
                    .child(crate::l(
                        locale,
                        "草稿、试听与监测都在独立窗口中继续运行；收回后保持不变。",
                        "Drafts, audition, and monitoring continue running in the separate window and stay intact when docked back.",
                    )),
            )
            .child(
                div()
                    .mt(px(12.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(focus_audit.clone(), b, cx);
                            })
                            .child(
                                BohrButton::new(focus_id, crate::l(locale, "显示窗口", "Show Window"))
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_focus {
                                            cb(w, a);
                                        }
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(dock_audit.clone(), b, cx);
                            })
                            .child(
                                BohrButton::new(dock_id, crate::l(locale, "收回主窗口", "Dock to Main Window"))
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_dock {
                                            cb(w, a);
                                        }
                                    }),
                            ),
                    ),
            )
    }
}

impl RenderOnce for AudioWorkspaceView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = super::workspace_palette_for_window(window, cx);
        let locale = crate::ActiveLocaleState::current(cx);
        let bg = if self.embedded_console { gpui::Hsla::transparent_black() } else if pal.is_dark {
            hsla_from_rgb_u8(16, 18, 22, 1.0)
        } else {
            pal.bg
        };

        let (show_placeholder, _) = Self::detached_view_layout_for(&self.model, self.detached_host, locale);
        if show_placeholder {
            let placeholder = self.render_detached_placeholder(&pal, locale);
            let mut root = div()
                .id(self.id)
                .size_full()
                .bg(bg)
                .child(placeholder);
            use gpui::Refineable as _;
            root.style().refine(&self.style);
            return root.into_any_element();
        }
        if !self.embedded_console && dsp_nova::on(cx) {
            return self.nova_render(pal, locale, window, cx);
        }

        let header = self.render_header(&pal, locale);
        let body = match self.model.active_tab {
            AudioWorkspaceTab::Overview => self.render_overview_tab(&pal, locale, window, cx),
            AudioWorkspaceTab::Equalizer => self.render_equalizer_tab(window, cx, &pal).when(self.model.eq_mode==EqMode::Parametric,|el|el.child(self.render_opra_browser(&pal, locale, window, cx))),
            AudioWorkspaceTab::DspRack if self.embedded_console => self.console_rack_toolbar(&pal, locale),
            AudioWorkspaceTab::DspRack => self.render_dsp_rack(window, cx, &pal),
            AudioWorkspaceTab::Output => self.render_output_tab(&pal, locale),
            AudioWorkspaceTab::Library => self.render_library_tab(&pal, locale),
        };

        let mut root = div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pb(px(28.0))
            .size_full()
            .overflow_y_scroll()
            .bg(bg);
        use gpui::Refineable as _;
        root.style().refine(&self.style);
        root.when(self.embedded_console, |d| d.pb_0())
            .when(self.embedded_console && self.model.active_tab != AudioWorkspaceTab::DspRack, |d| d.py(px(24.)))
            .when(!self.embedded_console, |d| d.child(header.flex_shrink_0()))
            .child(body.when(self.embedded_console && self.model.active_tab == AudioWorkspaceTab::Equalizer && self.model.eq_mode == EqMode::Graphic,
                |d| d.flex_1().min_h_0()).when(!(self.embedded_console && self.model.active_tab == AudioWorkspaceTab::Equalizer && self.model.eq_mode == EqMode::Graphic),|d|d.flex_shrink_0()))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_frequency_curve_at_interpolates_in_log_space_and_rejects_out_of_range() {
        let curve = vec![
            EqResponsePoint {
                frequency: 100.0,
                db: 0.0,
            },
            EqResponsePoint {
                frequency: 1000.0,
                db: 6.0,
            },
        ];
        assert_eq!(sample_frequency_curve_at(&curve, 50.0), None);
        assert_eq!(sample_frequency_curve_at(&curve, 2000.0), None);
        assert_eq!(sample_frequency_curve_at(&curve, 100.0), Some(0.0));
        assert_eq!(sample_frequency_curve_at(&curve, 1000.0), Some(6.0));
        // Geometric midpoint (10^2.5 ≈ 316.227766 Hz) must interpolate linearly to +3.0 dB.
        let mid = (100.0_f64 * 1000.0_f64).sqrt();
        let sampled = sample_frequency_curve_at(&curve, mid).unwrap();
        assert!((sampled - 3.0).abs() < 1e-9, "got {sampled}");
    }

    #[test]
    fn compute_frequency_response_comparison_computes_r_eq_m_plus_h_without_preamp() {
        let imported = ImportedFrequencyResponseView {
            source_name: "HD650".into(),
            source_column: AutoEqSourceColumn::Smoothed,
            source_curve: vec![
                EqResponsePoint {
                    frequency: 100.0,
                    db: -2.0,
                },
                EqResponsePoint {
                    frequency: 1000.0,
                    db: 1.5,
                },
                EqResponsePoint {
                    frequency: 10_000.0,
                    db: -4.0,
                },
            ],
            target_curve: vec![
                EqResponsePoint {
                    frequency: 100.0,
                    db: 2.0,
                },
                EqResponsePoint {
                    frequency: 1000.0,
                    db: 0.0,
                },
                EqResponsePoint {
                    frequency: 10_000.0,
                    db: -2.0,
                },
            ],
        };
        // Preamp excluded (0.0 dB) even if model preamp is non-zero.
        let acoustic_bands = vec![EqBandModel {
            channel_mask: Some(u32::MAX),
            frequency: 1000.0,
            gain: 3.0,
            q: 1.4,
            filter_type: EqFilterType::Peak,
            enabled: true,
        }];
        let filter_response = compute_composite_response(
            &acoustic_bands,
            0.0,
            EqMode::Parametric,
            48_000.0,
            EQ_DEFAULT_POINT_COUNT,
        );
        let freqs = [20.0, 100.0, 1000.0, 10_000.0, 20_000.0];
        let cmp = compute_frequency_response_comparison(&imported, &filter_response, &freqs);
        // 20 Hz & 20 kHz are outside imported [100, 10_000] span and must be excluded.
        assert_eq!(cmp.source.len(), 3);
        assert_eq!(cmp.corrected.len(), 3);
        for i in 0..3 {
            let expected = cmp.source[i].db + cmp.combined_filter[i].db;
            assert!((cmp.corrected[i].db - expected).abs() < 1e-12);
        }
        assert!((cmp.combined_filter[1].db - 3.0).abs() < 0.05);
    }

    #[test]
    fn eq_ui_local_state_and_dsp_workspace_model_defaults_are_coherent() {
        let model = DspWorkspaceModel::default();
        assert_eq!(model.eq_response_view, EqResponseView::Dsp);
        assert!(model.headphone_fr.is_none());
        assert!(model.fr_import_error.is_none());
        assert!(model.vst3_enabled);

        let local = EqUiLocalState::default();
        assert!(local.show_measured_source);
        assert!(local.show_target_response);
        assert!(local.show_individual_filters);
        assert!(local.show_combined_filter);
        assert!(local.show_corrected_response);
    }

    #[test]
    fn empty_nodes_rack_inspector_keeps_rules_tab_reachable_and_gates_reset_button() {
        let mut model = DspWorkspaceModel {
            nodes: Vec::new(),
            selected_node_id: None,
            rack_inspector_tab: DspRackInspectorTab::Params,
            ..DspWorkspaceModel::default()
        };
        let (is_rules, show_reset) = AudioWorkspaceView::inspector_header_layout(&model, false);
        assert!(!is_rules);
        assert!(!show_reset);

        model.rack_inspector_tab = DspRackInspectorTab::SceneRules;
        let (is_rules_2, show_reset_2) =
            AudioWorkspaceView::inspector_header_layout(&model, false);
        assert!(is_rules_2);
        assert!(!show_reset_2);

        let (is_rules_with_node, show_reset_with_node) =
            AudioWorkspaceView::inspector_header_layout(&model, true);
        assert!(is_rules_with_node);
        assert!(!show_reset_with_node);

        model.rack_inspector_tab = DspRackInspectorTab::Params;
        let (is_rules_params_node, show_reset_params_node) =
            AudioWorkspaceView::inspector_header_layout(&model, true);
        assert!(!is_rules_params_node);
        assert!(show_reset_params_node);
    }

    #[test]
    fn detached_window_open_serde_defaults_false_and_selects_placeholder_or_dock_header() {
        let mut legacy = serde_json::to_value(DspWorkspaceModel::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("detachedWindowOpen");
        let parsed: DspWorkspaceModel = serde_json::from_value(legacy).unwrap();
        assert!(!parsed.detached_window_open);

        let mut model = DspWorkspaceModel::default();
        assert_eq!(
            AudioWorkspaceView::detached_view_layout(&model, false),
            (false, "❐  弹出窗口")
        );

        model.detached_window_open = true;
        model.dirty = true;
        model.audition.active = true;
        // Main host switches to detached placeholder while model keeps draft/audition state.
        assert_eq!(
            AudioWorkspaceView::detached_view_layout(&model, false),
            (true, "❐  弹出窗口")
        );
        // Detached host renders full workspace with dock action in header.
        assert_eq!(
            AudioWorkspaceView::detached_view_layout(&model, true),
            (false, "❐  收回")
        );
        assert!(model.dirty);
        assert!(model.audition.active);
    }

    #[test]
    fn vst3_editor_button_state_matrix_and_serde_defaults() {
        let legacy_slot: Vst3PluginSlotSummary = serde_json::from_value(serde_json::json!({
            "catalogId": "cid-1",
            "name": "ProEQ",
            "vendor": "Fab",
            "status": "ready",
            "path": "C:/VST3/ProEQ.vst3",
            "enabled": true,
            "quarantined": false
        }))
        .unwrap();
        assert!(!legacy_slot.has_editor);

        let mut legacy_node_val = serde_json::to_value(DspNodeView::new("vst-1", DspNodeKind::Vst3Plugin)).unwrap();
        let obj = legacy_node_val.as_object_mut().unwrap();
        obj.remove("vst3HasEditor");
        obj.remove("vst3EditorOpen");
        let parsed_node: DspNodeView = serde_json::from_value(legacy_node_val).unwrap();
        assert!(!parsed_node.vst3_has_editor);
        assert!(!parsed_node.vst3_editor_open);

        let mut model = DspWorkspaceModel::default();
        let eq_node = DspNodeView::new("eq-1", DspNodeKind::Equalizer);
        assert!(!vst3_editor_button_state(&model, &eq_node).visible);

        // 1. Unassigned node -> disabled with prompt hint.
        let mut node = DspNodeView::new("vst-1", DspNodeKind::Vst3Plugin);
        let st_unassigned = vst3_editor_button_state(&model, &node);
        assert!(st_unassigned.visible);
        assert!(!st_unassigned.enabled);
        assert_eq!(st_unassigned.label, "打开插件界面");
        assert!(st_unassigned.hint.is_some());

        // 2. Assigned without has_editor -> disabled with no-editor hint.
        node.vst3_catalog_id = Some("cid-no-gui".into());
        model.vst3_catalog.push(Vst3PluginSlotSummary {
            catalog_id: "cid-no-gui".into(),
            name: "ADelay".into(),
            vendor: "Steinberg".into(),
            status: "ready".into(),
            path: "adelay.vst3".into(),
            enabled: true,
            quarantined: false,
            has_editor: false,
        });
        let st_no_gui = vst3_editor_button_state(&model, &node);
        assert!(!st_no_gui.enabled);
        assert_eq!(
            st_no_gui.hint,
            Some("该插件未提供原生 GUI 编辑器")
        );

        // 3. Assigned with has_editor -> enabled, closed label.
        node.vst3_catalog_id = Some("cid-gui".into());
        model.vst3_catalog.push(Vst3PluginSlotSummary {
            catalog_id: "cid-gui".into(),
            name: "ProEQ".into(),
            vendor: "Fab".into(),
            status: "ready".into(),
            path: "proeq.vst3".into(),
            enabled: true,
            quarantined: false,
            has_editor: true,
        });
        let st_ready = vst3_editor_button_state(&model, &node);
        assert!(st_ready.enabled);
        assert!(!st_ready.is_open);
        assert_eq!(st_ready.label, "打开插件界面");
        assert_eq!(st_ready.hint, None);

        // 4. Open state -> "显示插件界面".
        node.vst3_editor_open = true;
        let st_open = vst3_editor_button_state(&model, &node);
        assert!(st_open.enabled);
        assert!(st_open.is_open);
        assert_eq!(st_open.label, "显示插件界面");

        // 5. Quarantined / disabled / global disabled / bypassed -> disabled.
        model.vst3_catalog[1].quarantined = true;
        assert!(!vst3_editor_button_state(&model, &node).enabled);
        model.vst3_catalog[1].quarantined = false;

        model.vst3_catalog[1].enabled = false;
        assert!(!vst3_editor_button_state(&model, &node).enabled);
        model.vst3_catalog[1].enabled = true;

        model.vst3_enabled = false;
        assert!(!vst3_editor_button_state(&model, &node).enabled);
        model.vst3_enabled = true;

        node.bypassed = true;
        assert!(!vst3_editor_button_state(&model, &node).enabled);
    }
}
