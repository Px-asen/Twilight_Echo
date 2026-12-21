use serde::{Deserialize, Serialize};
use twilight_theme::ThemeIconSlot;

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
