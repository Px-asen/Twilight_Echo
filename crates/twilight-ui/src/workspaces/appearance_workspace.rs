//! Native GPUI Appearance, Theme Studio & Theme Workshop Workspace:
//! - [`AppearancePageView`]: Unified `Adjust` (`AppearanceSurfaceInspector` + 2D/3D exploded preview
//!   & `AppearanceViewAngleControl`), `ThemeStudio` (12-part canvas selector, 10 domains, 7 built-in
//!   presets, WCAG contrast guard, cover-accent adaptation, undo/redo), and 100% Native GPUI
//!   `ThemeWorkshop` (Simple|Professional, 6 starter templates, 7x8 decoration layers, 4x4 shell grid
//!   designer, `lightningcss` diagnostic + 1-click auto-repair, `.tep`/`.teworkshop` import/export).
//! - [`BackgroundAppearanceCustomizer`]: Floating/embedded backdrop & liquid glass quick customizer.

use super::{
    WorkspacePalette, badge_pill, labeled_slider_row, labeled_switch_row, section_heading,
    workspace_card, workspace_palette,
};
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrIconButton, BohrInput, BohrSwitch,
    BohrSwitchSize, SearchField,
};
use crate::overlays::ModalDialogShell;
use gpui::{
    App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement, PathBuilder,
    RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled, Window,
    canvas, div, point, px,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use twilight_theme::{
    APPEARANCE_LAYER_SCOPES, AppBackgroundKind, AppBackgroundPage, AppearanceDraft,
    AppearanceLayerScope, AppearanceLayersSettings, BUILT_IN_THEME_PRESET_IDS,
    ComponentMaterialMode, ContrastDiagnostic, ContrastGuardMode, CssDiagnosticSeverity,
    LiquidGlassSettings, ShellSlotPlacement, THEME_SHELL_SLOT_IDS, THEME_SHELL_TRACK_IDS,
    THEME_TOKEN_DEFINITIONS, ThemeIconSlot, ThemeProfileV2, ThemeShellGrid, ThemeShellGridArea,
    ThemeShellLayout, ThemeShellNavigationMode, ThemeShellSlotId, ThemeShellTrackId,
    ThemeTokenDefinition, ThemeTone, WORKSHOP_LAYER_LIMIT, WORKSHOP_SURFACES,
    WORKSHOP_TEMPLATE_IDS, WorkshopDiagnostic, WorkshopDiagnosticReport, WorkshopLayer,
    WorkshopLayerKind, WorkshopProject, WorkshopSurface, compile_workshop_theme,
    create_workshop_template, diagnose_workshop_project, get_built_in_theme_preset,
    repair_workshop_diagnostic, theme_tokens_to_css_variables,
};

pub const APPEARANCE_CAMERA_PITCH_MIN: f64 = -30.0;
pub const APPEARANCE_CAMERA_PITCH_MAX: f64 = 30.0;
pub const APPEARANCE_CAMERA_YAW_MIN: f64 = -60.0;
pub const APPEARANCE_CAMERA_YAW_MAX: f64 = 60.0;
pub const APPEARANCE_CAMERA_ZOOM_MIN: f64 = 0.35;
pub const APPEARANCE_CAMERA_ZOOM_MAX: f64 = 4.0;

/// Active workspace subpage in [`AppearancePageView`].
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

/// Metadata for a single part in the 12-part canvas selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppearancePartMeta {
    pub id: AppearancePartId,
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub layer_scope: Option<AppearanceLayerScope>,
}

/// Complete 12-part catalog matching `APPEARANCE_PARTS`.
pub const ALL_APPEARANCE_PARTS: &[AppearancePartMeta] = &[
    AppearancePartMeta {
        id: AppearancePartId::Overview,
        key: "overview",
        label: "总览",
        hint: "全局主题与整体观感",
        layer_scope: None,
    },
    AppearancePartMeta {
        id: AppearancePartId::InnerPanel,
        key: "inner-panel",
        label: "主内容面板",
        hint: "歌曲列表与核心阅读区背景",
        layer_scope: Some(AppearanceLayerScope::InnerPanel),
    },
    AppearancePartMeta {
        id: AppearancePartId::OuterPanel,
        key: "outer-panel",
        label: "窗口外框",
        hint: "窗口底层背板与边框轮廓",
        layer_scope: Some(AppearanceLayerScope::OuterPanel),
    },
    AppearancePartMeta {
        id: AppearancePartId::Controls,
        key: "controls",
        label: "控件质感",
        hint: "按钮、滑块、开关与输入框",
        layer_scope: Some(AppearanceLayerScope::Controls),
    },
    AppearancePartMeta {
        id: AppearancePartId::Background,
        key: "background",
        label: "窗口背景",
        hint: "纯色、封面模糊与动态流体壁纸",
        layer_scope: Some(AppearanceLayerScope::InnerPanel),
    },
    AppearancePartMeta {
        id: AppearancePartId::Navigation,
        key: "navigation",
        label: "侧边导航栏",
        hint: "导航条材质、字色与选中状态",
        layer_scope: Some(AppearanceLayerScope::Navigation),
    },
    AppearancePartMeta {
        id: AppearancePartId::Material,
        key: "material",
        label: "液态玻璃材质",
        hint: "双Kawase模糊、折射与色散边缘高光",
        layer_scope: Some(AppearanceLayerScope::Material),
    },
    AppearancePartMeta {
        id: AppearancePartId::PlayerBar,
        key: "player-bar",
        label: "底部播放栏",
        hint: "悬浮播放栏尺寸、布局与毛玻璃折射",
        layer_scope: Some(AppearanceLayerScope::PlayerBar),
    },
    AppearancePartMeta {
        id: AppearancePartId::PlayerPage,
        key: "player-page",
        label: "正在播放页",
        hint: "AMLL 歌词、封面舞台与流光背景",
        layer_scope: None,
    },
    AppearancePartMeta {
        id: AppearancePartId::Card,
        key: "card",
        label: "专辑/歌单卡片",
        hint: "圆角、悬停光效与投影层次",
        layer_scope: Some(AppearanceLayerScope::Card),
    },
    AppearancePartMeta {
        id: AppearancePartId::GlobalFont,
        key: "global-font",
        label: "全局字体排版",
        hint: "界面字体族、字重与标题大小写",
        layer_scope: None,
    },
    AppearancePartMeta {
        id: AppearancePartId::AppearanceTheme,
        key: "appearance-theme",
        label: "主题配色方案",
        hint: "浅色/深色基调、强调色与对比度保护",
        layer_scope: None,
    },
];

