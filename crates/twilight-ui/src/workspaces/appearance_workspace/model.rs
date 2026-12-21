//! Data models, constants, 12-part metadata, 2D/3D projection math, Workshop editor state,
//! and action contracts for the native GPUI Appearance, Theme Studio & Theme Workshop workspace.

use crate::locale::{UiLocale, l};
use gpui::{App, Window};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use std::sync::{LazyLock, Mutex};
use twilight_theme::{
    AppBackgroundKind, AppBackgroundPage, AppFontRendering, AppearanceControlLayers,
    AppearanceDraft, AppearanceLayerScope, AppearanceLayerTone, AppearanceLayersSettings,
    BackgroundTextTone, CardAppearanceSettings, ComponentMaterialMode, ContrastDiagnostic,
    ContrastGuardMode, LiquidGlassSettings, SurfaceMaterial, THEME_SHELL_SLOT_IDS,
    THEME_SHELL_TRACK_IDS, ThemeAssetType, ThemeIconSlot, ThemeModes, ThemeProfileV2,
    ThemeShellGrid, ThemeShellGridArea, ThemeShellLayout, ThemeShellNavigationMode,
    ThemeShellSlotId, ThemeShellTrackId, ThemeTokenDefinition, ThemeTone, ThemeToneSchedule,
    ThemeWindowDefaults, ThemeWindowInheritance, TransparentAppearanceRecipe, WORKSHOP_LAYER_LIMIT,
    WorkshopDiagnostic, WorkshopDiagnosticReport, WorkshopLayer, WorkshopLayerKind,
    WorkshopProject, WorkshopSurface, compile_workshop_theme, create_workshop_template,
    diagnose_workshop_project, repair_workshop_diagnostic,
};

pub(crate) fn scope_layers(
    layers: &AppearanceLayersSettings,
    scope: AppearanceLayerScope,
    tone: AppearanceLayerTone,
) -> AppearanceControlLayers {
    layers
        .scopes
        .get(&scope)
        .map(|s| match tone {
            AppearanceLayerTone::Light => s.light.clone(),
            AppearanceLayerTone::Dark => s.dark.clone(),
        })
        .unwrap_or_else(|| AppearanceControlLayers::default_for(tone))
}

/// Strips redundant leading `"preset:"` / `"builtin:"` prefixes and returns the bare preset slug.
/// Returns `None` for non-builtin source keys (`"profile:*"`, `"plugin:*"`, `"workshop:*"`) or empty strings.
fn strip_builtin_preset_prefixes(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("profile:")
        || trimmed.starts_with("plugin:")
        || trimmed.starts_with("workshop:")
    {
        return None;
    }
    let mut s = trimmed;
    loop {
        if let Some(rest) = s.strip_prefix("preset:") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix("builtin:") {
            s = rest;
        } else {
            break;
        }
    }
    (!s.is_empty()).then_some(s)
}

/// Returns the canonical source selector key (`"preset:builtin:<slug>"`) for a built-in preset ID
/// (whether `spec_id` is `"builtin:<slug>"`, `"<slug>"`, `"preset:builtin:<slug>"`, or a legacy
/// double-prefixed value), guaranteeing a single `"builtin:"` prefix.
pub fn builtin_preset_source_key(spec_id: &str) -> String {
    let slug = strip_builtin_preset_prefixes(spec_id).unwrap_or_else(|| spec_id.trim());
    format!("preset:builtin:{slug}")
}

/// Resolves a source selector key or built-in preset identifier (`"preset:builtin:<slug>"`,
/// `"builtin:<slug>"`, `"<slug>"`, or legacy double-prefixed `"preset:builtin:builtin:<slug>"`)
/// to its canonical built-in [`ThemeProfileV2`].
///
/// Returns `None` for non-builtin source keys (`"profile:*"`, `"plugin:*"`, `"workshop:*"`)
/// or unknown identifiers.
pub fn resolve_builtin_preset_from_key(raw: &str) -> Option<&'static ThemeProfileV2> {
    let slug = strip_builtin_preset_prefixes(raw)?;
    let canonical = format!("builtin:{slug}");
    twilight_theme::get_built_in_theme_preset(&canonical)
}

/// Returns `true` if `selected_key` refers to the built-in preset identified by `spec_id`.
/// Matches `"preset:builtin:<slug>"`, `"builtin:<slug>"`, `"<slug>"`, and legacy double-prefixed
/// keys, while returning `false` for non-builtin keys (`"profile:*"`, `"plugin:*"`, `"workshop:*"`).
pub fn matches_builtin_preset_key(selected_key: &str, spec_id: &str) -> bool {
    match (
        strip_builtin_preset_prefixes(selected_key),
        strip_builtin_preset_prefixes(spec_id),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

pub const APPEARANCE_CAMERA_PITCH_MIN: f64 = -30.0;
pub const APPEARANCE_CAMERA_PITCH_MAX: f64 = 30.0;
pub const APPEARANCE_CAMERA_YAW_MIN: f64 = -60.0;
pub const APPEARANCE_CAMERA_YAW_MAX: f64 = 60.0;
pub const APPEARANCE_CAMERA_ZOOM_MIN: f64 = 0.35;
pub const APPEARANCE_CAMERA_ZOOM_MAX: f64 = 4.0;

/// Active workspace subpage in [`super::AppearancePageView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppearanceWorkspaceTab {
    #[default]
    Adjust,
    Studio,
    Workshop,
}

/// All 12 inspectable parts from `APPEARANCE_PARTS` (`src/renderer/src/components/appearanceParts.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppearancePartId {
    Overview,
    InnerPanel,
    OuterPanel,
    Controls,
    Background,
    Navigation,
    Material,
    PlayerBar,
    PlayerPage,
    Card,
    GlobalFont,
    AppearanceTheme,
}

/// Metadata for a single part in the unified canvas selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppearancePartMeta {
    pub id: AppearancePartId,
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub layer_scope: Option<AppearanceLayerScope>,
}

