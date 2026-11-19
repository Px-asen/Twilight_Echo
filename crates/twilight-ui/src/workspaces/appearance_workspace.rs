//! Native GPUI Appearance, Theme Studio & Theme Workshop Workspace:
//! - [`AppearancePageView`]: Unified `Adjust` (`AppearanceSurfaceInspector` + 2D/3D exploded preview
//!   & `AppearanceViewAngleControl`), `ThemeStudio` (12-part canvas selector, 10 domains, 7 built-in
//!   presets, WCAG contrast guard, cover-accent adaptation, undo/redo), and 100% Native GPUI
//!   `ThemeWorkshop` (Simple|Professional, 6 starter templates, 7x8 decoration layers, 4x4 shell grid
//!   designer, `lightningcss` diagnostic + 1-click auto-repair, `.tep`/`.teworkshop` import/export).
//! - [`BackgroundAppearanceCustomizer`]: Floating/embedded backdrop & liquid glass quick customizer.

use super::{
    WorkspacePalette, labeled_slider_row, section_heading, workspace_card, workspace_palette,
};
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput};
use crate::hsla_from_rgb_u8;
use crate::icons::ThemeIcon;
use crate::overlays::ModalDialogShell;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement,
    PathBuilder, Pixels, Point, RenderOnce, SharedString, StyleRefinement, Styled, Window, canvas,
    div, linear_color_stop, linear_gradient, point, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use twilight_theme::{
    AppBackgroundKind, AppBackgroundPage, AppearanceDraft, AppearanceLayerScope,
    AppearanceLayersSettings, ComponentMaterialMode, ContrastDiagnostic, ContrastGuardMode,
    LiquidGlassSettings, ShellSlotPlacement, THEME_SHELL_SLOT_IDS, THEME_SHELL_TRACK_IDS,
    ThemeIconSlot, ThemeProfileV2, ThemeShellGrid, ThemeShellGridArea, ThemeShellLayout,
    ThemeShellNavigationMode, ThemeShellSlotId, ThemeShellTrackId, ThemeTokenDefinition, ThemeTone,
    WORKSHOP_LAYER_LIMIT, WorkshopDiagnostic, WorkshopDiagnosticReport, WorkshopLayer,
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

    fn render_top_header(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let on_export = self.actions.on_workshop_export_tep.clone();
        let on_back_adj = self.actions.on_select_tab.clone();
        let on_go_ws = self.actions.on_select_tab.clone();

        let preset_name = get_built_in_theme_preset(&model.selected_preset_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Twilight Default".to_string());
        let preset_label = match model.active_tab {
            AppearanceWorkspaceTab::Workshop => format!("{preset_name} 自定义"),
            _ => preset_name,
        };

        div()
            .w_full()
            .px(px(40.0))
            .pt(px(18.0))
            .pb(px(12.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(24.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child("自定义主题"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(18.0))
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-export-tep",
                                self.id
                            ))))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_export {
                                    cb(w, a);
                                }
                            })
                            .child("↓ 导出 .TEP"),
                    )
                    .when(model.active_tab != AppearanceWorkspaceTab::Adjust, |this| {
                        this.child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-back-adj",
                                    self.id
                                ))))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_back_adj {
                                        cb(AppearanceWorkspaceTab::Adjust, w, a);
                                    }
                                })
                                .child("← 常用调整"),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(muted)
                            .child(preset_label),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-more-ws",
                                self.id
                            ))))
                            .text_size(px(15.0))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_go_ws {
                                    cb(AppearanceWorkspaceTab::Workshop, w, a);
                                }
                            })
                            .child("⋯"),
                    ),
            )
    }

    fn render_mini_vinyl_canvas(show_front_sleeve: bool) -> gpui::Div {
        let circle_pts = |cx_f: f32, cy_f: f32, r: f32, seg: usize| -> Vec<Point<Pixels>> {
            (0..seg)
                .map(|i| {
                    let a = (i as f32 / seg as f32) * std::f32::consts::TAU;
                    point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()))
                })
                .collect()
        };

        let vinyl_layer = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                let cx_f = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.62;
                let cy_f = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.50;
                let r = 74.0_f32;

                // Soft shadow
                let sh_pts = circle_pts(cx_f + 3.0, cy_f + 6.0, r + 3.0, 56);
                let mut sh_pb = PathBuilder::fill();
                sh_pb.add_polygon(&sh_pts, true);
                if let Ok(path) = sh_pb.build() {
                    win.paint_path(path, hsla_from_rgb_u8(0, 0, 0, 0.35));
                }

                // Pure white grooved vinyl body
                let outer_pts = circle_pts(cx_f, cy_f, r, 64);
                let mut body_pb = PathBuilder::fill();
                body_pb.add_polygon(&outer_pts, true);
                if let Ok(path) = body_pb.build() {
                    win.paint_path(path, hsla_from_rgb_u8(244, 246, 250, 0.98));
                }

                for i in 0..8 {
                    let g_r = r * (0.44 + (i as f32) * 0.068);
                    let g_pts = circle_pts(cx_f, cy_f, g_r, 56);
                    let mut g_pb = PathBuilder::stroke(px(0.9));
                    g_pb.add_polygon(&g_pts, true);
                    if let Ok(path) = g_pb.build() {
                        win.paint_path(path, hsla_from_rgb_u8(204, 210, 222, 0.60));
                    }
                }

                // Royal-blue center label
                let lbl_pts = circle_pts(cx_f, cy_f, r * 0.32, 40);
                let mut lbl_pb = PathBuilder::fill();
                lbl_pb.add_polygon(&lbl_pts, true);
                if let Ok(path) = lbl_pb.build() {
                    win.paint_path(path, hsla_from_rgb_u8(37, 99, 235, 1.0));
                }
                let hole_pts = circle_pts(cx_f, cy_f, r * 0.10, 24);
                let mut hole_pb = PathBuilder::fill();
                hole_pb.add_polygon(&hole_pts, true);
                if let Ok(path) = hole_pb.build() {
                    win.paint_path(path, hsla_from_rgb_u8(18, 24, 38, 0.92));
                }
            },
        )
        .absolute()
        .inset_0();

        div()
            .relative()
            .w(px(260.0))
            .h(px(176.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(vinyl_layer)
            .when(show_front_sleeve, |this| {
                this.child(
                    div()
                        .ml(px(18.0))
                        .w(px(142.0))
                        .h(px(142.0))
                        .rounded(px(14.0))
                        .bg(rgb(0x232730))
                        .border_1()
                        .border_color(rgba(0xffffff16))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            ThemeIcon::new(ThemeIconSlot::NavigationSongs)
                                .size(px(44.0))
                                .color(rgba(0xffffff88)),
                        ),
                )
            })
    }

    fn render_mini_window_stage(&self, _pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let preview_dark = model.tone == ThemeTone::Dark;
        let is_workshop = model.active_tab == AppearanceWorkspaceTab::Workshop;
        let stage_bg = if preview_dark {
            rgb(0x13151b)
        } else {
            rgb(0xf6f7fb)
        };
        let card_bg = if preview_dark {
            rgba(0xffffff06)
        } else {
            rgba(0xffffffe8)
        };
        let border_c = if preview_dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a12)
        };
        let ink = if preview_dark {
            rgb(0xf8fafc)
        } else {
            rgb(0x0f172a)
        };
        let muted = if preview_dark {
            rgb(0x8a93a6)
        } else {
            rgb(0x64748b)
        };

        // Exploded 3D layer preview mode (when user toggles 3D 预览!)
        if model.camera.exploded_3d {
            let projections = project_appearance_layers_2d(model.camera, model.active_part);
            let mut exploded = div()
                .relative()
                .w(px(860.0))
                .h(px(500.0))
                .rounded(px(16.0))
                .bg(stage_bg)
                .border_1()
                .border_color(border_c)
                .overflow_hidden();
            for (idx, layer) in projections.iter().enumerate() {
                let part = layer.part;
                let on_pick = self.actions.on_select_part.clone();
                let active = model.active_part == part;
                let lx = (220.0 + idx as f32 * 24.0 + layer.offset_x).clamp(24.0, 460.0);
                let ty = (48.0 + idx as f32 * 52.0 + layer.offset_y).clamp(24.0, 380.0);
                exploded = exploded.child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{}-exp-{}",
                            self.id, layer.layer_id
                        ))))
                        .absolute()
                        .left(px(lx))
                        .top(px(ty))
                        .w(px(360.0))
                        .h(px(74.0))
                        .px(px(16.0))
                        .rounded(px(12.0))
                        .bg(if active { rgba(0x2563eb33) } else { card_bg })
                        .border_1()
                        .border_color(if active { rgb(0x3b82f6) } else { border_c })
                        .opacity(layer.opacity)
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                            if let Some(cb) = &on_pick {
                                cb(part, w, a);
                            }
                        })
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child(format!("L{} · {}", idx + 1, layer.label)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(layer.layer_id),
                        ),
                );
            }
            return exploded;
        }

        // Miniature TitleBar inside preview window
        let mini_titlebar = div()
            .w_full()
            .h(px(30.0))
            .px(px(14.0))
            .rounded_t(px(10.0))
            .bg(if preview_dark {
                rgb(0x0d0f14)
            } else {
                rgb(0xffffff)
            })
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
                    .gap(px(12.0))
                    .child(
                        ThemeIcon::new(ThemeIconSlot::NavigationMenu)
                            .size(px(12.0))
                            .color(muted),
                    )
                    .child(
                        ThemeIcon::new(ThemeIconSlot::NavigationArtists)
                            .size(px(12.0))
                            .color(muted),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        ThemeIcon::new(ThemeIconSlot::PlaybackEqualizer)
                            .size(px(11.0))
                            .color(muted),
                    )
                    .child(
                        ThemeIcon::new(ThemeIconSlot::NavigationZones)
                            .size(px(11.0))
                            .color(muted),
                    )
                    .child(
                        ThemeIcon::new(ThemeIconSlot::NavigationAppearance)
                            .size(px(11.0))
                            .color(muted),
                    )
                    .child(
                        ThemeIcon::new(ThemeIconSlot::NavigationPlugin)
                            .size(px(11.0))
                            .color(muted),
                    )
                    .child(
                        ThemeIcon::new(ThemeIconSlot::NavigationSettings)
                            .size(px(11.0))
                            .color(muted),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(muted)
                            .child("—   □   ×"),
                    ),
            );

        // Hero card (`夜空中的旋律` + white vinyl)
        let hero_card = div()
            .w_full()
            .px(px(28.0))
            .py(px(22.0))
            .rounded(px(18.0))
            .bg(linear_gradient(
                135.0,
                linear_color_stop(
                    if preview_dark {
                        rgb(0x181c27)
                    } else {
                        rgb(0xeef2ff)
                    },
                    0.0,
                ),
                linear_color_stop(
                    if preview_dark {
                        rgb(0x13161f)
                    } else {
                        rgb(0xf8fafc)
                    },
                    1.0,
                ),
            ))
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(if is_workshop {
                        div()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child("上次播放")
                            .into_any_element()
                    } else {
                        div()
                            .w(px(340.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(rgba(0xffffff14))
                            .into_any_element()
                    })
                    .child(
                        div()
                            .text_size(px(28.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child("夜空中的旋律"),
                    )
                    .child(if is_workshop {
                        div()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child("示例歌手")
                            .into_any_element()
                    } else {
                        div()
                            .w(px(220.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(rgba(0xffffff12))
                            .into_any_element()
                    })
                    .child(
                        div()
                            .mt(px(4.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .px(px(18.0))
                                    .py(px(8.0))
                                    .rounded_full()
                                    .bg(if preview_dark {
                                        rgb(0xffffff)
                                    } else {
                                        rgb(0x0f172a)
                                    })
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if preview_dark {
                                        rgb(0x0f172a)
                                    } else {
                                        rgb(0xffffff)
                                    })
                                    .child("▶  开始收听"),
                            )
                            .when(is_workshop, |this| {
                                this.child(
                                    div()
                                        .px(px(14.0))
                                        .py(px(8.0))
                                        .rounded_full()
                                        .bg(card_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .text_size(px(11.5))
                                        .text_color(ink)
                                        .child("⇄  随机播放"),
                                )
                            }),
                    ),
            )
            .child(Self::render_mini_vinyl_canvas(is_workshop));

        // Middle content differs cleanly between Adjust/Studio (`电台与播客` + `最近听过`) vs Workshop (`48 / 2 / 2` stats)
        let mid_section = if is_workshop {
            let ws_stat = |val: &'static str, lbl: &'static str, slot: ThemeIconSlot| {
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(14.0))
                    .rounded(px(12.0))
                    .bg(card_bg)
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
                            .child(ThemeIcon::new(slot).size(px(15.0)).color(rgb(0x3b82f6)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(val),
                                    )
                                    .child(div().text_size(px(10.0)).text_color(muted).child(lbl)),
                            ),
                    )
                    .child(div().text_size(px(10.0)).text_color(muted).child("↗"))
            };
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(ws_stat(
                    "48",
                    "首歌曲 · 共 3.3 小时",
                    ThemeIconSlot::NavigationSongs,
                ))
                .child(ws_stat("2", "张专辑", ThemeIconSlot::NavigationAlbums))
                .child(ws_stat("2", "位艺术家", ThemeIconSlot::NavigationArtists))
        } else {
            let quick_pill = |label: &'static str, icon_txt: &'static str| {
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .rounded(px(12.0))
                    .bg(card_bg)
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
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(0x3b82f6))
                                    .child(icon_txt),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(label),
                            ),
                    )
                    .child(div().text_size(px(10.0)).text_color(muted).child("↗"))
            };
            let recent_titles = [
                "夜空中的旋律",
                "初夏的风",
                "Twilight Echo",
                "遥远的星光",
                "夜空中的旋律",
                "初夏的风",
            ];
            let mut mini_recent = div().grid().grid_cols(3).gap(px(10.0)).w_full();
            for title in recent_titles {
                mini_recent = mini_recent.child(
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .bg(rgba(0xffffff04))
                        .flex()
                        .flex_row()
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
                                        .size(px(26.0))
                                        .rounded(px(6.0))
                                        .bg(rgba(0xffffff0a))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(10.0))
                                        .text_color(muted)
                                        .child("🎧"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .w(px(140.0))
                                                .h(px(4.0))
                                                .rounded_full()
                                                .bg(rgba(0xffffff12)),
                                        ),
                                ),
                        )
                        .child(div().text_size(px(9.0)).text_color(muted).child("▶")),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(12.0))
                        .child(quick_pill("电台与播客", "◎"))
                        .child(quick_pill("接入更多音源", "⊕")),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child("最近听过"),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .child("全部记录 →"),
                                ),
                        )
                        .child(mini_recent),
                )
        };

        // Miniature floating PlayerBar at bottom of preview
        let mini_player = div()
            .w(px(740.0))
            .mx_auto()
            .h(px(54.0))
            .px(px(14.0))
            .rounded(px(14.0))
            .bg(if preview_dark {
                rgba(0x161922f2)
            } else {
                rgba(0xfffffff2)
            })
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
                            .size(px(34.0))
                            .rounded(px(8.0))
                            .bg(rgba(0xffffff0f))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child("♪"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("夜空中的旋律"),
                            )
                            .child(div().text_size(px(9.5)).text_color(muted).child("示例歌手")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(5.0))
                    .w(px(300.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(16.0))
                            .child(div().text_size(px(10.0)).text_color(muted).child("|◀"))
                            .child(
                                div()
                                    .size(px(26.0))
                                    .rounded_full()
                                    .bg(rgba(0xffffff18))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(10.0))
                                    .text_color(ink)
                                    .child("▶"),
                            )
                            .child(div().text_size(px(10.0)).text_color(muted).child("▶|")),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(9.0))
                            .text_color(muted)
                            .child("1:02")
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(2.5))
                                    .rounded_full()
                                    .bg(rgba(0xffffff1c))
                                    .child(
                                        div()
                                            .w(gpui::relative(0.35))
                                            .h_full()
                                            .rounded_full()
                                            .bg(ink),
                                    ),
                            )
                            .child("3:00"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child("→")
                    .child("♪")
                    .child("≡")
                    .child("❐")
                    .child("词")
                    .child("⋮"),
            );

        div()
            .w(px(880.0))
            .rounded(px(12.0))
            .bg(stage_bg)
            .border_1()
            .border_color(border_c)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(mini_titlebar)
            .child(
                div()
                    .px(px(62.0))
                    .pt(px(22.0))
                    .pb(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("夜深了"),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child("⊞  添加本地音乐"),
                            ),
                    )
                    .child(hero_card)
                    .child(mid_section)
                    .child(div().mt(px(4.0)).child(mini_player)),
            )
    }

    fn render_floating_inspector(&self, pal: &WorkspacePalette) -> Option<gpui::Div> {
        let model = &self.model;
        let dark = pal.is_dark;
        let glass_bg = if dark {
            rgba(0x1b1f29ee)
        } else {
            rgba(0xfffffff2)
        };
        let border_c = if dark {
            rgba(0xffffff1a)
        } else {
            rgba(0x0f172a1a)
        };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };

        match model.active_tab {
            AppearanceWorkspaceTab::Adjust => None,
            AppearanceWorkspaceTab::Studio => {
                let on_ws = self.actions.on_select_tab.clone();
                let on_cov = self.actions.on_toggle_cover_accent.clone();
                let cov_next = !model.cover_accent_enabled;
                Some(
                    div()
                        .px(px(16.0))
                        .py(px(10.0))
                        .rounded(px(14.0))
                        .bg(glass_bg)
                        .border_1()
                        .border_color(border_c)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(div().text_size(px(12.0)).text_color(ink).child("自选色"))
                        .child(
                            div()
                                .size(px(30.0))
                                .p(px(3.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(rgba(0xffffff99))
                                .child(div().size_full().rounded(px(5.0)).bg(rgb(0x2563eb))),
                        )
                        .child(div().text_size(px(12.0)).text_color(muted).child("来源"))
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-src-mode",
                                    self.id
                                ))))
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .bg(rgba(0xffffff0a))
                                .border_1()
                                .border_color(border_c)
                                .text_size(px(12.0))
                                .text_color(ink)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_cov {
                                        cb(cov_next, w, a);
                                    }
                                })
                                .child(if model.cover_accent_enabled {
                                    "跟随封面  ⌄"
                                } else {
                                    "固定颜色  ⌄"
                                }),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-studio-more",
                                    self.id
                                ))))
                                .text_size(px(12.0))
                                .text_color(ink)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_ws {
                                        cb(AppearanceWorkspaceTab::Workshop, w, a);
                                    }
                                })
                                .child("更多  ⌄"),
                        ),
                )
            }
            AppearanceWorkspaceTab::Workshop => {
                let on_add_img = self.actions.on_workshop_add_layer.clone();
                let on_add_grad = self.actions.on_workshop_add_layer.clone();
                let on_close = self.actions.on_select_tab.clone();
                let surface_name = match model.workshop.active_surface {
                    WorkshopSurface::App => "整个窗口",
                    _ => model.workshop.active_surface.as_str(),
                };
                Some(
                    div()
                        .w(px(330.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        // Top accent strip
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(12.0))
                                .bg(glass_bg)
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(div().size(px(24.0)).rounded(px(6.0)).bg(rgb(0x2563eb)))
                                .child(
                                    div()
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(7.0))
                                        .bg(rgba(0xffffff0a))
                                        .border_1()
                                        .border_color(border_c)
                                        .text_size(px(11.5))
                                        .text_color(ink)
                                        .child("主强调色  ⌄"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .child("无独立材质参数"),
                                )
                                .child(
                                    div()
                                        .px(px(9.0))
                                        .py(px(4.0))
                                        .rounded(px(7.0))
                                        .bg(rgba(0xffffff10))
                                        .text_size(px(11.0))
                                        .text_color(ink)
                                        .child("更多"),
                                ),
                        )
                        // Floating `图层与蒙版` panel
                        .child(
                            div()
                                .p(px(16.0))
                                .rounded(px(14.0))
                                .bg(glass_bg)
                                .border_1()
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
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child("图层与蒙版"),
                                        )
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-ws-close",
                                                    self.id
                                                ))))
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(px(7.0))
                                                .bg(rgba(0xffffff0a))
                                                .border_1()
                                                .border_color(border_c)
                                                .text_size(px(11.0))
                                                .text_color(ink)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_close {
                                                        cb(AppearanceWorkspaceTab::Studio, w, a);
                                                    }
                                                })
                                                .child("关闭"),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .py(px(7.0))
                                                .rounded(px(8.0))
                                                .bg(rgba(0xffffff12))
                                                .border_1()
                                                .border_color(rgba(0xffffff55))
                                                .flex()
                                                .justify_center()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child("图层"),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .py(px(7.0))
                                                .rounded(px(8.0))
                                                .bg(rgba(0xffffff05))
                                                .border_1()
                                                .border_color(border_c)
                                                .flex()
                                                .justify_center()
                                                .text_size(px(11.5))
                                                .text_color(muted)
                                                .child("图片参数"),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .py(px(7.0))
                                                .rounded(px(8.0))
                                                .bg(rgba(0xffffff05))
                                                .border_1()
                                                .border_color(border_c)
                                                .flex()
                                                .justify_center()
                                                .text_size(px(11.5))
                                                .text_color(muted)
                                                .child("素材库"),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .child("页面区域"),
                                        )
                                        .child(
                                            div()
                                                .px(px(12.0))
                                                .py(px(8.0))
                                                .rounded(px(8.0))
                                                .bg(rgba(0x0d1017cc))
                                                .border_1()
                                                .border_color(border_c)
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .text_size(px(12.0))
                                                .text_color(ink)
                                                .child(surface_name)
                                                .child(div().text_color(muted).child("⌄")),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .line_height(px(17.0))
                                        .text_color(muted)
                                        .child(
                                            "图层从下到上排列。人物放在背景层，内容可独立滚动。",
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-add-img",
                                                    self.id
                                                ))))
                                                .px(px(12.0))
                                                .py(px(7.0))
                                                .rounded(px(8.0))
                                                .bg(rgba(0xffffff0a))
                                                .border_1()
                                                .border_color(border_c)
                                                .text_size(px(11.5))
                                                .text_color(ink)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_add_img {
                                                        cb(WorkshopLayerKind::Image, w, a);
                                                    }
                                                })
                                                .child("+ 图片"),
                                        )
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-add-grad",
                                                    self.id
                                                ))))
                                                .px(px(12.0))
                                                .py(px(7.0))
                                                .rounded(px(8.0))
                                                .bg(rgba(0xffffff0a))
                                                .border_1()
                                                .border_color(border_c)
                                                .text_size(px(11.5))
                                                .text_color(ink)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_add_grad {
                                                        cb(WorkshopLayerKind::Gradient, w, a);
                                                    }
                                                })
                                                .child("+ 渐变"),
                                        ),
                                ),
                        ),
                )
            }
        }
    }

    fn render_bottom_dock(&self, pal: &WorkspacePalette) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a12)
        };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_save = self.actions.on_save.clone();

        let dock_parts: [(&str, &str, AppearancePartId); 11] = [
            ("▢", "整窗", AppearancePartId::Overview),
            ("◻", "内框背景", AppearancePartId::InnerPanel),
            ("◱", "外框", AppearancePartId::OuterPanel),
            ("⋮", "控件", AppearancePartId::Controls),
            ("≡", "侧边栏", AppearancePartId::Navigation),
            ("▭", "标题栏", AppearancePartId::Background),
            ("▷", "播放栏", AppearancePartId::PlayerBar),
            ("♪", "播放页", AppearancePartId::PlayerPage),
            ("❐", "卡片", AppearancePartId::Card),
            ("Aa", "文字", AppearancePartId::GlobalFont),
            ("◐", "配色", AppearancePartId::AppearanceTheme),
        ];

        let active_part = if model.active_tab == AppearanceWorkspaceTab::Adjust {
            model.active_part
        } else {
            AppearancePartId::AppearanceTheme
        };

        let mut parts_row = div().flex().flex_row().items_center().gap(px(4.0));
        for (icon, lbl, pid) in dock_parts {
            let selected = active_part == pid;
            let on_sel = self.actions.on_select_part.clone();
            let on_tab = self.actions.on_select_tab.clone();
            parts_row = parts_row.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-dock-{lbl}",
                        self.id
                    ))))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(if selected {
                        rgba(0xffffff14)
                    } else {
                        rgba(0x00000000)
                    })
                    .border_1()
                    .border_color(if selected {
                        rgba(0xffffff22)
                    } else {
                        rgba(0x00000000)
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(11.5))
                    .font_weight(if selected {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if selected { ink } else { muted })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(pid, w, a);
                        }
                        if pid == AppearancePartId::AppearanceTheme {
                            if let Some(tcb) = &on_tab {
                                tcb(AppearanceWorkspaceTab::Studio, w, a);
                            }
                        }
                    })
                    .child(div().text_size(px(11.0)).child(icon))
                    .child(lbl),
            );
        }

        let right_actions = match model.active_tab {
            AppearanceWorkspaceTab::Adjust => div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child("当前外观已保存"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child("放弃调整"),
                )
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{}-save-adj",
                            self.id
                        ))))
                        .px(px(14.0))
                        .py(px(7.0))
                        .rounded(px(9.0))
                        .bg(rgba(0xffffff1a))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                            if let Some(cb) = &on_save {
                                cb(w, a);
                            }
                        })
                        .child("应用外观"),
                ),
            AppearanceWorkspaceTab::Studio => div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child("正在预览"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child("放弃主题修改"),
                )
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{}-save-studio",
                            self.id
                        ))))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                            if let Some(cb) = &on_save {
                                cb(w, a);
                            }
                        })
                        .child("应用主题"),
                ),
            AppearanceWorkspaceTab::Workshop => div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .child(div().text_size(px(11.5)).text_color(muted).child("已保存"))
                .child(div().text_size(px(11.5)).text_color(ink).child("保存项目"))
                .child(div().text_size(px(11.5)).text_color(ink).child("整窗试用"))
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{}-save-ws",
                            self.id
                        ))))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                            if let Some(cb) = &on_save {
                                cb(w, a);
                            }
                        })
                        .child("应用主题"),
                ),
        };

        div()
            .w_full()
            .h(px(58.0))
            .px(px(28.0))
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
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-undo",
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
                                "{}-redo",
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
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(if model.active_tab == AppearanceWorkspaceTab::Adjust {
                                "⛶  全窗口预览"
                            } else {
                                "恢复本分类"
                            }),
                    ),
            )
            .child(parts_row)
            .child(right_actions)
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
        let top_header = self.render_top_header(&pal);
        let mini_stage = self.render_mini_window_stage(&pal);
        let floating = self.render_floating_inspector(&pal);
        let bottom_dock = self.render_bottom_dock(&pal);

        let mut root = div()
            .id(self.id)
            .flex()
            .flex_col()
            .justify_between()
            .size_full()
            .bg(if pal.is_dark {
                hsla_from_rgb_u8(16, 18, 22, 1.0)
            } else {
                pal.bg
            });
        *root.style() = self.style;
        root.child(top_header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(36.0))
                    .child(mini_stage)
                    .when_some(floating, |this, pop| {
                        this.child(div().absolute().top(px(6.0)).right(px(36.0)).child(pop))
                    }),
            )
            .child(bottom_dock)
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