impl AppearancePartId {
    pub fn meta(self) -> &'static AppearancePartMeta {
        ALL_APPEARANCE_PARTS
            .iter()
            .find(|p| p.id == self)
            .unwrap_or(&ALL_APPEARANCE_PARTS[0])
    }

    pub fn from_key(key: &str) -> Option<Self> {
        ALL_APPEARANCE_PARTS
            .iter()
            .find(|p| p.key == key)
            .map(|p| p.id)
    }
}

/// Helper returning ordered metadata for all 12 Studio canvas parts.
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
        match self {
            Self::Presets => "预设与方案",
            Self::Personalization => "配色与强调色",
            Self::Shell => "外壳与卡片",
            Self::Navigation => "导航布局",
            Self::Library => "媒体库与列表",
            Self::Typography => "字体排版",
            Self::Player => "播放与歌词",
            Self::Windows => "多窗口外观",
            Self::Motion => "动效与过渡",
            Self::Advanced => "高级令牌 (168)",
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
        match self {
            Self::Dashboard => "主页视图",
            Self::Player => "播放页视图",
            Self::Equalizer => "均衡器视图",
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
            spacing_px: 26.0,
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
        self.spacing_px = self.spacing_px.clamp(0.0, 72.0);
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
    ("outer", "窗口外框", AppearancePartId::OuterPanel),
    ("background", "背景层", AppearancePartId::Background),
    ("content", "主内容层", AppearancePartId::InnerPanel),
    ("navigation", "侧边导航", AppearancePartId::Navigation),
    ("player", "播放栏", AppearancePartId::PlayerBar),
    ("title", "标题栏", AppearancePartId::Controls),
];

/// Projects the 6 shell layers into exploded isometric 2D offsets for [`AppearancePageView`].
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

/// Simple vs Professional Workshop editor complexity (`WorkshopOnboarding.vue` / `workshopCatalog.ts`).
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

/// Returns whether a token belongs to the Simple Workshop preset surface (`WORKSHOP_SIMPLE_TOKENS`).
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
    pub active_surface: WorkshopSurface,
    pub selected_layer_id: Option<String>,
    pub active_simple_group: String,
    pub grid_brush: ThemeShellGridArea,
    pub diagnostics: WorkshopDiagnosticReport,
    pub compiled_preview_vars: usize,
    pub dirty: bool,
    pub notice: String,
}

impl Default for ThemeWorkshopPageState {
    fn default() -> Self {
        let project = create_workshop_template("workshop-default", "minimal")
            .unwrap_or_else(|_| WorkshopProject::new("workshop-default", "新主题", None));
        let diagnostics = diagnose_workshop_project(&project);
        let compiled_preview_vars = compile_workshop_theme(&project)
            .map(|c| c.variables.len())
            .unwrap_or(0);
        Self {
            mode: WorkshopMode::Simple,
            project,
            active_surface: WorkshopSurface::App,
            selected_layer_id: None,
            active_simple_group: "配色".into(),
            grid_brush: ThemeShellGridArea::Slot(ThemeShellSlotId::Content),
            diagnostics,
            compiled_preview_vars,
            dirty: false,
            notice: String::new(),
        }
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
        self.diagnostics = diagnose_workshop_project(&self.project);
        self.compiled_preview_vars = compile_workshop_theme(&self.project)
            .map(|c| c.variables.len())
            .unwrap_or(0);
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

/// Complete view-model driving [`AppearancePageView`].
#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceWorkspaceModel {
    pub active_tab: AppearanceWorkspaceTab,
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
}

impl Default for AppearanceWorkspaceModel {
    fn default() -> Self {
        Self {
            active_tab: AppearanceWorkspaceTab::Adjust,
            tone: ThemeTone::Dark,
            active_part: AppearancePartId::Overview,
            studio_domain: ThemeStudioDomain::Presets,
            preview_surface: ThemePreviewSurface::Dashboard,
            selected_preset_id: "builtin:twilight-echo-default".into(),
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
        }
    }
}

/// Actions emitted by [`AppearancePageView`].
#[derive(Clone, Default)]
pub struct AppearanceWorkspaceActions {
    pub on_select_tab: Option<Rc<dyn Fn(AppearanceWorkspaceTab, &mut Window, &mut App)>>,
    pub on_set_tone: Option<Rc<dyn Fn(ThemeTone, &mut Window, &mut App)>>,
    pub on_select_part: Option<Rc<dyn Fn(AppearancePartId, &mut Window, &mut App)>>,
    pub on_select_domain: Option<Rc<dyn Fn(ThemeStudioDomain, &mut Window, &mut App)>>,
    pub on_select_preview_surface: Option<Rc<dyn Fn(ThemePreviewSurface, &mut Window, &mut App)>>,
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
    pub on_workshop_repair: Option<Rc<dyn Fn(WorkshopDiagnostic, &mut Window, &mut App)>>,
    pub on_workshop_import: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_workshop_export_tep: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_toggle_dropdown: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App)>>,
    pub on_undo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_redo: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_save: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

/// Complete GPUI Appearance, Theme Studio & Native Theme Workshop Workspace.
#[derive(IntoElement)]
pub struct AppearancePageView {
    id: ElementId,
    model: AppearanceWorkspaceModel,
    actions: AppearanceWorkspaceActions,
    style: StyleRefinement,
}

impl AppearancePageView {
    pub fn new(id: impl Into<ElementId>, model: AppearanceWorkspaceModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: AppearanceWorkspaceActions::default(),
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: AppearanceWorkspaceActions) -> Self {
        self.actions = actions;
        self
    }