/// The eleven current `APPEARANCE_PARTS` (`Material` = `"标题栏"`).
pub const ALL_APPEARANCE_PARTS: &[AppearancePartMeta] = &[
    AppearancePartMeta {
        id: AppearancePartId::Overview,
        key: "overview",
        label: "整窗",
        hint: "点击预览中的部件，或从下方选择编辑对象",
        layer_scope: None,
    },
    AppearancePartMeta {
        id: AppearancePartId::InnerPanel,
        key: "inner-panel",
        label: "内框背景",
        hint: "圆角内容矩形底色、背景图与 9-Slice 皮肤",
        layer_scope: Some(AppearanceLayerScope::InnerPanel),
    },
    AppearancePartMeta {
        id: AppearancePartId::OuterPanel,
        key: "outer-panel",
        label: "外框",
        hint: "包含标题栏的整窗背板、底色与皮肤",
        layer_scope: Some(AppearanceLayerScope::OuterPanel),
    },
    AppearancePartMeta {
        id: AppearancePartId::Controls,
        key: "controls",
        label: "控件",
        hint: "按钮、输入框、滑块等交互控件材质",
        layer_scope: Some(AppearanceLayerScope::Controls),
    },
    AppearancePartMeta {
        id: AppearancePartId::Navigation,
        key: "navigation",
        label: "侧边栏",
        hint: "侧边导航条液态玻璃质感、层次与清晰度",
        layer_scope: Some(AppearanceLayerScope::Navigation),
    },
    AppearancePartMeta {
        id: AppearancePartId::Material,
        key: "material",
        label: "标题栏",
        hint: "窗口顶部标题栏材质、液态玻璃光学折射与文字对比",
        layer_scope: Some(AppearanceLayerScope::Material),
    },
    AppearancePartMeta {
        id: AppearancePartId::PlayerBar,
        key: "player-bar",
        label: "播放栏",
        hint: "底部悬浮播放栏材质、布局、尺寸与皮肤",
        layer_scope: Some(AppearanceLayerScope::PlayerBar),
    },
    AppearancePartMeta {
        id: AppearancePartId::PlayerPage,
        key: "player-page",
        label: "播放页",
        hint: "正在播放页流光背景、封面舞台与歌词排版",
        layer_scope: None,
    },
    AppearancePartMeta {
        id: AppearancePartId::Card,
        key: "card",
        label: "卡片",
        hint: "专辑/歌单卡片模糊、圆角、边框与投影",
        layer_scope: Some(AppearanceLayerScope::Card),
    },
    AppearancePartMeta {
        id: AppearancePartId::GlobalFont,
        key: "global-font",
        label: "文字",
        hint: "界面字体族、文字渲染清晰度与界面密度",
        layer_scope: None,
    },
    AppearancePartMeta {
        id: AppearancePartId::AppearanceTheme,
        key: "appearance-theme",
        label: "配色",
        hint: "浅色/深色基调、强调色、封面取色与对比度保护",
        layer_scope: None,
    },
];

impl AppearancePartMeta {
    pub const fn localized_label(self, locale: UiLocale) -> &'static str {
        if !locale.is_en() {
            return self.label;
        }
        match self.id {
            AppearancePartId::Overview => "Whole Window",
            AppearancePartId::InnerPanel | AppearancePartId::Background => "Inner Panel",
            AppearancePartId::OuterPanel => "Outer Frame",
            AppearancePartId::Controls => "Controls",
            AppearancePartId::Navigation => "Sidebar",
            AppearancePartId::Material => "Title Bar",
            AppearancePartId::PlayerBar => "Player Bar",
            AppearancePartId::PlayerPage => "Player Page",
            AppearancePartId::Card => "Cards",
            AppearancePartId::GlobalFont => "Typography",
            AppearancePartId::AppearanceTheme => "Palette",
        }
    }

    pub const fn localized_hint(self, locale: UiLocale) -> &'static str {
        if !locale.is_en() {
            return self.hint;
        }
        match self.id {
            AppearancePartId::Overview => "Click a part in the preview, or select an object below",
            AppearancePartId::InnerPanel | AppearancePartId::Background => {
                "Rounded content panel fill, background image, and 9-slice skin"
            }
            AppearancePartId::OuterPanel => "Window backplate including title bar, fill, and skin",
            AppearancePartId::Controls => "Material for buttons, inputs, sliders, and controls",
            AppearancePartId::Navigation => "Sidebar Liquid Glass texture, depth, and clarity",
            AppearancePartId::Material => {
                "Title bar material, Liquid Glass refraction, and text contrast"
            }
            AppearancePartId::PlayerBar => "Floating player bar material, layout, size, and skin",
            AppearancePartId::PlayerPage => "Now Playing fluid backdrop, artwork stage, and lyrics",
            AppearancePartId::Card => "Album & playlist card blur, radius, border, and shadow",
            AppearancePartId::GlobalFont => "UI font family, text rendering clarity, and density",
            AppearancePartId::AppearanceTheme => {
                "Light/dark tone, accent color, cover accent, and contrast guard"
            }
        }
    }
}

impl AppearancePartId {
    /// Older saved selections used a separate background object.
    pub fn canonical(self) -> Self {
        if self == Self::Background {
            Self::InnerPanel
        } else {
            self
        }
    }

    pub fn meta(self) -> &'static AppearancePartMeta {
        ALL_APPEARANCE_PARTS
            .iter()
            .find(|p| p.id == self.canonical())
            .unwrap_or(&ALL_APPEARANCE_PARTS[0])
    }

    pub fn from_key(key: &str) -> Option<Self> {
        if key == "background" {
            return Some(Self::InnerPanel);
        }
        ALL_APPEARANCE_PARTS
            .iter()
            .find(|p| p.key == key)
            .map(|p| p.id)
    }
}

/// Ordered metadata for the eleven Studio canvas objects.
pub fn build_studio_part_selector() -> &'static [AppearancePartMeta] {
    ALL_APPEARANCE_PARTS
}

/// All 10 Theme Studio configuration domains (`ThemeStudioDomain`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeStudioDomain {
    #[default]
    Presets,
    Personalization,
    Shell,
    Navigation,
    Library,
    Typography,
    Player,
    Windows,
    Motion,
    Advanced,
}

impl ThemeStudioDomain {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Presets => "presets",
            Self::Personalization => "personalization",
            Self::Shell => "shell",
            Self::Navigation => "navigation",
            Self::Library => "library",
            Self::Typography => "typography",
            Self::Player => "player",
            Self::Windows => "windows",
            Self::Motion => "motion",
            Self::Advanced => "advanced",
        }
    }

    pub const fn label(self) -> &'static str {
        self.localized_label(UiLocale::ZhCn)
    }

    pub const fn localized_label(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Presets => l(locale, "预设与方案", "Presets & Profiles"),
            Self::Personalization => l(locale, "配色与强调色", "Palette & Accent"),
            Self::Shell => l(locale, "外壳与卡片", "Shell & Cards"),
            Self::Navigation => l(locale, "导航布局", "Navigation"),
            Self::Library => l(locale, "媒体库与列表", "Library & Lists"),
            Self::Typography => l(locale, "字体排版", "Typography"),
            Self::Player => l(locale, "播放与歌词", "Player & Lyrics"),
            Self::Windows => l(locale, "多窗口外观", "Companion Windows"),
            Self::Motion => l(locale, "动效与过渡", "Motion"),
            Self::Advanced => l(locale, "高级令牌 (168)", "Tokens (168)"),
        }
    }
}