    fn render_top_bar(&self, _pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let on_tab_adj = self.actions.on_select_tab.clone();
        let on_tab_stu = self.actions.on_select_tab.clone();
        let on_tab_ws = self.actions.on_select_tab.clone();
        let on_tone_l = self.actions.on_set_tone.clone();
        let on_tone_d = self.actions.on_set_tone.clone();
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_save = self.actions.on_save.clone();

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
                        BohrButton::new(format!("{}-tab-adj", self.id), "实时外观调校")
                            .variant(if model.active_tab == AppearanceWorkspaceTab::Adjust {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::NavigationAppearance)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tab_adj {
                                    cb(AppearanceWorkspaceTab::Adjust, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-tab-stu", self.id), "Theme Studio 工作室")
                            .variant(if model.active_tab == AppearanceWorkspaceTab::Studio {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::NavigationLayers)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tab_stu {
                                    cb(AppearanceWorkspaceTab::Studio, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-tab-ws", self.id), "Theme Workshop 工坊")
                            .variant(if model.active_tab == AppearanceWorkspaceTab::Workshop {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::NavigationPlugin)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tab_ws {
                                    cb(AppearanceWorkspaceTab::Workshop, w, a);
                                }
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        BohrButton::new(format!("{}-tone-light", self.id), "纯白浅色")
                            .variant(if model.tone == ThemeTone::PureWhite {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Ghost
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::NavigationDay)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tone_l {
                                    cb(ThemeTone::PureWhite, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-tone-dark", self.id), "深邃暗色")
                            .variant(if model.tone == ThemeTone::Dark {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Ghost
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::NavigationNight)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tone_d {
                                    cb(ThemeTone::Dark, w, a);
                                }
                            }),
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
                            format!("{}-save", self.id),
                            if model.dirty {
                                "保存并应用 *"
                            } else {
                                "已应用"
                            },
                        )
                        .variant(if model.dirty {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_save {
                                cb(w, a);
                            }
                        }),
                    ),
            )
    }

    fn render_part_selector(&self, pal: &WorkspacePalette) -> gpui::Div {
        let mut strip = div().flex().flex_wrap().gap(px(6.0));
        for meta in ALL_APPEARANCE_PARTS {
            let selected = self.model.active_part == meta.id;
            let pid = meta.id;
            let on_sel = self.actions.on_select_part.clone();
            strip = strip.child(
                BohrButton::new(format!("{}-part-{}", self.id, meta.key), meta.label)
                    .variant(if selected {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(pid, w, a);
                        }
                    }),
            );
        }
        let meta = self.model.active_part.meta();
        workspace_card(format!("{}-parts-strip", self.id), pal)
            .child(section_heading(
                format!("12 部件画布选择器 · 当前: {}", meta.label),
                meta.hint,
                pal,
            ))
            .child(strip)
    }

    fn render_window_preview(&self, pal: &WorkspacePalette) -> gpui::Div {
        let projections = project_appearance_layers_2d(self.model.camera, self.model.active_part);
        let cam = self.model.camera;
        let on_surf = self.actions.on_select_preview_surface.clone();

        let mut surface_row = div().flex().items_center().gap(px(6.0));
        for &surf in ThemePreviewSurface::ALL {
            let active = self.model.preview_surface == surf;
            let cb_s = on_surf.clone();
            surface_row = surface_row.child(
                BohrButton::new(format!("{}-prev-s-{:?}", self.id, surf), surf.label())
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &cb_s {
                            cb(surf, w, a);
                        }
                    }),
            );
        }

        let cam_yaw = cam.clamp();
        let cam_pitch = cam.clamp();
        let cam_zoom = cam.clamp();
        let mut cam_rest = cam.clamp();
        cam_rest.restore_2d();
        let on_cam1 = self.actions.on_update_camera.clone();
        let on_cam2 = self.actions.on_update_camera.clone();
        let on_cam3 = self.actions.on_update_camera.clone();
        let on_cam4 = self.actions.on_update_camera.clone();
        let on_cam5 = self.actions.on_update_camera.clone();

        // Draw curved ViewAngle ruler arcs with GPUI PathBuilder + stacked projected cards.
        let arc_color = pal.primary;
        let guide_color = pal.card_border;
        let angle_canvas = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                let w = f32::from(bounds.size.width).max(1.0);
                let h = f32::from(bounds.size.height).max(1.0);
                let mut yaw_arc = PathBuilder::stroke(px(1.6));
                yaw_arc.move_to(point(
                    bounds.origin.x + px(12.0),
                    bounds.origin.y + px(h - 10.0),
                ));
                yaw_arc.curve_to(
                    point(
                        bounds.origin.x + px(w - 12.0),
                        bounds.origin.y + px(h - 10.0),
                    ),
                    point(
                        bounds.origin.x + px(w * 0.5),
                        bounds.origin.y + px(h - 32.0),
                    ),
                );
                if let Ok(path) = yaw_arc.build() {
                    win.paint_path(path, guide_color);
                }
                let yaw_norm = ((cam.yaw_deg - APPEARANCE_CAMERA_YAW_MIN)
                    / (APPEARANCE_CAMERA_YAW_MAX - APPEARANCE_CAMERA_YAW_MIN))
                    as f32;
                let mx = bounds.origin.x + px(12.0 + (w - 24.0) * yaw_norm);
                let my = bounds.origin.y + px(h - 20.0);
                let mut marker = PathBuilder::fill();
                marker.add_polygon(
                    &[
                        point(mx - px(5.0), my),
                        point(mx, my - px(5.0)),
                        point(mx + px(5.0), my),
                        point(mx, my + px(5.0)),
                    ],
                    true,
                );
                if let Ok(path) = marker.build() {
                    win.paint_path(path, arc_color);
                }
            },
        )
        .h(px(36.0))
        .w_full();

        let mut layer_stage = div()
            .relative()
            .w_full()
            .h(px(210.0))
            .overflow_hidden()
            .rounded(pal.radius_md)
            .bg(pal.bg)
            .border_1()
            .border_color(pal.card_border);
        for (idx, layer) in projections.iter().enumerate() {
            let part = layer.part;
            let on_pick = self.actions.on_select_part.clone();
            let active = self.model.active_part == part;
            let pad_base = 24.0 + idx as f32 * 4.0;
            layer_stage = layer_stage.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-lyr-{}",
                        self.id, layer.layer_id
                    ))))
                    .absolute()
                    .left(px(pad_base + layer.offset_x))
                    .top(px(22.0 + idx as f32 * 18.0 + layer.offset_y))
                    .w(px(240.0 * layer.scale.min(1.25)))
                    .h(px(64.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(pal.radius_md)
                    .bg(if active {
                        pal.primary_soft
                    } else {
                        pal.card_bg
                    })
                    .border_1()
                    .border_color(if active { pal.primary } else { pal.card_border })
                    .opacity(layer.opacity)
                    .cursor_pointer()
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_pick {
                            cb(part, w, a);
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(format!("L{} · {}", idx + 1, layer.label)),
                            )
                            .child(badge_pill(layer.layer_id, pal.fg_muted, pal.hover_bg)),
                    ),
            );
        }

        workspace_card(format!("{}-preview", self.id), pal)
            .flex_1()
            .min_w(px(330.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(section_heading(
                        "2D/3D 分层窗口预览 (AppearanceWindowPreview)",
                        "点击层卡片定位部件 · 调节俯仰/偏航开启爆炸图",
                        pal,
                    ))
                    .child(surface_row),
            )
            .child(layer_stage)
            .child(angle_canvas)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().w(px(160.0)).child(labeled_slider_row(
                        format!("{}-cam-yaw", self.id),
                        "左右视角 (Yaw)",
                        "°",
                        cam.yaw_deg,
                        APPEARANCE_CAMERA_YAW_MIN,
                        APPEARANCE_CAMERA_YAW_MAX,
                        1.0,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_cam1 {
                                let mut next = cam_yaw;
                                next.yaw_deg = v;
                                next.exploded_3d = true;
                                cb(next.clamp(), w, a);
                            }
                        },
                        pal,
                    )))
                    .child(div().w(px(160.0)).child(labeled_slider_row(
                        format!("{}-cam-pitch", self.id),
                        "上下视角 (Pitch)",
                        "°",
                        cam.pitch_deg,
                        APPEARANCE_CAMERA_PITCH_MIN,
                        APPEARANCE_CAMERA_PITCH_MAX,
                        1.0,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_cam2 {
                                let mut next = cam_pitch;
                                next.pitch_deg = v;
                                next.exploded_3d = true;
                                cb(next.clamp(), w, a);
                            }
                        },
                        pal,
                    )))
                    .child(div().w(px(160.0)).child(labeled_slider_row(
                        format!("{}-cam-zoom", self.id),
                        "相机缩放 (Zoom)",
                        "x",
                        cam.zoom,
                        APPEARANCE_CAMERA_ZOOM_MIN,
                        APPEARANCE_CAMERA_ZOOM_MAX,
                        0.05,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_cam3 {
                                let mut next = cam_zoom;
                                next.zoom = v;
                                cb(next.clamp(), w, a);
                            }
                        },
                        pal,
                    )))
                    .child(
                        BohrButton::new(format!("{}-cam-3d", self.id), "切换 3D 爆炸视图")
                            .variant(if cam.exploded_3d {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_cam4 {
                                    let mut next = cam;
                                    next.exploded_3d = !next.exploded_3d;
                                    if next.exploded_3d && next.yaw_deg == 0.0 {
                                        next.yaw_deg = 22.0;
                                        next.pitch_deg = -10.0;
                                    }
                                    cb(next.clamp(), w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-cam-reset", self.id), "返回 2D")
                            .variant(BohrButtonVariant::Ghost)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_cam5 {
                                    cb(cam_rest, w, a);
                                }
                            }),
                    ),
            )
    }

    fn render_adjust_tab(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let preview = self.render_window_preview(pal);

        // Surface Inspector (7 scopes x 2 tones + Liquid Glass tuning)
        let mut scope_row = div().flex().flex_wrap().gap(px(4.0));
        for &scope in APPEARANCE_LAYER_SCOPES {
            let active = model.active_layer_scope == scope;
            let on_scope = self.actions.on_select_layer_scope.clone();
            scope_row = scope_row.child(
                BohrButton::new(format!("{}-sc-{}", self.id, scope.as_str()), scope.as_str())
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_scope {
                            cb(scope, w, a);
                        }
                    }),
            );
        }

        let lg = &model.draft.liquid_glass;
        let tone_theme = match model.tone {
            ThemeTone::PureWhite => lg.light,
            ThemeTone::Dark => lg.dark,
        };
        let scope = model.active_layer_scope;
        let cur_mode = model
            .layers
            .scopes
            .get(&scope)
            .map(|st| match model.tone {
                ThemeTone::PureWhite => st.light.material.mode,
                ThemeTone::Dark => st.dark.material.mode,
            })
            .unwrap_or(ComponentMaterialMode::Theme);

        let mat_modes = [
            (ComponentMaterialMode::Theme, "主题默认"),
            (ComponentMaterialMode::Solid, "纯色实底"),
            (ComponentMaterialMode::Frosted, "磨砂模糊"),
            (ComponentMaterialMode::LiquidGlass, "液态玻璃"),
        ];
        let mut mat_row = div().flex().flex_wrap().gap(px(6.0));
        for (mode_val, label) in mat_modes {
            let on_mat = self.actions.on_update_material_mode.clone();
            mat_row = mat_row.child(
                BohrButton::new(format!("{}-mat-{:?}", self.id, mode_val), label)
                    .variant(if cur_mode == mode_val {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_mat {
                            cb(scope, mode_val, w, a);
                        }
                    }),
            );
        }

        let lg_base1 = *lg;
        let lg_base2 = *lg;
        let lg_base3 = *lg;
        let lg_base4 = *lg;
        let is_dark = model.tone == ThemeTone::Dark;
        let on_lg1 = self.actions.on_update_liquid_glass.clone();
        let on_lg2 = self.actions.on_update_liquid_glass.clone();
        let on_lg3 = self.actions.on_update_liquid_glass.clone();
        let on_lg4 = self.actions.on_update_liquid_glass.clone();

        let inspector = workspace_card(format!("{}-inspector", self.id), pal)
            .w(px(360.0))
            .flex_shrink_0()
            .child(section_heading(
                "外观表面检视器 (7 作用域 × 2 色调)",
                format!("当前图层域: {} ({:?})", scope.as_str(), model.tone),
                pal,
            ))
            .child(scope_row)
            .child(mat_row)
            .child(labeled_slider_row(
                format!("{}-lg-blur", self.id),
                "Dual-Kawase 模糊半径",
                "px",
                tone_theme.blur_amount,
                0.0,
                24.0,
                0.5,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_lg1 {
                        let mut next = lg_base1;
                        if is_dark {
                            next.dark.blur_amount = v;
                        } else {
                            next.light.blur_amount = v;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-lg-disp", self.id),
                "液态折射位移强度",
                "%",
                tone_theme.displacement_scale,
                0.0,
                160.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_lg2 {
                        let mut next = lg_base2;
                        if is_dark {
                            next.dark.displacement_scale = v;
                        } else {
                            next.light.displacement_scale = v;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-lg-sat", self.id),
                "玻璃饱和度",
                "%",
                tone_theme.saturation,
                80.0,
                220.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_lg3 {
                        let mut next = lg_base3;
                        if is_dark {
                            next.dark.saturation = v;
                        } else {
                            next.light.saturation = v;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-lg-spec", self.id),
                "边缘高光不透明度",
                "%",
                tone_theme.specular_opacity,
                0.0,
                100.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_lg4 {
                        let mut next = lg_base4;
                        if is_dark {
                            next.dark.specular_opacity = v;
                        } else {
                            next.light.specular_opacity = v;
                        }
                        cb(next, w, a);
                    }
                },
                pal,
            ));

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_part_selector(pal))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(12.0))
                    .child(preview)
                    .child(inspector),
            )
    }

    fn render_studio_tab(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;

        // 10 Studio Domains sidebar
        let mut domain_sidebar = workspace_card(format!("{}-st-dom", self.id), pal)
            .w(px(210.0))
            .flex_shrink_0()
            .child(section_heading(
                "Theme Studio 域 (10)",
                "主题结构分区配置",
                pal,
            ));
        for &dom in ALL_STUDIO_DOMAINS {
            let active = model.studio_domain == dom;
            let on_dom = self.actions.on_select_domain.clone();
            domain_sidebar = domain_sidebar.child(
                BohrButton::new(format!("{}-dom-{}", self.id, dom.as_str()), dom.label())
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .full_width(true)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_dom {
                            cb(dom, w, a);
                        }
                    }),
            );
        }

        // Right Studio Configurator (7 Built-in Presets + Cover Accent + 168 Token Search + WCAG Contrast Guard)
        let on_search = self.actions.on_search_tokens.clone();
        let on_cov = self.actions.on_toggle_cover_accent.clone();
        let mut preset_grid = div().flex().flex_wrap().gap(px(6.0));
        for &pid in BUILT_IN_THEME_PRESET_IDS {
            let id_str = pid.as_str().to_string();
            let active = model.selected_preset_id == id_str;
            let name = get_built_in_theme_preset(pid.as_str())
                .map(|p| p.name.clone())
                .unwrap_or_else(|| id_str.clone());
            let on_pre = self.actions.on_select_preset.clone();
            preset_grid = preset_grid.child(
                BohrButton::new(format!("{}-pre-{}", self.id, pid.layout_key()), name)
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_pre {
                            cb(id_str.clone(), w, a);
                        }
                    }),
            );
        }

        let needle = model.search_query.trim().to_ascii_lowercase();
        let matching_tokens: Vec<&ThemeTokenDefinition> = THEME_TOKEN_DEFINITIONS
            .iter()
            .filter(|t| {
                needle.is_empty()
                    || t.id.to_ascii_lowercase().contains(&needle)
                    || t.css_variable.to_ascii_lowercase().contains(&needle)
            })
            .take(10)
            .collect();

        let mut token_card = workspace_card(format!("{}-st-toks", self.id), pal)
            .child(section_heading(
                format!(
                    "内置预设 (7) 与设计令牌 ({} 个)",
                    THEME_TOKEN_DEFINITIONS.len()
                ),
                format!("当前域: {}", model.studio_domain.label()),
                pal,
            ))
            .child(preset_grid)
            .child(labeled_switch_row(
                format!("{}-cov-acc", self.id),
                "专辑封面自适应主色调 (adaptive: cover-accent)",
                "播放切歌时动态重算表面叠加色与 WCAG 安全对比度",
                model.cover_accent_enabled,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_cov {
                        cb(v, w, a);
                    }
                },
                pal,
            ))
            .child(
                SearchField::new(
                    format!("{}-tok-search", self.id),
                    model.search_query.clone(),
                )
                .placeholder("检索 --te-* 令牌或 ID...")
                .on_change(move |q, w, a| {
                    if let Some(cb) = &on_search {
                        cb(q, w, a);
                    }
                }),
            );

        for tok in matching_tokens {
            let def_val = match model.tone {
                ThemeTone::PureWhite => tok.default_pure_white,
                ThemeTone::Dark => tok.default_dark,
            };
            token_card =
                token_card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(8.0))
                        .bg(pal.bg)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.fg)
                                        .child(tok.id),
                                )
                                .child(div().text_size(px(10.0)).text_color(pal.fg_muted).child(
                                    format!("{} · surface: {}", tok.css_variable, tok.surface),
                                )),
                        )
                        .child(badge_pill(def_val, pal.fg, pal.hover_bg)),
                );
        }

        // WCAG Contrast Guard diagnostics card
        let mut contrast_card = workspace_card(format!("{}-wcag", self.id), pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    format!(
                        "WCAG 对比度守卫 ({} 条提醒)",
                        model.contrast_diagnostics.len()
                    ),
                    "自动检测文本与背景叠加后的相对亮度比 (>= 4.5:1)",
                    pal,
                ))
                .child(badge_pill(
                    format!("{:?}", model.contrast_guard_mode),
                    pal.primary,
                    pal.primary_soft,
                )),
        );
        for diag in model.contrast_diagnostics.iter().take(6) {
            let fg_id = diag.foreground_token_id.clone();
            let on_fix = self.actions.on_fix_contrast.clone();
            contrast_card = contrast_card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .p(px(8.0))
                    .rounded(px(8.0))
                    .bg(pal.warning.opacity(0.12))
                    .child(div().text_size(px(12.0)).text_color(pal.fg).child(format!(
                        "{} / {} = {:.2}:1 (< {:.1}:1)",
                        diag.foreground_token_id,
                        diag.background_token_id,
                        diag.ratio,
                        diag.minimum
                    )))
                    .child(
                        BohrButton::new(
                            format!("{}-fix-{}", self.id, diag.foreground_token_id),
                            "一键修正",
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Primary)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_fix {
                                cb(fg_id.clone(), w, a);
                            }
                        }),
                    ),
            );
        }

        let center_and_right = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .flex_1()
            .min_w(px(340.0))
            .child(self.render_window_preview(pal))
            .child(token_card)
            .child(contrast_card);

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_part_selector(pal))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(12.0))
                    .child(domain_sidebar)
                    .child(center_and_right),
            )
    }

    fn render_workshop_tab(&self, pal: &WorkspacePalette) -> gpui::Div {
        let ws = &self.model.workshop;
        let tone = self.model.tone;
        let on_simp = self.actions.on_workshop_mode.clone();
        let on_prof = self.actions.on_workshop_mode.clone();
        let on_imp = self.actions.on_workshop_import.clone();
        let on_exp = self.actions.on_workshop_export_tep.clone();

        // Top mode & .tep/.teworkshop toolbar
        let mut bar = workspace_card(format!("{}-ws-bar", self.id), pal)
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
                        BohrButton::new(format!("{}-ws-simple", self.id), "简易工坊 (Simple)")
                            .variant(if ws.mode == WorkshopMode::Simple {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_simp {
                                    cb(WorkshopMode::Simple, w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-ws-pro", self.id), "专业工坊 (Professional)")
                            .variant(if ws.mode == WorkshopMode::Professional {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_prof {
                                    cb(WorkshopMode::Professional, w, a);
                                }
                            }),
                    )
                    .child(badge_pill(
                        format!(
                            "{} v{} · {} 个导出变量",
                            ws.project.name, ws.project.version, ws.compiled_preview_vars
                        ),
                        pal.fg,
                        pal.hover_bg,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        BohrButton::new(format!("{}-ws-imp", self.id), "导入 .teworkshop / .tep")
                            .variant(BohrButtonVariant::Secondary)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_imp {
                                    cb(w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-ws-exp", self.id), "导出 .tep 插件包")
                            .variant(BohrButtonVariant::Primary)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_exp {
                                    cb(w, a);
                                }
                            }),
                    ),
            );

        // Starter Templates (all 6 templates)
        let mut tmpl_row = div().flex().flex_wrap().gap(px(6.0)).w_full();
        for &tid in WORKSHOP_TEMPLATE_IDS {
            let tmpl_id = tid.to_string();
            let on_t = self.actions.on_workshop_template.clone();
            tmpl_row = tmpl_row.child(
                BohrButton::new(format!("{}-tmpl-{tid}", self.id), format!("模板: {tid}"))
                    .variant(BohrButtonVariant::Ghost)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_t {
                            cb(tmpl_id.clone(), w, a);
                        }
                    }),
            );
        }
        bar = bar.child(tmpl_row);

        // 7x8 Surface Decoration Layer Stack
        let mut surface_tabs = div().flex().flex_wrap().gap(px(4.0));
        for &surf in WORKSHOP_SURFACES {
            let active = ws.active_surface == surf;
            let on_s = self.actions.on_workshop_select_surface.clone();
            surface_tabs = surface_tabs.child(
                BohrButton::new(format!("{}-ws-s-{}", self.id, surf.as_str()), surf.as_str())
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_s {
                            cb(surf, w, a);
                        }
                    }),
            );
        }

        let cur_layers = ws
            .project
            .layers
            .as_ref()
            .and_then(|map| map.for_tone(tone).get(&ws.active_surface))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let on_add_img = self.actions.on_workshop_add_layer.clone();
        let on_add_grad = self.actions.on_workshop_add_layer.clone();
        let on_up_lyr = self.actions.on_workshop_move_layer.clone();
        let on_dn_lyr = self.actions.on_workshop_move_layer.clone();

        let mut layers_card = workspace_card(format!("{}-ws-layers", self.id), pal)
            .flex_1()
            .min_w(px(340.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_heading(
                        format!(
                            "装饰图层堆叠 ({} 表面 · {}/{})",
                            ws.active_surface.as_str(),
                            cur_layers.len(),
                            WORKSHOP_LAYER_LIMIT
                        ),
                        "支持 7 大页面区域 × 每区最多 8 个图片或渐变层",
                        pal,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(4.0))
                            .child(
                                BohrButton::new(format!("{}-add-img", self.id), "+ 图片层")
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .disabled(cur_layers.len() >= WORKSHOP_LAYER_LIMIT)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_add_img {
                                            cb(WorkshopLayerKind::Image, w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(format!("{}-add-grad", self.id), "+ 渐变层")
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .disabled(cur_layers.len() >= WORKSHOP_LAYER_LIMIT)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_add_grad {
                                            cb(WorkshopLayerKind::Gradient, w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(format!("{}-lyr-up", self.id), "上移")
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_up_lyr {
                                            cb(-1, w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(format!("{}-lyr-dn", self.id), "下移")
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_dn_lyr {
                                            cb(1, w, a);
                                        }
                                    }),
                            ),
                    ),
            )
            .child(surface_tabs);

        for layer in cur_layers {
            let lid = layer.id.clone();
            let on_tog_v = self.actions.on_workshop_toggle_layer.clone();
            layers_card = layers_card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(8.0))
                    .rounded(px(8.0))
                    .bg(pal.bg)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.fg)
                                    .child(format!(
                                        "{} ({:?} · 不透明度 {:.0}% · 模糊 {:.0}px)",
                                        layer.name,
                                        layer.kind,
                                        layer.opacity * 100.0,
                                        layer.blur
                                    )),
                            )
                            .child(div().text_size(px(10.0)).text_color(pal.fg_muted).child(
                                format!(
                                    "触发: {} · 位置 ({:.0}%, {:.0}%)",
                                    layer.condition.as_str(),
                                    layer.x,
                                    layer.y
                                ),
                            )),
                    )
                    .child(
                        BohrSwitch::new(format!("{}-lv-{}", self.id, layer.id), layer.visible)
                            .size(BohrSwitchSize::Md)
                            .on_toggle(move |_, w, a| {
                                if let Some(cb) = &on_tog_v {
                                    cb(lid.clone(), w, a);
                                }
                            }),
                    ),
            );
        }

        // 4x4 ThemeShellLayout Visual Grid Designer
        let layout_view = ws
            .project
            .layout
            .as_ref()
            .and_then(|o| o.as_ref())
            .cloned()
            .unwrap_or_else(default_shell_layout);
        let grid = &layout_view.desktop;
        let valid_grid = grid.is_valid();

        let brush_slots = [
            ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar),
            ThemeShellGridArea::Slot(ThemeShellSlotId::Navigation),
            ThemeShellGridArea::Slot(ThemeShellSlotId::Content),
            ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar),
            ThemeShellGridArea::Empty,
        ];
        let mut brush_row = div().flex().flex_wrap().gap(px(4.0));
        for area in brush_slots {
            let active = ws.grid_brush == area;
            let on_br = self.actions.on_workshop_grid_brush.clone();
            brush_row = brush_row.child(
                BohrButton::new(format!("{}-br-{}", self.id, area.as_str()), area.as_str())
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_br {
                            cb(area, w, a);
                        }
                    }),
            );
        }

        let mut grid_matrix = div().flex().flex_col().gap(px(4.0));
        for (r_idx, row) in grid.areas.iter().enumerate() {
            let mut row_el = div().flex().gap(px(4.0));
            for (c_idx, cell) in row.iter().enumerate() {
                let on_cell = self.actions.on_workshop_paint_cell.clone();
                let filled = *cell != ThemeShellGridArea::Empty;
                row_el = row_el.child(
                    BohrButton::new(format!("{}-g-{r_idx}-{c_idx}", self.id), cell.as_str())
                        .variant(if filled {
                            BohrButtonVariant::Secondary
                        } else {
                            BohrButtonVariant::Ghost
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_cell {
                                cb(r_idx, c_idx, w, a);
                            }
                        }),
                );
            }
            grid_matrix = grid_matrix.child(row_el);
        }

        let mut layout_card = workspace_card(format!("{}-ws-layout", self.id), pal)
            .w(px(360.0))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_heading(
                        "4×4 Shell Grid 布局设计器",
                        "所有占据格子必须构成连续矩形并包含 titleBar 与 content",
                        pal,
                    ))
                    .child(badge_pill(
                        if valid_grid {
                            "矩阵有效"
                        } else {
                            "非矩形/缺失区域"
                        },
                        if valid_grid { pal.success } else { pal.danger },
                        if valid_grid {
                            pal.success.opacity(0.16)
                        } else {
                            pal.danger.opacity(0.16)
                        },
                    )),
            )
            .child(brush_row)
            .child(grid_matrix);

        // Show column track summary + first column track selector example
        let col_summary: Vec<&str> = grid.columns.iter().map(|c| c.as_str()).collect();
        layout_card = layout_card.child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
            format!(
                "列轨道: [{}] · 行数: {} · 导航模式: {}",
                col_summary.join(", "),
                grid.rows.len(),
                layout_view.navigation.unwrap_or_default().as_str()
            ),
        ));

        // Diagnostics & 1-Click Auto-Repair Panel (lightningcss + semantic)
        let mut diag_card = workspace_card(format!("{}-ws-diag", self.id), pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    format!(
                        "lightningcss 与工程预检 ({} 错误 · {} 警告)",
                        ws.diagnostics.errors, ws.diagnostics.warnings
                    ),
                    "自动检测无效 CSS 属性、未引用资源、非矩形布局与低对比度色对",
                    pal,
                ))
                .child(badge_pill(
                    if ws.diagnostics.errors == 0 {
                        "可打包发布"
                    } else {
                        "存在阻塞错误"
                    },
                    if ws.diagnostics.errors == 0 {
                        pal.success
                    } else {
                        pal.danger
                    },
                    if ws.diagnostics.errors == 0 {
                        pal.success.opacity(0.16)
                    } else {
                        pal.danger.opacity(0.16)
                    },
                )),
        );

        for diag in ws.diagnostics.diagnostics.iter().take(10) {
            let d_clone = diag.clone();
            let on_rep = self.actions.on_workshop_repair.clone();
            let color = match diag.severity {
                CssDiagnosticSeverity::Error => pal.danger,
                CssDiagnosticSeverity::Warning => pal.warning,
                CssDiagnosticSeverity::Info => pal.primary,
            };
            let mut row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .p(px(8.0))
                .rounded(px(8.0))
                .bg(color.opacity(0.12))
                .child(
                    div().flex().flex_col().flex_1().min_w_0().child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(format!("[{}] {}", diag.code, diag.message)),
                    ),
                );
            if diag.repair.is_some() {
                row = row.child(
                    BohrButton::new(format!("{}-rep-{}", self.id, diag.id), "一键修复")
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Primary)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_rep {
                                cb(d_clone.clone(), w, a);
                            }
                        }),
                );
            }
            diag_card = diag_card.child(row);
        }

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(12.0))
                    .child(layers_card)
                    .child(layout_card),
            )
            .child(diag_card)
    }
}

impl Styled for AppearancePageView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for AppearancePageView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = workspace_palette(cx);
        let top_bar = self.render_top_bar(&pal);
        let body = match self.model.active_tab {
            AppearanceWorkspaceTab::Adjust => self.render_adjust_tab(&pal),
            AppearanceWorkspaceTab::Studio => self.render_studio_tab(&pal),
            AppearanceWorkspaceTab::Workshop => self.render_workshop_tab(&pal),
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
        root.child(top_bar).child(body)
    }
}

fn default_shell_layout() -> ThemeShellLayout {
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

// Keep unused imports silent when needed by verifying compile cleanliness across exports.
#[allow(dead_code)]
fn _keep_reexports_used() {
    let _ = theme_tokens_to_css_variables;
    let _ = THEME_SHELL_SLOT_IDS;
    let _ = THEME_SHELL_TRACK_IDS;
    let _ = std::mem::size_of::<ShellSlotPlacement>();
}

/// View-model driving the floating or embedded [`BackgroundAppearanceCustomizer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCustomizerModel {
    pub embedded: bool,
    pub compact_toolbar: bool,
    pub target_page: Option<AppBackgroundPage>,
    pub kind: AppBackgroundKind,
    pub color_hex: String,
    pub image_path: String,
    pub blur_px: f64,
    pub dim_percent: f64,
    pub brightness_percent: f64,
    pub scale: f64,
}