pub const ALL_STUDIO_DOMAINS: &[ThemeStudioDomain] = &[
    ThemeStudioDomain::Presets,
    ThemeStudioDomain::Personalization,
    ThemeStudioDomain::Shell,
    ThemeStudioDomain::Navigation,
    ThemeStudioDomain::Library,
    ThemeStudioDomain::Typography,
    ThemeStudioDomain::Player,
    ThemeStudioDomain::Windows,
    ThemeStudioDomain::Motion,
    ThemeStudioDomain::Advanced,
];

/// Theme Studio preview viewport surface (`ThemePreviewSurface`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreviewSurface {
    #[default]
    Dashboard,
    Player,
    Equalizer,
}

impl ThemePreviewSurface {
    pub const ALL: &'static [Self] = &[Self::Dashboard, Self::Player, Self::Equalizer];
    pub const fn label(self) -> &'static str {
        self.localized_label(UiLocale::ZhCn)
    }
    pub const fn localized_label(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Dashboard => l(locale, "主页视图", "Dashboard"),
            Self::Player => l(locale, "播放页视图", "Player"),
            Self::Equalizer => l(locale, "均衡器视图", "Equalizer"),
        }
    }
}

/// Preview state simulated in Workshop Preview (`WORKSHOP_PREVIEW_STATES`).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum WorkshopPreviewState {
    #[default]
    Normal,
    Empty,
    Loading,
    Selected,
    Done,
    Listening,
}

impl WorkshopPreviewState {
    pub const ALL: &'static [Self] = &[
        Self::Normal,
        Self::Empty,
        Self::Loading,
        Self::Selected,
        Self::Done,
        Self::Listening,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Empty => "empty",
            Self::Loading => "loading",
            Self::Selected => "selected",
            Self::Done => "done",
            Self::Listening => "listening",
        }
    }

    pub fn from_str_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "normal" => Some(Self::Normal),
            "empty" => Some(Self::Empty),
            "loading" => Some(Self::Loading),
            "selected" => Some(Self::Selected),
            "done" => Some(Self::Done),
            "listening" => Some(Self::Listening),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        self.localized_label(UiLocale::ZhCn)
    }

    pub const fn localized_label(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Normal => l(locale, "正常", "Normal"),
            Self::Empty => l(locale, "空内容", "Empty"),
            Self::Loading => l(locale, "加载中", "Loading"),
            Self::Selected => l(locale, "选中行", "Selected"),
            Self::Done => l(locale, "完成", "Done"),
            Self::Listening => l(locale, "聆听", "Listening"),
        }
    }
}

/// Camera pose controlling 2D/3D exploded layer inspection (`AppearanceViewAngleControl.vue`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceCameraPose {
    pub pitch_deg: f64,
    pub yaw_deg: f64,
    pub zoom: f64,
    pub exploded_3d: bool,
    pub spacing_px: f64,
}

impl Default for AppearanceCameraPose {
    fn default() -> Self {
        Self {
            pitch_deg: 0.0,
            yaw_deg: 0.0,
            zoom: 1.0,
            exploded_3d: false,
            spacing_px: 56.0,
        }
    }
}

impl AppearanceCameraPose {
    pub fn clamp(mut self) -> Self {
        self.pitch_deg = self
            .pitch_deg
            .clamp(APPEARANCE_CAMERA_PITCH_MIN, APPEARANCE_CAMERA_PITCH_MAX);
        self.yaw_deg = self
            .yaw_deg
            .clamp(APPEARANCE_CAMERA_YAW_MIN, APPEARANCE_CAMERA_YAW_MAX);
        self.zoom = self
            .zoom
            .clamp(APPEARANCE_CAMERA_ZOOM_MIN, APPEARANCE_CAMERA_ZOOM_MAX);
        self.spacing_px = self.spacing_px.clamp(0.0, 80.0);
        self
    }

    pub fn restore_2d(&mut self) {
        self.pitch_deg = 0.0;
        self.yaw_deg = 0.0;
        self.zoom = 1.0;
        self.exploded_3d = false;
    }
}

/// Projected 2D screen offset & scale for one of the 6 `APPEARANCE_LAYER_ORDER` layers.
#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceSurfaceProjection {
    pub layer_id: &'static str,
    pub label: &'static str,
    pub part: AppearancePartId,
    pub offset_x: f32,
    pub offset_y: f32,
    pub scale: f32,
    pub opacity: f32,
}

const PREVIEW_LAYER_ORDER: &[(&str, &str, AppearancePartId)] = &[
    ("outer", "外框", AppearancePartId::OuterPanel),
    ("background", "背景层", AppearancePartId::Background),
    ("content", "内框背景", AppearancePartId::InnerPanel),
    ("navigation", "侧边栏", AppearancePartId::Navigation),
    ("player", "播放栏", AppearancePartId::PlayerBar),
    ("title", "标题栏", AppearancePartId::Material),
];

/// Projects the 6 shell layers into exploded isometric 2D offsets for [`super::AppearancePageView`].
pub fn project_appearance_layers_2d(
    pose: AppearanceCameraPose,
    focused_part: AppearancePartId,
) -> Vec<AppearanceSurfaceProjection> {
    let clamped = pose.clamp();
    let yaw_rad = clamped.yaw_deg.to_radians();
    let pitch_rad = clamped.pitch_deg.to_radians();
    let spacing =
        if clamped.exploded_3d || clamped.yaw_deg.abs() > 0.5 || clamped.pitch_deg.abs() > 0.5 {
            clamped.spacing_px
        } else {
            0.0
        };

    PREVIEW_LAYER_ORDER
        .iter()
        .enumerate()
        .map(|(depth, &(layer_id, label, part))| {
            let factor = depth as f64 - 2.0;
            let offset_x = (factor * spacing * yaw_rad.sin() * 1.4) as f32;
            let offset_y = (-factor * spacing * (0.45 + pitch_rad.sin() * 0.9)) as f32;
            let is_focused = focused_part == AppearancePartId::Overview || focused_part == part;
            let dimmed_bg = (focused_part == AppearancePartId::Background
                || focused_part == AppearancePartId::InnerPanel)
                && depth >= 2;
            let opacity = if dimmed_bg {
                0.22
            } else if is_focused {
                1.0
            } else {
                0.72
            };
            AppearanceSurfaceProjection {
                layer_id,
                label,
                part,
                offset_x,
                offset_y,
                scale: clamped.zoom as f32,
                opacity,
            }
        })
        .collect()
}

/// Tool picked from the Appearance menu; closing it does not abandon the project.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WorkshopTool {
    Project,
    Layers,
    LayerProperties,
    Assets,
    Parameters,
    Css,
    Skin,
    Diagnostics,
    PreviewOptions,
    Context,
    All,
}
impl WorkshopTool {
    pub const MENU: [(Self, &'static str); 6] = [
        (Self::Project, "项目与发布"),
        (Self::Layers, "图层与蒙版"),
        (Self::Assets, "素材与字体文件"),
        (Self::Parameters, "参数设计"),
        (Self::Css, "自定义 CSS"),
        (Self::Skin, "部件背景皮肤"),
    ];
    pub fn localized_menu_label(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Project => l(locale, "项目与发布", "Project & Publish"),
            Self::Layers => l(locale, "图层与蒙版", "Layers & Masks"),
            Self::Assets => l(locale, "素材与字体文件", "Assets & Fonts"),
            Self::Parameters => l(locale, "参数设计", "Parameter Designer"),
            Self::Css => l(locale, "自定义 CSS", "Custom CSS"),
            Self::Skin => l(locale, "部件背景皮肤", "Part Skin"),
            _ => self.localized_title(locale),
        }
    }
    pub fn title(self) -> &'static str {
        self.localized_title(UiLocale::ZhCn)
    }
    pub fn localized_title(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Project => l(locale, "项目与版本", "Project & Version"),
            Self::Layers => l(locale, "图层与蒙版", "Layers & Masks"),
            Self::LayerProperties => l(locale, "图片参数", "Layer Properties"),
            Self::Assets => l(locale, "素材库", "Assets"),
            Self::Parameters => l(locale, "参数设计器", "Parameter Designer"),
            Self::Css => l(locale, "自定义 CSS", "Custom CSS"),
            Self::Skin => l(locale, "背景皮肤", "Background Skin"),
            Self::Diagnostics => l(locale, "检查与发布", "Diagnostics & Publish"),
            Self::PreviewOptions => l(locale, "预览选项", "Preview Options"),
            Self::Context => l(locale, "选中部件调整", "Selected Part"),
            Self::All => l(locale, "工坊设置", "Workshop Settings"),
        }
    }
    pub fn top(self) -> f32 {
        if matches!(
            self,
            Self::Project | Self::Css | Self::All | Self::Parameters | Self::Skin | Self::Context
        ) {
            14.
        } else {
            141.75
        }
    }
}

pub fn workshop_simple_group_label(group: &str, locale: UiLocale) -> &'static str {
    if !locale.is_en() {
        return match group {
            "项目" => "项目",
            "配色" => "配色",
            "背景" => "背景",
            "字体" => "字体",
            "卡片" => "卡片",
            "导航" => "导航",
            "列表" => "列表",
            "播放栏" => "播放栏",
            "图层与蒙版" => "图层与蒙版",
            "素材库" => "素材库",
            "布局与模式" => "布局与模式",
            "标准外观" => "标准外观",
            "参数设计器" => "参数设计器",
            "背景皮肤" => "背景皮肤",
            "高级 CSS" => "高级 CSS",
            _ => "自定义",
        };
    }
    match group {
        "项目" => "Project",
        "配色" => "Colors",
        "背景" => "Background",
        "字体" => "Typography",
        "卡片" => "Cards",
        "导航" => "Navigation",
        "列表" => "Lists",
        "播放栏" => "Player Bar",
        "图层与蒙版" => "Layers & Masks",
        "素材库" => "Assets",
        "布局与模式" => "Layout & Modes",
        "标准外观" => "Standard Appearance",
        "参数设计器" => "Parameter Designer",
        "背景皮肤" => "Background Skin",
        "高级 CSS" => "Advanced CSS",
        _ => "Custom",
    }
}

pub fn workshop_surface_label(surface: WorkshopSurface, locale: UiLocale) -> &'static str {
    match surface {
        WorkshopSurface::App => l(locale, "整个窗口", "Whole Window"),
        WorkshopSurface::LocalHome => l(locale, "本地首页", "Local Home"),
        WorkshopSurface::StreamingHome => l(locale, "流媒体首页", "Streaming Home"),
        WorkshopSurface::LocalLibrary => l(locale, "本地歌曲列表", "Local Songs"),
        WorkshopSurface::StreamingLibrary => l(locale, "流媒体歌曲列表", "Streaming Songs"),
        WorkshopSurface::Settings => l(locale, "设置", "Settings"),
        WorkshopSurface::Player => l(locale, "播放栏", "Player Bar"),
    }
}
/// Simple vs Professional Workshop editor complexity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkshopMode {
    #[default]
    Simple,
    Professional,
}

/// All 11 Simple-mode Workshop groups (`WORKSHOP_SIMPLE_GROUPS` in `workshopCatalog.ts`).
pub const WORKSHOP_SIMPLE_GROUPS: &[&str] = &[
    "项目",
    "配色",
    "背景",
    "字体",
    "卡片",
    "导航",
    "列表",
    "播放栏",
    "图层与蒙版",
    "素材库",
    "布局与模式",
];

/// Classifies a `ThemeTokenDefinition` into one of the Workshop Simple-mode parameter groups.
pub fn workshop_token_group(token: &ThemeTokenDefinition) -> &'static str {
    if token.id.starts_with("navigation.") {
        "导航"
    } else if token.id.starts_with("library.") {
        "列表"
    } else if token.id.starts_with("playback.") || token.surface == "playerBar" {
        "播放栏"
    } else if token.group == twilight_theme::tokens::ThemeTokenGroup::Typography {
        "字体"
    } else if token.id.contains("background") || token.id == "surface.app" {
        "背景"
    } else if token.surface == "card"
        || matches!(
            token.group,
            twilight_theme::tokens::ThemeTokenGroup::Shape
                | twilight_theme::tokens::ThemeTokenGroup::Materials
        )
    {
        "卡片"
    } else {
        "配色"
    }
}

/// Returns whether a token belongs to the Simple Workshop preset surface.
pub fn is_simple_workshop_token(token_id: &str) -> bool {
    matches!(
        token_id,
        "color.primary.500"
            | "color.neutral.900"
            | "color.neutral.700"
            | "surface.app"
            | "surface.card"
            | "surface.cardBorder"
            | "typography.sans"
            | "typography.display"
            | "typography.rounded"
    ) || token_id.starts_with("navigation.")
        || token_id.starts_with("library.")
        || token_id.starts_with("playback.")
}