impl Default for BackgroundCustomizerModel {
    fn default() -> Self {
        Self {
            embedded: false,
            compact_toolbar: false,
            target_page: None,
            kind: AppBackgroundKind::Color,
            color_hex: "#17181a".into(),
            image_path: String::new(),
            blur_px: 12.0,
            dim_percent: 15.0,
            brightness_percent: 100.0,
            scale: 1.0,
        }
    }
}

#[derive(Clone, Default)]
pub struct BackgroundCustomizerActions {
    pub on_select_page: Option<Rc<dyn Fn(Option<AppBackgroundPage>, &mut Window, &mut App)>>,
    pub on_update: Option<Rc<dyn Fn(BackgroundCustomizerModel, &mut Window, &mut App)>>,
    pub on_pick_image: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_reset: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_close: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

/// Floating / embedded `BackgroundAppearanceCustomizer` GPUI element.
#[derive(IntoElement)]
pub struct BackgroundAppearanceCustomizer {
    id: ElementId,
    model: BackgroundCustomizerModel,
    actions: BackgroundCustomizerActions,
    style: StyleRefinement,
}

impl BackgroundAppearanceCustomizer {
    pub fn new(id: impl Into<ElementId>, model: BackgroundCustomizerModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: BackgroundCustomizerActions::default(),
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: BackgroundCustomizerActions) -> Self {
        self.actions = actions;
        self
    }