/// Native GPUI Theme Workshop editor state wrapping [`WorkshopProject`] & [`WorkshopDiagnosticReport`].
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeWorkshopPageState {
    pub mode: WorkshopMode,
    pub project: WorkshopProject,
    /// An installed-source snapshot used only by the preview until explicitly adopted.
    pub candidate: Option<twilight_theme::WorkshopBase>,
    pub checking_base: bool,
    /// Invalid metadata stays in its input instead of overwriting the saved project.
    pub invalid_meta: std::collections::BTreeMap<String, String>,
    pub active_surface: WorkshopSurface,
    pub selected_layer_id: Option<String>,
    pub active_simple_group: String,
    pub grid_brush: ThemeShellGridArea,
    pub diagnostics: WorkshopDiagnosticReport,
    pub compiled_preview_vars: usize,
    pub preview_runtime: Option<std::sync::Arc<crate::theme_cx::WorkshopRuntimeState>>,
    pub dirty: bool,
    pub notice: String,
}

impl Default for ThemeWorkshopPageState {
    fn default() -> Self {
        // Every new editor starts from the same built-in template. Keep its diagnostics
        // and token count; edits operate on an independent project and recompute as usual.
        static TEMPLATE: std::sync::LazyLock<ThemeWorkshopPageState> =
            std::sync::LazyLock::new(ThemeWorkshopPageState::from_default_template);
        TEMPLATE.clone()
    }
}

impl ThemeWorkshopPageState {
    fn from_default_template() -> Self {
        let project = create_workshop_template("workshop-default", "minimal")
            .unwrap_or_else(|_| WorkshopProject::new("workshop-default", "新主题", None));
        let diagnostics = diagnose_workshop_project(&project);
        let preview_runtime = None; // The main window constructs this model before the editor is ever opened.
        let compiled_preview_vars = compile_workshop_theme(&project)
            .map(|c| c.variables.len())
            .unwrap_or(0);
        Self {
            mode: WorkshopMode::Simple,
            project,
            candidate: None,
            checking_base: false,
            invalid_meta: Default::default(),
            active_surface: WorkshopSurface::App,
            selected_layer_id: None,
            active_simple_group: "配色".into(),
            grid_brush: ThemeShellGridArea::Slot(ThemeShellSlotId::Content),
            diagnostics,
            compiled_preview_vars,
            preview_runtime,
            dirty: false,
            notice: String::new(),
        }
    }
}

#[cfg(test)]
mod base_candidate_tests {
    use super::ThemeWorkshopPageState;
    #[test]
    fn workshop_candidate_preview_never_replaces_the_saved_base() {
        let mut ws = ThemeWorkshopPageState::from_template("candidate", "minimal").unwrap();
        let original = ws.project.clone();
        let mut candidate = original.base.clone();
        candidate.version = Some("9.0.0".into());
        candidate.license = "Apache-2.0".into();
        ws.candidate = Some(candidate.clone());
        ws.recompute_diagnostics();
        assert_eq!(ws.project, original);
        assert_eq!(ws.preview_project().base, candidate);
        assert!(!ws.can_finish());
        ws.candidate = None;
        ws.recompute_diagnostics();
        assert!(ws.can_finish());
        ws.checking_base = true;
        assert!(!ws.can_finish());
        ws.checking_base = false;
        ws.invalid_meta
            .insert("version".into(), "unfinished".into());
        assert!(!ws.can_finish());
    }
}

impl ThemeWorkshopPageState {
    pub fn from_template(id: &str, template_id: &str) -> Result<Self, String> {
        let project = create_workshop_template(id, template_id).map_err(|e| e.to_string())?;
        let mut st = Self {
            project,
            dirty: true,
            notice: format!("已从模板 `{template_id}` 初始化工坊项目"),
            ..Self::default()
        };
        st.recompute_diagnostics();
        Ok(st)
    }

    pub fn recompute_diagnostics(&mut self) {
        let preview = self.preview_project();
        self.diagnostics = diagnose_workshop_project(&preview);
        if self.diagnostics.errors == 0 {
            self.preview_runtime =
                crate::theme_cx::WorkshopRuntimeState::from_project(&preview, true)
                    .map(std::sync::Arc::new);
        } else if self
            .preview_runtime
            .as_ref()
            .is_some_and(|r| r.project_id != self.project.id)
        {
            self.preview_runtime = None;
        }
        self.compiled_preview_vars = self
            .preview_runtime
            .as_ref()
            .map_or(0, |r| r.compiled.variables.len());
    }

    pub fn preview_project(&self) -> WorkshopProject {
        let mut project = self.project.clone();
        if let Some(base) = &self.candidate {
            project.base = base.clone();
        }
        project
    }
    pub fn can_finish(&self) -> bool {
        !self.checking_base
            && self.candidate.is_none()
            && self.invalid_meta.is_empty()
            && self.diagnostics.errors == 0
            && self.preview_runtime.is_some()
    }

    pub fn add_layer(&mut self, tone: ThemeTone, kind: WorkshopLayerKind) -> bool {
        let layers_wrap = self.project.layers.get_or_insert_with(Default::default);
        let list = layers_wrap
            .for_tone_mut(tone)
            .entry(self.active_surface)
            .or_default();
        if list.len() >= WORKSHOP_LAYER_LIMIT {
            return false;
        }
        let next_idx = list.len() + 1;
        let id = format!(
            "layer_{}_{}",
            self.active_surface.as_str().replace('.', "_"),
            next_idx
        );
        let layer = WorkshopLayer::new(id.clone(), kind);
        list.push(layer);
        self.selected_layer_id = Some(id);
        self.dirty = true;
        self.recompute_diagnostics();
        true
    }

    pub fn move_selected_layer(&mut self, tone: ThemeTone, delta: isize) -> bool {
        let Some(sel_id) = self.selected_layer_id.as_ref() else {
            return false;
        };
        let Some(layers_wrap) = &mut self.project.layers else {
            return false;
        };
        let list = layers_wrap
            .for_tone_mut(tone)
            .entry(self.active_surface)
            .or_default();
        let Some(idx) = list.iter().position(|l| &l.id == sel_id) else {
            return false;
        };
        let target = idx as isize + delta;
        if target < 0 || target >= list.len() as isize {
            return false;
        }
        list.swap(idx, target as usize);
        self.dirty = true;
        self.recompute_diagnostics();
        true
    }

    pub fn toggle_layer_visibility(&mut self, tone: ThemeTone, layer_id: &str) -> bool {
        let Some(layers_wrap) = &mut self.project.layers else {
            return false;
        };
        let Some(list) = layers_wrap.for_tone_mut(tone).get_mut(&self.active_surface) else {
            return false;
        };
        if let Some(layer) = list.iter_mut().find(|l| l.id == layer_id) {
            layer.visible = !layer.visible;
            self.dirty = true;
            self.recompute_diagnostics();
            return true;
        }
        false
    }

    pub fn ensure_layout_mut(&mut self) -> &mut ThemeShellLayout {
        let outer = self
            .project
            .layout
            .get_or_insert_with(|| Some(default_shell_layout()));
        outer.get_or_insert_with(default_shell_layout)
    }

    pub fn paint_shell_cell(&mut self, row: usize, col: usize) -> bool {
        let brush = self.grid_brush;
        let layout = self.ensure_layout_mut();
        if let Some(r) = layout.desktop.areas.get_mut(row) {
            if let Some(cell) = r.get_mut(col) {
                *cell = brush;
                self.dirty = true;
                self.recompute_diagnostics();
                return true;
            }
        }
        false
    }

    pub fn apply_repair(&mut self, diagnostic: &WorkshopDiagnostic) {
        self.project = repair_workshop_diagnostic(&self.project, diagnostic);
        self.dirty = true;
        self.recompute_diagnostics();
    }
}

pub fn default_shell_layout() -> ThemeShellLayout {
    ThemeShellLayout {
        desktop: ThemeShellGrid {
            columns: vec![ThemeShellTrackId::Standard, ThemeShellTrackId::Fill],
            rows: vec![
                ThemeShellTrackId::Auto,
                ThemeShellTrackId::Fill,
                ThemeShellTrackId::Auto,
            ],
            areas: vec![
                vec![
                    ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar),
                    ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar),
                ],
                vec![
                    ThemeShellGridArea::Slot(ThemeShellSlotId::Navigation),
                    ThemeShellGridArea::Slot(ThemeShellSlotId::Content),
                ],
                vec![
                    ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar),
                    ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar),
                ],
            ],
        },
        compact: None,
        navigation: Some(ThemeShellNavigationMode::Persistent),
    }
}

#[allow(dead_code)]
fn _keep_reexports_used() {
    let _ = THEME_SHELL_SLOT_IDS;
    let _ = THEME_SHELL_TRACK_IDS;
}

/// Summary descriptor of a saved user theme profile (`ThemeProfileV2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeProfileSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub base_theme_id: String,
    pub history_count: usize,
}

/// Summary descriptor of a plugin-provided theme contribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginThemeSummary {
    pub key: String,
    pub plugin_id: String,
    pub theme_id: String,
    pub name: String,
}

/// Summary descriptor of a saved Theme Workshop project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopProjectSummaryItem {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub enabled: bool,
}

/// Summary entry of one saved Theme Studio profile history snapshot (max 8 per profile).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeProfileHistorySummary {
    pub index: usize,
    pub saved_at: String,
    pub name: String,
    pub override_count: usize,
}

fn default_true() -> bool {
    true
}

/// View-model driving [`super::BackgroundAppearanceCustomizer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackgroundCustomizerModel {
    pub embedded: bool,
    pub compact_toolbar: bool,
    pub target_page: Option<AppBackgroundPage>,
    pub inherit_global: bool,
    pub kind: AppBackgroundKind,
    pub color_hex: String,
    pub image_path: String,
    pub blur_px: f64,
    pub dim_percent: f64,
    pub brightness_percent: f64,
    pub scale: f64,
    pub position_x_percent: f64,
    pub position_y_percent: f64,
    pub text_tone: BackgroundTextTone,
    pub recommended_recipe: Option<TransparentAppearanceRecipe>,
    pub average_color_hex: Option<String>,
    pub accent_color_hex: Option<String>,
    #[serde(default)]
    pub wallpaper_bridge_available: bool,
    #[serde(default)]
    pub wallpaper_active: bool,
    #[serde(default)]
    pub wallpaper_kind_label: String,
    #[serde(default = "default_true")]
    pub mini_cover: bool,
    #[serde(default = "default_true")]
    pub playback_bg: bool,
    #[serde(default)]
    pub wallpaper_toggle_pending: bool,
    #[serde(default)]
    pub wallpaper_toggle_error: Option<String>,
}