    fn build_panel(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let pages: [(Option<AppBackgroundPage>, &str); 5] = [
            (None, "全局默认"),
            (Some(AppBackgroundPage::Local), "本地库"),
            (Some(AppBackgroundPage::Streaming), "在线流媒体"),
            (Some(AppBackgroundPage::Settings), "设置页"),
            (Some(AppBackgroundPage::Player), "播放页"),
        ];
        let mut page_row = div().flex().flex_wrap().gap(px(4.0));
        for (page_opt, label) in pages {
            let active = model.target_page == page_opt;
            let on_p = self.actions.on_select_page.clone();
            page_row = page_row.child(
                BohrButton::new(format!("{}-pg-{label}", self.id), label)
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_p {
                            cb(page_opt, w, a);
                        }
                    }),
            );
        }

        let kinds = [
            (AppBackgroundKind::Theme, "跟随主题"),
            (AppBackgroundKind::Color, "纯色填充"),
            (AppBackgroundKind::Image, "自定义壁纸"),
        ];
        let mut kind_row = div().flex().flex_wrap().gap(px(4.0));
        for (kind, label) in kinds {
            let active = model.kind == kind;
            let base = model.clone();
            let on_k = self.actions.on_update.clone();
            kind_row = kind_row.child(
                BohrButton::new(format!("{}-kd-{:?}", self.id, kind), label)
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_k {
                            let mut next = base.clone();
                            next.kind = kind;
                            cb(next, w, a);
                        }
                    }),
            );
        }

        let base_blur = model.clone();
        let base_dim = model.clone();
        let base_bright = model.clone();
        let base_scale = model.clone();
        let base_hex = model.clone();
        let on_blur = self.actions.on_update.clone();
        let on_dim = self.actions.on_update.clone();
        let on_bright = self.actions.on_update.clone();
        let on_scale = self.actions.on_update.clone();
        let on_hex = self.actions.on_update.clone();
        let on_pick = self.actions.on_pick_image.clone();
        let on_reset = self.actions.on_reset.clone();

        let mut panel = workspace_card(format!("{}-body", self.id), pal)
            .child(section_heading(
                "背景自定义浮窗",
                "按页面独立覆盖壁纸、纯色或玻璃模糊度",
                pal,
            ))
            .child(page_row)
            .child(kind_row);

        if model.kind == AppBackgroundKind::Color {
            panel = panel.child(
                BohrInput::new(format!("{}-hex", self.id), model.color_hex.clone())
                    .placeholder("#17181a")
                    .on_change(move |val, w, a| {
                        if let Some(cb) = &on_hex {
                            let mut next = base_hex.clone();
                            next.color_hex = val;
                            cb(next, w, a);
                        }
                    }),
            );
        } else if model.kind == AppBackgroundKind::Image {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.fg_muted)
                            .text_ellipsis()
                            .child(if model.image_path.is_empty() {
                                "未选择图片".to_string()
                            } else {
                                model.image_path.clone()
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-pick-img", self.id), "选择壁纸图片")
                            .variant(BohrButtonVariant::Secondary)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_pick {
                                    cb(w, a);
                                }
                            }),
                    ),
            );
        }

        panel = panel
            .child(labeled_slider_row(
                format!("{}-blur", self.id),
                "模糊强度",
                "px",
                model.blur_px,
                0.0,
                48.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_blur {
                        let mut next = base_blur.clone();
                        next.blur_px = v;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-dim", self.id),
                "暗角压暗",
                "%",
                model.dim_percent,
                0.0,
                85.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_dim {
                        let mut next = base_dim.clone();
                        next.dim_percent = v;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-bright", self.id),
                "亮度校正",
                "%",
                model.brightness_percent,
                40.0,
                140.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_bright {
                        let mut next = base_bright.clone();
                        next.brightness_percent = v;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-scale", self.id),
                "图片缩放",
                "x",
                model.scale,
                1.0,
                2.5,
                0.05,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_scale {
                        let mut next = base_scale.clone();
                        next.scale = v;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(
                div().flex().justify_end().child(
                    BohrButton::new(format!("{}-reset", self.id), "恢复默认")
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_reset {
                                cb(w, a);
                            }
                        }),
                ),
            );
        panel
    }
}

impl Styled for BackgroundAppearanceCustomizer {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for BackgroundAppearanceCustomizer {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = workspace_palette(cx);
        let panel = self.build_panel(&pal);
        if self.model.embedded {
            return panel.into_any_element();
        }
        let on_close = self.actions.on_close.clone();
        let mut modal = ModalDialogShell::new(self.id.clone())
            .title("页面背景自定义")
            .subtitle("实时调节背景模糊、色调压暗与局部页面覆盖")
            .width(px(440.0))
            .use_glass(true)
            .child(panel);
        if let Some(cb) = on_close {
            modal = modal.on_dismiss(move |w, a| cb(w, a));
        }
        modal.into_any_element()
    }
}