impl Default for BackgroundCustomizerModel {
    fn default() -> Self {
        Self {
            embedded: false,
            compact_toolbar: false,
            target_page: None,
            inherit_global: true,
            kind: AppBackgroundKind::Color,
            color_hex: "#17181a".into(),
            image_path: String::new(),
            blur_px: 12.0,
            dim_percent: 15.0,
            brightness_percent: 100.0,
            scale: 1.0,
            position_x_percent: 50.0,
            position_y_percent: 50.0,
            text_tone: BackgroundTextTone::Theme,
            recommended_recipe: None,
            average_color_hex: None,
            accent_color_hex: None,
            wallpaper_bridge_available: false,
            wallpaper_active: false,
            wallpaper_kind_label: String::new(),
            mini_cover: true,
            playback_bg: true,
            wallpaper_toggle_pending: false,
            wallpaper_toggle_error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperCoverageToggle {
    MiniCover(bool),
    PlaybackBg(bool),
}

static WALLPAPER_COVERAGE_TOGGLE_QUEUE: LazyLock<Mutex<Vec<WallpaperCoverageToggle>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

pub fn request_wallpaper_coverage_toggle(toggle: WallpaperCoverageToggle) {
    if let Ok(mut q) = WALLPAPER_COVERAGE_TOGGLE_QUEUE.lock() {
        q.push(toggle);
    }
}

pub fn take_wallpaper_coverage_toggles() -> Vec<WallpaperCoverageToggle> {
    if let Ok(mut q) = WALLPAPER_COVERAGE_TOGGLE_QUEUE.lock() {
        std::mem::take(&mut *q)
    } else {
        Vec::new()
    }
}

pub fn clear_wallpaper_coverage_toggles() {
    if let Ok(mut q) = WALLPAPER_COVERAGE_TOGGLE_QUEUE.lock() {
        q.clear();
    }
}

#[derive(Clone, Default)]
pub struct BackgroundCustomizerActions {
    pub on_select_page: Option<Rc<dyn Fn(Option<AppBackgroundPage>, &mut Window, &mut App)>>,
    pub on_update: Option<Rc<dyn Fn(BackgroundCustomizerModel, &mut Window, &mut App)>>,
    pub on_pick_image: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_apply_recipe: Option<Rc<dyn Fn(Option<AppBackgroundPage>, &mut Window, &mut App)>>,
    pub on_reset: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_close: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

/// Complete view-model driving [`super::AppearancePageView`].
#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceWorkspaceModel {
    pub active_tab: AppearanceWorkspaceTab,
    pub motion_tier: u32,
    pub tone: ThemeTone,
    pub active_part: AppearancePartId,
    pub studio_domain: ThemeStudioDomain,
    pub preview_surface: ThemePreviewSurface,
    pub selected_preset_id: String,
    pub cover_accent_enabled: bool,
    pub contrast_guard_mode: ContrastGuardMode,
    pub contrast_diagnostics: Vec<ContrastDiagnostic>,
    pub camera: AppearanceCameraPose,
    pub draft: AppearanceDraft,
    pub layers: AppearanceLayersSettings,
    pub active_layer_scope: AppearanceLayerScope,
    pub workshop: ThemeWorkshopPageState,
    pub search_query: String,
    pub selected_profile: Option<ThemeProfileV2>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub dirty: bool,
    pub open_dropdown: Option<String>,
    pub full_window_preview: bool,
    pub preview_navigation_expanded: bool,
    pub player_preview_target: String,
    pub source_prompt: String,
    pub source_notice: String,
    pub workshop_notice: String,
    pub pending_builtin_source: Option<String>,
    pub pending_leave: bool,
    pub source_error: String,
    pub user_profiles: Vec<ThemeProfileSummary>,
    pub plugin_themes: Vec<PluginThemeSummary>,
    pub workshop_projects: Vec<WorkshopProjectSummaryItem>,
    pub profile_history: Vec<ThemeProfileHistorySummary>,
    pub studio_modes: ThemeModes,
    pub studio_tone_schedule: ThemeToneSchedule,
    pub studio_light_overrides: IndexMap<String, String>,
    pub studio_dark_overrides: IndexMap<String, String>,
    pub studio_window_inheritance: ThemeWindowInheritance,
    pub studio_window_defaults: ThemeWindowDefaults,
    pub studio_icon_bindings: IndexMap<ThemeIconSlot, String>,
    pub studio_icon_search: String,
    pub background_customizer: BackgroundCustomizerModel,
    pub background_customizer_open: bool,
    pub font_family: String,
    pub font_rendering: AppFontRendering,
    pub ui_density: String,
    pub installed_fonts: Vec<String>,
    pub now_playing_background: String,
    pub now_playing_fluid_speed: f64,
    pub now_playing_audio_reactive: bool,
    pub card_appearance: CardAppearanceSettings,
    pub surface_material: SurfaceMaterial,
    pub workshop_live_preview: bool,
    pub workshop_save_state: String,
    pub workshop_tool: Option<WorkshopTool>,
    pub workshop_css_focus:Option<(String,twilight_theme::CssDiagnosticSource,crate::controls::TextSelectionRequest)>,
    pub workshop_context_visible: bool,
    pub workshop_part_focus: bool,
    pub workshop_context_color: String,
    pub workshop_width: u16,
    pub workshop_canvas_editing: bool,
    pub preview_state: WorkshopPreviewState,
    pub preview_zoom: f32,
    pub workshop_history_epoch: u64,
    pub workshop_delete: Option<(String, u64, String)>,
    pub workshop_applied_id: Option<String>,
    pub workshop_installing: bool,
}

impl Default for AppearanceWorkspaceModel {
    fn default() -> Self {
        Self {
            active_tab: AppearanceWorkspaceTab::Adjust,
            motion_tier: 280,
            tone: ThemeTone::Dark,
            active_part: AppearancePartId::Overview,
            studio_domain: ThemeStudioDomain::Presets,
            preview_surface: ThemePreviewSurface::Dashboard,
            selected_preset_id: builtin_preset_source_key(
                twilight_theme::TWILIGHT_DEFAULT_THEME_ID,
            ),
            cover_accent_enabled: false,
            contrast_guard_mode: ContrastGuardMode::Warn,
            contrast_diagnostics: Vec::new(),
            camera: AppearanceCameraPose::default(),
            draft: AppearanceDraft::default(),
            layers: AppearanceLayersSettings::default(),
            active_layer_scope: AppearanceLayerScope::InnerPanel,
            workshop: ThemeWorkshopPageState::default(),
            search_query: String::new(),
            selected_profile: None,
            can_undo: false,
            can_redo: false,
            dirty: false,
            open_dropdown: None,
            full_window_preview: false,
            preview_navigation_expanded: false,
            player_preview_target: "stage".into(),
            source_prompt: String::new(),
            source_notice: String::new(),
            workshop_notice: String::new(),
            pending_builtin_source: None,
            pending_leave: false,
            source_error: String::new(),
            user_profiles: Vec::new(),
            plugin_themes: Vec::new(),
            workshop_projects: Vec::new(),
            profile_history: Vec::new(),
            studio_modes: ThemeModes::default(),
            studio_tone_schedule: ThemeToneSchedule::default(),
            studio_light_overrides: IndexMap::new(),
            studio_dark_overrides: IndexMap::new(),
            studio_window_inheritance: ThemeWindowInheritance::default(),
            studio_window_defaults: ThemeWindowDefaults::default(),
            studio_icon_bindings: IndexMap::new(),
            studio_icon_search: String::new(),
            background_customizer: BackgroundCustomizerModel::default(),
            background_customizer_open: false,
            font_family: "system".into(),
            font_rendering: AppFontRendering::Auto,
            ui_density: "standard".into(),
            installed_fonts: Vec::new(),
            now_playing_background: "blur".into(),
            now_playing_fluid_speed: 1.0,
            now_playing_audio_reactive: true,
            card_appearance: CardAppearanceSettings::default(),
            surface_material: SurfaceMaterial::Standard,
            workshop_live_preview: false,
            workshop_save_state: "saved".into(),
            workshop_tool: None,
            workshop_css_focus:None,
            workshop_context_visible: true,
            workshop_part_focus: false,
            workshop_context_color: String::new(),
            workshop_width: 1180,
            workshop_canvas_editing: true,
            preview_state: WorkshopPreviewState::Normal,
            preview_zoom: 1.0,
            workshop_history_epoch: 0,
            workshop_delete: None,
            workshop_applied_id: None,
            workshop_installing: false,
        }
    }
}

/// Actions emitted by [`super::AppearancePageView`].
#[derive(Clone, Default)]
pub struct AppearanceWorkspaceActions {
    pub on_select_tab: Option<Rc<dyn Fn(AppearanceWorkspaceTab, &mut Window, &mut App)>>,
    pub on_set_tone: Option<Rc<dyn Fn(ThemeTone, &mut Window, &mut App)>>,
    pub on_select_part: Option<Rc<dyn Fn(AppearancePartId, &mut Window, &mut App)>>,
    pub on_select_domain: Option<Rc<dyn Fn(ThemeStudioDomain, &mut Window, &mut App)>>,
    pub on_select_preview_surface: Option<Rc<dyn Fn(ThemePreviewSurface, &mut Window, &mut App)>>,
    pub on_resolve_source_switch: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_resolve_leave: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_select_preset: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_toggle_cover_accent: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_fix_contrast: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_update_camera: Option<Rc<dyn Fn(AppearanceCameraPose, &mut Window, &mut App)>>,
    pub on_select_layer_scope: Option<Rc<dyn Fn(AppearanceLayerScope, &mut Window, &mut App)>>,
    pub on_update_material_mode:
        Option<Rc<dyn Fn(AppearanceLayerScope, ComponentMaterialMode, &mut Window, &mut App)>>,
    pub on_update_liquid_glass: Option<Rc<dyn Fn(LiquidGlassSettings, &mut Window, &mut App)>>,
    pub on_search_tokens: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_mode: Option<Rc<dyn Fn(WorkshopMode, &mut Window, &mut App)>>,
    pub on_workshop_template: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_select_surface: Option<Rc<dyn Fn(WorkshopSurface, &mut Window, &mut App)>>,
    pub on_workshop_add_layer: Option<Rc<dyn Fn(WorkshopLayerKind, &mut Window, &mut App)>>,
    pub on_workshop_move_layer: Option<Rc<dyn Fn(isize, &mut Window, &mut App)>>,
    pub on_workshop_toggle_layer: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_grid_brush: Option<Rc<dyn Fn(ThemeShellGridArea, &mut Window, &mut App)>>,
    pub on_workshop_paint_cell: Option<Rc<dyn Fn(usize, usize, &mut Window, &mut App)>>,
    pub on_workshop_nav_mode: Option<Rc<dyn Fn(ThemeShellNavigationMode, &mut Window, &mut App)>>,
    pub on_workshop_track:
        Option<Rc<dyn Fn(bool, usize, ThemeShellTrackId, &mut Window, &mut App)>>,
    pub on_workshop_locate_css: Option<Rc<dyn Fn(String,WorkshopDiagnostic,&mut Window,&mut App)>>,
    pub on_workshop_repair: Option<Rc<dyn Fn(WorkshopDiagnostic, &mut Window, &mut App)>>,
    pub on_workshop_import: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_export_tep: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_toggle_dropdown: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App)>>,
    pub on_undo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_redo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_save: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_discard: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    // Extended F22 parity callbacks
    pub on_toggle_full_preview: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_toggle_preview_navigation: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_select_player_target: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_reset_category: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_import_theme: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_export_tetheme: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_create_profile: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_duplicate_profile: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_delete_profile: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_rename_profile: Option<Rc<dyn Fn(String, String, &mut Window, &mut App)>>,
    pub on_restore_history: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
    pub on_set_surface_material: Option<Rc<dyn Fn(SurfaceMaterial, &mut Window, &mut App)>>,
    pub on_update_card_appearance:
        Option<Rc<dyn Fn(CardAppearanceSettings, &mut Window, &mut App)>>,
    pub on_update_layer_scope: Option<
        Rc<
            dyn Fn(
                AppearanceLayerScope,
                AppearanceLayerTone,
                AppearanceControlLayers,
                &mut Window,
                &mut App,
            ),
        >,
    >,
    pub on_pick_layer_skin:
        Option<Rc<dyn Fn(AppearanceLayerScope, AppearanceLayerTone, &mut Window, &mut App)>>,
    pub on_open_background_customizer:
        Option<Rc<dyn Fn(Option<AppBackgroundPage>, &mut Window, &mut App)>>,
    pub background_actions: BackgroundCustomizerActions,
    pub on_set_font_settings:
        Option<Rc<dyn Fn(String, AppFontRendering, String, &mut Window, &mut App)>>,
    pub on_set_now_playing_fx: Option<Rc<dyn Fn(String, f64, bool, &mut Window, &mut App)>>,
    pub on_set_contrast_guard_mode: Option<Rc<dyn Fn(ContrastGuardMode, &mut Window, &mut App)>>,
    pub on_set_token: Option<Rc<dyn Fn(ThemeTone, String, String, &mut Window, &mut App)>>,
    pub on_reset_token: Option<Rc<dyn Fn(ThemeTone, String, &mut Window, &mut App)>>,
    pub on_update_studio_modes: Option<Rc<dyn Fn(ThemeModes, &mut Window, &mut App)>>,
    pub on_update_tone_schedule: Option<Rc<dyn Fn(ThemeToneSchedule, &mut Window, &mut App)>>,
    pub on_update_window_inheritance:
        Option<Rc<dyn Fn(ThemeWindowInheritance, &mut Window, &mut App)>>,
    pub on_update_window_defaults: Option<Rc<dyn Fn(ThemeWindowDefaults, &mut Window, &mut App)>>,
    pub on_search_icons: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_pick_icon_asset: Option<Rc<dyn Fn(ThemeIconSlot, &mut Window, &mut App)>>,
    pub on_clear_icon_asset: Option<Rc<dyn Fn(ThemeIconSlot, &mut Window, &mut App)>>,
    pub on_import_woff2_font: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_select_simple_group: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_update_meta:
        Option<Rc<dyn Fn(String, String, String, String, &mut Window, &mut App)>>,
    pub on_workshop_meta_field: Option<Rc<dyn Fn(String, String, &mut Window, &mut App)>>,
    pub on_workshop_select_layer: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App)>>,
    pub on_workshop_update_layer:
        Option<Rc<dyn Fn(ThemeTone, WorkshopSurface, WorkshopLayer, &mut Window, &mut App)>>,
    pub on_workshop_delete_layer:
        Option<Rc<dyn Fn(ThemeTone, WorkshopSurface, String, &mut Window, &mut App)>>,
    pub on_workshop_set_layout_preset: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_set_css: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_set_value: Option<Rc<dyn Fn(ThemeTone, String, String, &mut Window, &mut App)>>,
    pub on_workshop_parameter_gesture: Option<Rc<dyn Fn(&'static str, &mut Window, &mut App)>>,
    pub on_workshop_pick_asset: Option<Rc<dyn Fn(ThemeAssetType, &mut Window, &mut App)>>,
    pub on_workshop_context_color: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_pick_color:
        Option<Rc<dyn Fn(ThemeTone, String, String, &mut Window, &mut App)>>,
    pub on_workshop_pick_image: Option<Rc<dyn Fn(ThemeTone, String, &mut Window, &mut App)>>,
    pub on_workshop_remove_asset: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_workshop_toggle_live_preview: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_workshop_tool: Option<Rc<dyn Fn(Option<WorkshopTool>, &mut Window, &mut App)>>,
    pub on_workshop_canvas_editing: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_workshop_width: Option<Rc<dyn Fn(u16, &mut Window, &mut App)>>,
    pub on_workshop_replace_project: Option<Rc<dyn Fn(WorkshopProject, &mut Window, &mut App)>>,
    pub on_workshop_copy_project:
        Option<Rc<dyn Fn(WorkshopProject, ThemeTone, &mut Window, &mut App)>>,
    pub on_workshop_save_project: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_duplicate: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_delete: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_confirm_delete: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_workshop_restore_applied: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_update_base: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_adopt_base: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_cancel_base: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_apply: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_uninstall: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_export_project: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_set_inner_radius: Option<Rc<dyn Fn(f64, &mut Window, &mut App)>>,
}
