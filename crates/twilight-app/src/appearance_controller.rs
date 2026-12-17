use super::*;
#[path = "appearance_controller/custom_snapshot.rs"]
mod custom_snapshot;
#[path = "appearance_controller/export_file.rs"]
mod export_file;
#[path = "appearance_controller/native_preview.rs"]
mod native_preview;
#[path = "appearance_controller/persistence.rs"]
mod persistence;
#[path = "appearance_controller/preview_theme.rs"]
mod preview_theme;
#[path = "appearance_controller/session.rs"]
mod session;
#[path = "appearance_controller/source_session.rs"]
mod source_session;
#[path = "appearance_controller/theme_import.rs"]
mod theme_import;
#[path = "appearance_controller/workshop_session.rs"]
mod workshop_session;
#[path = "appearance_controller/workshop_store.rs"]
mod workshop_store;
#[path = "appearance_controller/workshop_context.rs"]
mod workshop_context;
#[path = "appearance_controller/workshop_parameters.rs"]
mod workshop_parameters;
#[path = "appearance_controller/workshop_base.rs"]
mod workshop_base;
#[path = "appearance_controller/workshop_install.rs"]
mod workshop_install;
use chrono::Timelike as _;
pub(crate) use session::AppearanceContinuation;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use twilight_core::twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
use twilight_gpu_fx::wallpaper_backdrop::WallpaperImageBitmap;
use twilight_theme::{
    AppBackgroundImagePalette, AppBackgroundKind, AppBackgroundPage, AppFontRendering,
    AppearanceControlLayers, AppearanceDraft, AppearanceLayerScope, AppearanceLayerTone,
    AppearanceLayersSettings, CardAppearanceSettings, ComponentMaterialMode, ContrastGuardMode,
    DEFAULT_THEME_TONE_SCHEDULE, LiquidGlassSettings, SurfaceMaterial, ThemeAssetReference,
    ThemeAssetType, ThemeIconSlot, ThemeLibraryDocument, ThemeModes, ThemeProfileHistoryEntry,
    ThemeProfileOverrides, ThemeProfileSource, ThemeProfileV2, ThemeSelection, ThemeShellGridArea,
    ThemeShellNavigationMode, ThemeShellTrackId, ThemeToneSchedule, ThemeToneScheduling,
    ThemeWindowDefaults, ThemeWindowInheritance, WorkshopAsset, WorkshopLayer, WorkshopLayerKind,
    WorkshopProject, WorkshopSurface, compile_workshop_theme, default_appearance_layers,
    ensure_theme_text_contrast, evaluate_contrast_guard, extract_image_palette_from_rgba,
    get_built_in_theme_preset, limit_theme_profile_history, normalize_app_accent_color,
    normalize_app_font_family, parse_tep_theme_package, parse_teworkshop_bytes,
    parse_theme_archive_bytes, recommend_transparent_appearance, resolve_background_appearance,
    resolve_scheduled_theme_tone, resolve_theme_profile_tokens, write_theme_archive_bytes,
    write_workshop_tep_archive,
};
use twilight_ui::theme_cx::{UiDensityMode, WindowTransparencyFx, WorkshopRuntimeState};
use twilight_ui::workspaces::appearance_workspace::model::default_shell_layout;
use twilight_ui::workspaces::appearance_workspace::{
    PluginThemeSummary, ThemeProfileHistorySummary, ThemeProfileSummary, ThemeStudioDomain,
    WorkshopMode, WorkshopPreviewState, WorkshopProjectSummaryItem, WorkshopTool, builtin_preset_source_key,
    resolve_builtin_preset_from_key,
};
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;
use twilight_ui::workspaces::{
    BackgroundCustomizerActions, BackgroundCustomizerModel, ThemePreviewSurface,
    ThemeWorkshopPageState,
};

const MAX_UNDO_HISTORY: usize = 50;
const MAX_THEME_LIBRARY_BYTES: usize = 16 * 1024 * 1024;
const MAX_WORKSHOP_PROJECT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum ThemeImportPayload {
    UserArchive {
        profile: ThemeProfileV2,
        assets: Vec<(String, Vec<u8>)>,
    },
    TepPackage {
        project: WorkshopProject,
        plugin_id: String,
        theme_id: String,
        name: String,
    },
    WorkshopJson {
        project: WorkshopProject,
    },
}

#[derive(Debug, Clone)]
pub enum Event {
    ResolveLeave(bool),
    SelectPreviewSurface(ThemePreviewSurface),
    SelectSource(String),
    ResolveSourceSwitch(bool),
    FixContrast(String),
    SelectLayerScope(AppearanceLayerScope),
    UpdateMaterialMode(AppearanceLayerScope, ComponentMaterialMode),
    UpdateLiquidGlass(LiquidGlassSettings),
    SearchTokens(String),
    WorkshopMode(WorkshopMode),
    WorkshopTemplate(String),
    WorkshopSelectSurface(WorkshopSurface),
    WorkshopPreviewState(WorkshopPreviewState),
    WorkshopPreviewZoom(f32),
    WorkshopAddLayer(WorkshopLayerKind),
    WorkshopMoveLayer(isize),
    WorkshopToggleLayer(String),
    WorkshopGridBrush(ThemeShellGridArea),
    WorkshopPaintCell(usize, usize),
    WorkshopNavMode(ThemeShellNavigationMode),
    WorkshopTrack(bool, usize, ThemeShellTrackId),
    WorkshopRepair(twilight_theme::WorkshopDiagnostic),
    WorkshopLocateCss(String,twilight_theme::WorkshopDiagnostic),
    WorkshopImport,
    WorkshopImported(Result<WorkshopProject, String>),
    WorkshopExportTep,
    ExportFinished(Result<Option<PathBuf>, String>),
    ToggleDropdown(Option<String>),
    ToggleFullPreview(bool),
    TogglePreviewNavigation(bool),
    SelectPlayerTarget(String),
    ResetCategory,
    ImportTheme,
    ThemeImported(Result<ThemeImportPayload, String>),
    ExportTetheme,
    CreateProfile(String),
    DuplicateProfile,
    DeleteProfile(String),
    RenameProfile(String, String),
    RestoreHistory(usize),
    SetSurfaceMaterial(SurfaceMaterial),
    UpdateCardAppearance(CardAppearanceSettings),
    UpdateLayerScope(
        AppearanceLayerScope,
        AppearanceLayerTone,
        AppearanceControlLayers,
    ),
    PickLayerSkin(AppearanceLayerScope, AppearanceLayerTone),
    LayerSkinPicked(
        AppearanceLayerScope,
        AppearanceLayerTone,
        Result<String, String>,
    ),
    OpenBackgroundCustomizer(Option<AppBackgroundPage>),
    BgSelectPage(Option<AppBackgroundPage>),
    BgUpdate(BackgroundCustomizerModel),
    BgPickImage,
    BgImagePicked(
        Option<AppBackgroundPage>,
        Result<
            (
                String,
                Option<AppBackgroundImagePalette>,
                Option<twilight_theme::TransparentAppearanceRecipe>,
            ),
            String,
        >,
    ),
    BgApplyRecipe(Option<AppBackgroundPage>),
    BgReset,
    BgClose,
    SetFontSettings(String, AppFontRendering, String),
    SetNowPlayingFx(String, f64, bool),
    SetContrastGuardMode(ContrastGuardMode),
    SetToken(ThemeTone, String, String),
    ResetToken(ThemeTone, String),
    UpdateStudioModes(ThemeModes),
    UpdateToneSchedule(ThemeToneSchedule),
    UpdateWindowInheritance(ThemeWindowInheritance),
    UpdateWindowDefaults(ThemeWindowDefaults),
    SearchIcons(String),
    PickIconAsset(ThemeIconSlot),
    IconAssetPicked(ThemeIconSlot, Result<ThemeAssetReference, String>),
    ClearIconAsset(ThemeIconSlot),
    ImportWoff2Font(String),
    Woff2FontImported(String, Result<(String, PathBuf), String>),
    WorkshopSelectSimpleGroup(String),
    WorkshopUpdateMeta(String, String, String, String),
    WorkshopMetaField(String, String),
    WorkshopSelectLayer(Option<String>),
    WorkshopUpdateLayer(ThemeTone, WorkshopSurface, WorkshopLayer),
    WorkshopDeleteLayer(ThemeTone, WorkshopSurface, String),
    WorkshopSetLayoutPreset(String),
    WorkshopSetCss(String),
    WorkshopSetValue(ThemeTone, String, String),
    WorkshopParameterContinuous,
    WorkshopParameterGesture(String),
    WorkshopPickAsset(ThemeAssetType),
    WorkshopAssetPicked(Result<WorkshopAsset, String>),
    WorkshopContextColor(String),
    WorkshopPickImage(ThemeTone, String),
    WorkshopBoundAssetPicked(String, ThemeTone, String, Result<WorkshopAsset, String>),
    WorkshopColorPicked(String, ThemeTone, String, String, Result<Option<String>, String>),
    WorkshopRemoveAsset(String),
    WorkshopToggleLivePreview(bool),
    WorkshopTool(Option<WorkshopTool>),
    WorkshopWidth(u16),
    WorkshopCanvasEditing(bool),
    WorkshopReplaceProject(Box<WorkshopProject>),
    WorkshopCopyProject(Box<WorkshopProject>, ThemeTone),
    WorkshopSaveDraft(u64),
    WorkshopSaveNow,
    WorkshopDuplicate,
    WorkshopDelete,
    WorkshopConfirmDelete(bool),
    WorkshopRestoreApplied,
    WorkshopUpdateBase,
    WorkshopBaseLoaded(String, u64, Result<Box<twilight_theme::WorkshopBase>, String>),
    WorkshopAdoptBase,
    WorkshopCancelBase,
    WorkshopApply,
    WorkshopPackageInstalled(Result<(), String>),
    WorkshopPackageRemoved(String, Result<(), String>),
    WorkshopUninstall,
    WorkshopExportProject,
    SetInnerRadius(f64),
    SettingsCommand(AppearanceSettingsCommand),
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct AppearanceSnapshot {
    selected_preset_id: String,
    tone: ThemeTone,
    draft: Box<AppearanceDraft>,
    layers: Box<AppearanceLayersSettings>,
    card_appearance: Box<CardAppearanceSettings>,
    surface_material: SurfaceMaterial,
    cover_accent_enabled: bool,
    contrast_guard_mode: ContrastGuardMode,
    font_family: String,
    font_rendering: AppFontRendering,
    ui_density: String,
    now_playing_background: String,
    now_playing_fluid_speed: f64,
    now_playing_audio_reactive: bool,
    selected_profile: Option<Box<ThemeProfileV2>>,
    studio_modes: Box<ThemeModes>,
    studio_tone_schedule: ThemeToneSchedule,
    studio_light_overrides: Vec<(String, String)>,
    studio_dark_overrides: Vec<(String, String)>,
    studio_window_inheritance: ThemeWindowInheritance,
    studio_window_defaults: Box<ThemeWindowDefaults>,
    studio_icon_bindings: Vec<(ThemeIconSlot, String)>,
    workshop_project: Box<WorkshopProject>,
    workshop_live_preview: bool,
}

#[derive(Default)]
pub(crate) struct DomainState {
    pub(crate) library: ThemeLibraryDocument,
    pub(crate) workshop_projects: Vec<WorkshopProject>,
    pub(crate) applied_workshop: Option<WorkshopProject>,
    installing_workshop: Option<Box<WorkshopProject>>,
    prepared_workshop: Option<Box<WorkshopProject>>,
    removing_workshop: Option<String>,
    undo_stack: Vec<AppearanceSnapshot>,
    redo_stack: Vec<AppearanceSnapshot>,
    wallpaper_cache: HashMap<String, WallpaperImageBitmap>,
    last_timed_tone_check: Option<std::time::Instant>,
    session_active: bool,
    baseline: Option<AppearanceSnapshot>,
    pending_leave: Option<AppearanceContinuation>,
    preview_cache: Option<Box<(AppearanceSnapshot, ActiveThemeState)>>,
    pending_source_command: Option<Box<Event>>,
    source_command_approved: bool,
    pub(super) workshop_save_generation: u64,
    parameter_history: workshop_parameters::ParameterHistory,
    base_update: workshop_base::BaseUpdate,
}

impl DomainState {
    fn draft_differs(&self, model: &AppearanceWorkspaceModel) -> bool {
        let Some(saved) = &self.baseline else {
            return !self.undo_stack.is_empty();
        };
        let mut current = Self::capture_snapshot(model);
        current.tone = saved.tone;
        current.workshop_live_preview=saved.workshop_live_preview;
        current != *saved
    }
    fn capture_snapshot(m: &AppearanceWorkspaceModel) -> AppearanceSnapshot {
        AppearanceSnapshot {
            selected_preset_id: m.selected_preset_id.clone(),
            tone: m.tone,
            draft: Box::new(m.draft.clone()),
            layers: Box::new(m.layers.clone()),
            card_appearance: Box::new(m.card_appearance.clone()),
            surface_material: m.surface_material,
            cover_accent_enabled: m.cover_accent_enabled,
            contrast_guard_mode: m.contrast_guard_mode,
            font_family: m.font_family.clone(),
            font_rendering: m.font_rendering,
            ui_density: m.ui_density.clone(),
            now_playing_background: m.now_playing_background.clone(),
            now_playing_fluid_speed: m.now_playing_fluid_speed,
            now_playing_audio_reactive: m.now_playing_audio_reactive,
            selected_profile: m.selected_profile.clone().map(Box::new),
            studio_modes: Box::new(m.studio_modes.clone()),
            studio_tone_schedule: m.studio_tone_schedule,
            studio_light_overrides: m
                .studio_light_overrides
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            studio_dark_overrides: m
                .studio_dark_overrides
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            studio_window_inheritance: m.studio_window_inheritance,
            studio_window_defaults: Box::new(m.studio_window_defaults.clone()),
            studio_icon_bindings: m
                .studio_icon_bindings
                .iter()
                .map(|(k, v)| (*k, v.clone()))
                .collect(),
            workshop_project: Box::new(m.workshop.project.clone()),
            workshop_live_preview: m.workshop_live_preview,
        }
    }

    fn apply_snapshot(s: &AppearanceSnapshot, m: &mut AppearanceWorkspaceModel) {
        m.selected_preset_id = s.selected_preset_id.clone();
        m.draft = (*s.draft).clone();
        m.layers = (*s.layers).clone();
        m.card_appearance = (*s.card_appearance).clone();
        m.surface_material = s.surface_material;
        m.cover_accent_enabled = s.cover_accent_enabled;
        m.contrast_guard_mode = s.contrast_guard_mode;
        m.font_family = s.font_family.clone();
        m.font_rendering = s.font_rendering;
        m.ui_density = s.ui_density.clone();
        m.now_playing_background = s.now_playing_background.clone();
        m.now_playing_fluid_speed = s.now_playing_fluid_speed;
        m.now_playing_audio_reactive = s.now_playing_audio_reactive;
        m.selected_profile = s.selected_profile.as_deref().cloned();
        m.studio_modes = (*s.studio_modes).clone();
        m.studio_tone_schedule = s.studio_tone_schedule;
        m.studio_light_overrides.clear();
        for (k, v) in &s.studio_light_overrides {
            m.studio_light_overrides.insert(k.clone(), v.clone());
        }
        m.studio_dark_overrides.clear();
        for (k, v) in &s.studio_dark_overrides {
            m.studio_dark_overrides.insert(k.clone(), v.clone());
        }
        m.studio_window_inheritance = s.studio_window_inheritance;
        m.studio_window_defaults = (*s.studio_window_defaults).clone();
        m.studio_icon_bindings.clear();
        for (k, v) in &s.studio_icon_bindings {
            m.studio_icon_bindings.insert(*k, v.clone());
        }
        m.workshop.project = (*s.workshop_project).clone();
        m.workshop.recompute_diagnostics();
        // Trial is a temporary window overlay, never restored from undo or recovery.
    }

    fn push_undo(&mut self, current: &AppearanceWorkspaceModel) {
        if !self.parameter_history.checkpoint(){return;}
        let snap = Self::capture_snapshot(current);
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(snap);
        self.redo_stack.clear();
    }
}

pub(crate) fn load_theme_library(data_dir: &Path) -> ThemeLibraryDocument {
    let path = data_dir.join("theme-library.json");
    match load_json_file_with_backup::<ThemeLibraryDocument, _>(
        &path,
        JsonFileOptions {
            label: "theme-library.json",
            max_bytes: MAX_THEME_LIBRARY_BYTES,
        },
        |doc| doc.schema_version >= 1,
    ) {
        Ok(JsonFileLoadResult::Loaded(doc))
        | Ok(JsonFileLoadResult::Recovered { value: doc, .. }) => doc,
        _ => ThemeLibraryDocument::default(),
    }
}

fn save_theme_library(data_dir: &Path, doc: &ThemeLibraryDocument) -> anyhow::Result<()> {
    twilight_core::settings_backup::save_theme_document(data_dir, doc)?;
    Ok(())
}

pub(crate) fn load_workshop_projects(
    data_dir: &Path,
) -> (Vec<WorkshopProject>, Option<WorkshopProject>) {
    let projects_dir = data_dir.join("theme-workshop").join("projects");
    let active_id = std::fs::read(data_dir.join("theme-workshop").join("active-project.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|v| v["id"].as_str().map(str::to_owned));
    let mut list = Vec::new();
    let mut applied = None;
    if let Ok(entries) = std::fs::read_dir(&projects_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if fname.ends_with(".applied.json") {
                if let Ok(bytes) = std::fs::read(&p)
                    && let Ok(proj) = serde_json::from_slice::<WorkshopProject>(&bytes)
                {
                    if active_id.as_ref().is_none_or(|id| id == &proj.id) {
                        applied = Some(proj);
                    }
                }
            } else if fname.ends_with(".json") {
                if let Ok(bytes) = std::fs::read(&p)
                    && let Ok(proj) = serde_json::from_slice::<WorkshopProject>(&bytes)
                {
                    list.push(proj);
                }
            }
        }
    }
    list.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    (list, applied)
}

pub(super) fn save_workshop_project(
    data_dir: &Path,
    project: &WorkshopProject,
) -> anyhow::Result<()> {
    let dir = data_dir.join("theme-workshop").join("projects");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.json", sanitize_id(&project.id)));
    write_json_value_atomic(
        &path,
        project,
        JsonFileOptions {
            label: "workshop-project",
            max_bytes: MAX_WORKSHOP_PROJECT_BYTES,
        },
        |_| true,
    )?;
    Ok(())
}

pub(super) fn save_applied_workshop_snapshot(
    data_dir: &Path,
    project: &WorkshopProject,
) -> anyhow::Result<()> {
    let dir = data_dir.join("theme-workshop").join("projects");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.applied.json", sanitize_id(&project.id)));
    write_json_value_atomic(
        &path,
        project,
        JsonFileOptions {
            label: "workshop-applied",
            max_bytes: MAX_WORKSHOP_PROJECT_BYTES,
        },
        |_| true,
    )?;
    write_json_value_atomic(
        &data_dir.join("theme-workshop").join("active-project.json"),
        &serde_json::json!({"id":project.id}),
        JsonFileOptions {
            label: "workshop-active-project",
            max_bytes: 4096,
        },
        |_| true,
    )?;
    Ok(())
}

fn remove_applied_workshop_snapshot(data_dir: &Path, id: &str) -> anyhow::Result<()> {
    let folder = data_dir.join("theme-workshop");
    let path = folder.join("projects").join(format!("{}.applied.json", sanitize_id(id)));
    let mut remove = vec![path.clone(), twilight_core::twilight_media::atomic_json::backup_path_for(&path)];
    let active = folder.join("active-project.json");
    if std::fs::read(&active).ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|value| value["id"].as_str() == Some(id)) {
        remove.push(twilight_core::twilight_media::atomic_json::backup_path_for(&active));
        remove.push(active);
    }
    for path in remove {
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound { return Err(error.into()); }
    }
    Ok(())
}

pub(crate) fn build_workshop_runtime_state(
    project: &WorkshopProject,
    is_preview: bool,
) -> Option<WorkshopRuntimeState> {
    WorkshopRuntimeState::from_project(project,is_preview)
}

pub(crate) fn load_selected_workshop(data: &Path, active: &ThemeSelection) -> Option<WorkshopRuntimeState> {
    let snapshot = workshop_install::selected_snapshot(data, active)?;
    workshop_install::selected_runtime(Some(&snapshot), active)
}

fn sanitize_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '_') {
        "default".into()
    } else {
        cleaned
    }
}

fn is_safe_relative_asset_path(rel: &str) -> bool {
    if rel.is_empty()
        || rel.contains('\0')
        || rel.contains(':')
        || rel.contains('\\')
        || rel.starts_with('/')
        || Path::new(rel).is_absolute()
    {
        return false;
    }
    rel.split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// Validates an asset relative path and strips a single legacy `"assets/"` prefix if present.
fn normalize_safe_asset_rel_path(raw: &str) -> Option<&str> {
    if !is_safe_relative_asset_path(raw) {
        return None;
    }
    let stripped = raw.strip_prefix("assets/").unwrap_or(raw);
    is_safe_relative_asset_path(stripped).then_some(stripped)
}

fn encode_base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 0x3f] as char);
        out.push(TABLE[(n >> 12) & 0x3f] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) & 0x3f] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

fn mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn selection_to_source_key(sel: &ThemeSelection) -> String {
    match sel {
        ThemeSelection::Builtin { id } => builtin_preset_source_key(id.as_str()),
        ThemeSelection::User { id } => format!("profile:{id}"),
        ThemeSelection::Plugin {
            plugin_id,
            theme_id,
        } => format!("plugin:{plugin_id}:{theme_id}"),
    }
}

fn try_parse_selection_from_key(key: &str) -> Option<ThemeSelection> {
    if key.starts_with("workshop:") {
        return None;
    }
    if let Some(pid) = key.strip_prefix("profile:") {
        Some(ThemeSelection::User { id: pid.into() })
    } else if let Some(plug) = key.strip_prefix("plugin:") {
        let (plugin_id, theme_id) = plug.split_once(':')?;
        Some(ThemeSelection::Plugin {
            plugin_id: plugin_id.into(),
            theme_id: theme_id.into(),
        })
    } else if let Some(prof) = resolve_builtin_preset_from_key(key)
        && let Some(id) = BuiltInThemePresetId::from_str_id(&prof.id)
    {
        Some(ThemeSelection::Builtin { id })
    } else {
        None
    }
}

fn parse_selection_from_key(key: &str) -> ThemeSelection {
    try_parse_selection_from_key(key).unwrap_or_default()
}

fn sync_background_customizer_from_draft(m: &mut AppearanceWorkspaceModel) {
    let page = m.background_customizer.target_page;
    let tone = if m.tone == ThemeTone::Dark {
        AppearanceLayerTone::Dark
    } else {
        AppearanceLayerTone::Light
    };
    let resolved = resolve_background_appearance(&m.draft.app_background, page, tone);
    let pair = match page {
        Some(pg) => m
            .draft
            .app_background
            .pages
            .get(&pg)
            .map(|p| (&p.base, p.inherit)),
        None => Some((&m.draft.app_background.global, false)),
    };
    if let Some((base, inherit)) = pair {
        m.background_customizer.inherit_global = inherit;
        m.background_customizer.kind = base.kind;
        m.background_customizer.color_hex = if m.tone == ThemeTone::Dark {
            base.dark.clone()
        } else {
            base.light.clone()
        };
        m.background_customizer.image_path = base.image.clone();
        let eff = base
            .effects
            .as_ref()
            .map(|e| {
                if tone == AppearanceLayerTone::Dark {
                    e.dark
                } else {
                    e.light
                }
            })
            .unwrap_or_default();
        m.background_customizer.blur_px = eff.blur;
        m.background_customizer.dim_percent = eff.dim;
        m.background_customizer.brightness_percent = eff.brightness;
        m.background_customizer.scale = eff.scale;
        m.background_customizer.position_x_percent = eff.position_x;
        m.background_customizer.position_y_percent = eff.position_y;
        m.background_customizer.text_tone = eff.text_tone;
        m.background_customizer.average_color_hex =
            base.image_palette.as_ref().map(|p| p.average.clone());
        m.background_customizer.accent_color_hex =
            base.image_palette.as_ref().map(|p| p.accent.clone());
        if base.image_palette.is_none() {
            m.background_customizer.recommended_recipe = None;
        }
    } else {
        let _ = resolved;
    }
}

fn apply_customizer_to_draft(
    customizer: &BackgroundCustomizerModel,
    draft: &mut AppearanceDraft,
    tone: ThemeTone,
) {
    let layer_tone = if tone == ThemeTone::Dark {
        AppearanceLayerTone::Dark
    } else {
        AppearanceLayerTone::Light
    };
    let apply_pair = |pair: &mut twilight_theme::AppBackgroundColorPair| {
        pair.kind = customizer.kind;
        if tone == ThemeTone::Dark {
            pair.dark = customizer.color_hex.clone();
        } else {
            pair.light = customizer.color_hex.clone();
        }
        pair.image = customizer.image_path.clone();
        pair.customized = Some(true);
        let effs = pair.effects.get_or_insert_with(Default::default);
        let eff = match layer_tone {
            AppearanceLayerTone::Light => &mut effs.light,
            AppearanceLayerTone::Dark => &mut effs.dark,
        };
        eff.blur = customizer.blur_px.clamp(0.0, 30.0);
        eff.dim = customizer.dim_percent.clamp(0.0, 80.0);
        eff.brightness = customizer.brightness_percent.clamp(50.0, 120.0);
        eff.scale = customizer.scale.clamp(1.0, 3.0);
        eff.position_x = customizer.position_x_percent.clamp(0.0, 100.0);
        eff.position_y = customizer.position_y_percent.clamp(0.0, 100.0);
        eff.text_tone = customizer.text_tone;
    };

    match customizer.target_page {
        None => apply_pair(&mut draft.app_background.global),
        Some(pg) => {
            let entry = draft.app_background.pages.entry(pg).or_default();
            entry.inherit = customizer.inherit_global;
            apply_pair(&mut entry.base);
        }
    }
}

fn recompute_contrast_and_summaries(m: &mut AppearanceWorkspaceModel, domain: &DomainState) {
    let active_profile = m
        .selected_profile
        .as_ref()
        .or_else(|| resolve_builtin_preset_from_key(&m.selected_preset_id));
    let mut tokens = resolve_theme_profile_tokens(active_profile, m.tone);
    let overrides = if m.tone == ThemeTone::Dark {
        &m.studio_dark_overrides
    } else {
        &m.studio_light_overrides
    };
    for (k, v) in overrides {
        tokens.insert(k.clone(), v.clone());
    }
    m.contrast_diagnostics = evaluate_contrast_guard(m.contrast_guard_mode, &mut tokens);
    m.user_profiles = domain
        .library
        .profiles
        .iter()
        .map(|p| ThemeProfileSummary {
            id: p.id.clone(),
            name: p.name.clone(),
            description: p.description.clone(),
            base_theme_id: p.base_theme_id.clone(),
            history_count: domain
                .library
                .profile_history
                .get(&p.id)
                .map_or(0, Vec::len),
        })
        .collect();
    m.workshop_projects = domain
        .workshop_projects
        .iter()
        .map(|w| WorkshopProjectSummaryItem {
            id: w.id.clone(),
            name: w.name.clone(),
            author: w.author.clone(),
            version: w.version.clone(),
            enabled: domain
                .applied_workshop
                .as_ref()
                .is_some_and(|a| a.id == w.id),
        })
        .collect();
    m.profile_history = m
        .selected_profile
        .as_ref()
        .and_then(|p| domain.library.profile_history.get(&p.id))
        .map(|entries| {
            entries
                .iter()
                .enumerate()
                .map(|(idx, e)| ThemeProfileHistorySummary {
                    index: idx,
                    saved_at: e.saved_at.clone(),
                    name: e.profile.name.clone(),
                    override_count: e.profile.overrides.pure_white.len()
                        + e.profile.overrides.dark.len(),
                })
                .collect()
        })
        .unwrap_or_default();
}

fn load_profile_into_workspace(profile: Option<&ThemeProfileV2>, m: &mut AppearanceWorkspaceModel) {
    m.selected_profile = profile.cloned();
    m.studio_light_overrides.clear();
    m.studio_dark_overrides.clear();
    m.studio_icon_bindings.clear();
    if let Some(p) = profile {
        for (k, v) in &p.overrides.pure_white {
            m.studio_light_overrides.insert(k.clone(), v.clone());
        }
        for (k, v) in &p.overrides.dark {
            m.studio_dark_overrides.insert(k.clone(), v.clone());
        }
        m.studio_modes = p.modes.clone();
        m.studio_tone_schedule = p.tone_schedule.unwrap_or(DEFAULT_THEME_TONE_SCHEDULE);
        m.studio_window_defaults = p.window_defaults.clone().unwrap_or_default();
        if let Some(ref layers) = p.appearance_layers {
            m.layers = layers.clone();
        }
        if let Some(ref icons) = p.icon_bindings {
            for (slot, aid) in icons {
                m.studio_icon_bindings.insert(*slot, aid.clone());
            }
        }
        m.contrast_guard_mode = p
            .modes
            .appearance
            .as_ref()
            .and_then(|a| a.contrast_guard)
            .unwrap_or(ContrastGuardMode::Warn);
    } else {
        m.studio_modes = ThemeModes::default();
        m.studio_tone_schedule = DEFAULT_THEME_TONE_SCHEDULE;
        m.studio_window_defaults = ThemeWindowDefaults::default();
    }
}

fn build_editable_profile_from_model(
    m: &AppearanceWorkspaceModel,
    base_id: Option<&str>,
    name_override: Option<String>,
) -> ThemeProfileV2 {
    let now = chrono::Utc::now().to_rfc3339();
    let source = resolve_builtin_preset_from_key(&m.selected_preset_id)
        .and_then(|p| BuiltInThemePresetId::from_str_id(&p.id))
        .map(|preset_id| ThemeProfileSource {
            kind: "builtin-preset".into(),
            preset_id,
        });
    let mut pw = m
        .selected_profile
        .as_ref()
        .map(|p| p.overrides.pure_white.clone())
        .unwrap_or_default();
    let mut dk = m
        .selected_profile
        .as_ref()
        .map(|p| p.overrides.dark.clone())
        .unwrap_or_default();
    pw.clear();
    for (k, v) in &m.studio_light_overrides {
        pw.insert(k.clone(), v.clone());
    }
    dk.clear();
    for (k, v) in &m.studio_dark_overrides {
        dk.insert(k.clone(), v.clone());
    }
    let mut modes = m.studio_modes.clone();
    modes
        .appearance
        .get_or_insert_with(Default::default)
        .contrast_guard = Some(m.contrast_guard_mode);

    let mut icons = m
        .selected_profile
        .as_ref()
        .and_then(|p| p.icon_bindings.clone())
        .unwrap_or_default();
    icons.clear();
    for (slot, aid) in &m.studio_icon_bindings {
        icons.insert(*slot, aid.clone());
    }

    ThemeProfileV2 {
        schema_version: twilight_theme::THEME_PROFILE_SCHEMA_VERSION,
        id: base_id
            .map(str::to_string)
            .unwrap_or_else(|| format!("user-{}", uuid::Uuid::new_v4())),
        name: name_override.unwrap_or_else(|| {
            m.selected_profile
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "自定义主题".into())
        }),
        description: m
            .selected_profile
            .as_ref()
            .map(|p| p.description.clone())
            .unwrap_or_default(),
        base_theme_id: twilight_theme::TWILIGHT_DEFAULT_THEME_ID.into(),
        created_at: m
            .selected_profile
            .as_ref()
            .map(|p| p.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
        overrides: ThemeProfileOverrides {
            pure_white: pw,
            dark: dk,
        },
        modes,
        tone_schedule: Some(m.studio_tone_schedule),
        source: m
            .selected_profile
            .as_ref()
            .and_then(|p| p.source.clone())
            .or(source),
        appearance_layers: Some(m.layers.clone()),
        window_defaults: Some(m.studio_window_defaults.clone()),
        assets: m.selected_profile.as_ref().and_then(|p| {
            p.assets.as_ref().map(|list| {
                list.iter()
                    .map(|a| {
                        let mut cloned = a.clone();
                        if let Some(norm) = normalize_safe_asset_rel_path(&a.path) {
                            cloned.path = norm.to_string();
                        }
                        cloned
                    })
                    .collect()
            })
        }),
        asset_bindings: m
            .selected_profile
            .as_ref()
            .and_then(|p| p.asset_bindings.clone()),
        icon_bindings: (!icons.is_empty()).then_some(icons),
    }
}

pub(crate) fn compute_timed_tone_override(
    modes: &ThemeModes,
    schedule: Option<ThemeToneSchedule>,
    hour: u8,
    minute: u8,
) -> Option<ThemeTone> {
    if modes.appearance.as_ref().and_then(|a| a.tone_scheduling) == Some(ThemeToneScheduling::Timed)
    {
        Some(resolve_scheduled_theme_tone(hour, minute, schedule))
    } else {
        None
    }
}

pub(crate) fn current_timed_tone_override(
    modes: &ThemeModes,
    schedule: Option<ThemeToneSchedule>,
) -> Option<ThemeTone> {
    let now = chrono::Local::now();
    compute_timed_tone_override(modes, schedule, now.hour() as u8, now.minute() as u8)
}

fn is_valid_sfnt_font(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    matches!(
        &bytes[..4],
        [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"ttcf"
    )
}

/// Loads user-imported fonts (`.woff2`, `.ttf`, `.otf`) from `data_dir/theme-assets/fonts/`
/// and registers each valid face into GPUI's text system without panicking on unsupported formats.
pub(crate) fn register_user_theme_fonts(data_dir: &Path, cx: &App) -> (usize, Vec<String>) {
    let fonts_dir = data_dir.join("theme-assets").join("fonts");
    let mut registered = 0usize;
    let mut warnings = Vec::new();
    let Ok(entries) = std::fs::read_dir(&fonts_dir) else {
        return (0, warnings);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "woff2" | "ttf" | "otf") {
            continue;
        }
        match std::fs::read(&path) {
            Ok(bytes) => {
                if let Err(err) = cx
                    .text_system()
                    .add_fonts(vec![std::borrow::Cow::Owned(bytes)])
                {
                    warnings.push(format!("{}: {err}", path.display()));
                } else {
                    registered += 1;
                }
            }
            Err(err) => warnings.push(format!("{}: {err}", path.display())),
        }
    }
    (registered, warnings)
}

fn write_imported_archive_assets(
    data_dir: &Path,
    profile_id: &str,
    assets: &[(String, Vec<u8>)],
) -> Result<(), String> {
    let assets_dir = data_dir.join("theme-assets").join(sanitize_id(profile_id));
    let res: Result<(), String> = (|| {
        std::fs::create_dir_all(&assets_dir).map_err(|e| e.to_string())?;
        for (rel, bytes) in assets {
            if !is_safe_relative_asset_path(rel) {
                return Err(format!("非法主题资源路径: {rel}"));
            }
            let target = assets_dir.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_dir_all(&assets_dir);
    }
    res
}

fn copy_profile_assets_dir(
    data_dir: &Path,
    from_id: Option<&str>,
    to_id: &str,
    assets: Option<&[ThemeAssetReference]>,
) {
    let Some(assets) = assets else {
        return;
    };
    let dest_root = data_dir.join("theme-assets").join(sanitize_id(to_id));
    let staging_root = data_dir.join("theme-assets").join("_staging");
    let from_root = from_id.map(|id| data_dir.join("theme-assets").join(sanitize_id(id)));
    for asset in assets {
        let Some(canonical_rel) = normalize_safe_asset_rel_path(&asset.path) else {
            continue;
        };
        let dest = dest_root.join(canonical_rel);
        if dest.is_file() {
            continue;
        }
        let src = from_root
            .as_ref()
            .map(|r| r.join(canonical_rel))
            .filter(|p| p.is_file())
            .or_else(|| {
                let staged = staging_root.join(canonical_rel);
                staged.is_file().then_some(staged)
            })
            .or_else(|| {
                from_root
                    .as_ref()
                    .map(|r| r.join("assets").join(canonical_rel))
                    .filter(|p| p.is_file())
            })
            .or_else(|| {
                let legacy_staged = staging_root.join("assets").join(canonical_rel);
                legacy_staged.is_file().then_some(legacy_staged)
            });
        if let Some(src_path) = src {
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::copy(src_path, dest);
        }
    }
}

fn studio_edits_differ_from_base(m: &AppearanceWorkspaceModel, sel: &ThemeSelection) -> bool {
    let base_opt = match sel {
        ThemeSelection::Builtin { id } => get_built_in_theme_preset(id.as_str()),
        ThemeSelection::Plugin { .. } => m.selected_profile.as_ref(),
        ThemeSelection::User { .. } => return false,
    };
    let Some(base) = base_opt else {
        return !m.studio_light_overrides.is_empty()
            || !m.studio_dark_overrides.is_empty()
            || m.studio_modes != ThemeModes::default()
            || m.studio_tone_schedule != DEFAULT_THEME_TONE_SCHEDULE
            || m.studio_window_defaults != ThemeWindowDefaults::default()
            || !m.studio_icon_bindings.is_empty();
    };
    if m.studio_light_overrides != base.overrides.pure_white
        || m.studio_dark_overrides != base.overrides.dark
    {
        return true;
    }
    if m.studio_modes != base.modes {
        return true;
    }
    if m.studio_tone_schedule != base.tone_schedule.unwrap_or(DEFAULT_THEME_TONE_SCHEDULE) {
        return true;
    }
    if m.studio_window_defaults != base.window_defaults.clone().unwrap_or_default() {
        return true;
    }
    let base_icons = base.icon_bindings.clone().unwrap_or_default();
    if m.studio_icon_bindings != base_icons {
        return true;
    }
    false
}

fn promote_or_upsert_user_profile_for_save(
    m: &mut AppearanceWorkspaceModel,
    sel: &mut ThemeSelection,
    library: &mut ThemeLibraryDocument,
    data_dir: &Path,
) -> Option<ThemeProfileV2> {
    let prev_id = m.selected_profile.as_ref().map(|p| p.id.clone());
    let target_prof = match sel.clone() {
        ThemeSelection::User { id } => build_editable_profile_from_model(m, Some(&id), None),
        ThemeSelection::Builtin { id } => {
            if !studio_edits_differ_from_base(m, sel) {
                return None;
            }
            let base_name = get_built_in_theme_preset(id.as_str())
                .map(|p| p.name.as_str())
                .unwrap_or("预设主题");
            let forked =
                build_editable_profile_from_model(m, None, Some(format!("{base_name} (自定义)")));
            *sel = ThemeSelection::User {
                id: forked.id.clone(),
            };
            m.selected_preset_id = format!("profile:{}", forked.id);
            forked
        }
        ThemeSelection::Plugin { theme_id, .. } => {
            if !studio_edits_differ_from_base(m, sel) {
                return None;
            }
            let base_name = m
                .selected_profile
                .as_ref()
                .map(|p| p.name.as_str())
                .unwrap_or(theme_id.as_str());
            let forked =
                build_editable_profile_from_model(m, None, Some(format!("{base_name} (自定义)")));
            *sel = ThemeSelection::User {
                id: forked.id.clone(),
            };
            m.selected_preset_id = format!("profile:{}", forked.id);
            forked
        }
    };

    copy_profile_assets_dir(
        data_dir,
        prev_id.as_deref(),
        &target_prof.id,
        target_prof.assets.as_deref(),
    );

    if let Some(slot) = library.profiles.iter_mut().find(|p| p.id == target_prof.id) {
        *slot = target_prof.clone();
    } else {
        library.profiles.push(target_prof.clone());
    }
    let hist_list = library
        .profile_history
        .entry(target_prof.id.clone())
        .or_default();
    hist_list.insert(
        0,
        ThemeProfileHistoryEntry {
            saved_at: chrono::Utc::now().to_rfc3339(),
            profile: target_prof.clone(),
        },
    );
    let limited = limit_theme_profile_history(hist_list);
    *hist_list = limited;
    m.selected_profile = Some(target_prof.clone());
    Some(target_prof)
}

fn build_tetheme_export_bytes(
    m: &AppearanceWorkspaceModel,
    data_dir: Option<&Path>,
) -> Result<(ThemeProfileV2, Vec<u8>), String> {
    let source_id = m.selected_profile.as_ref().map(|p| p.id.as_str());
    let export_base_id = source_id.filter(|id| {
        twilight_theme::assets::is_valid_theme_id(id)
            && !twilight_theme::is_built_in_theme_preset_id(id)
    });
    let mut prof = build_editable_profile_from_model(m, export_base_id, None);
    let mut holder = twilight_theme::archive::ParsedThemeArchive {
        schema_version: 2,
        profile: prof.clone(),
        asset_bytes: Default::default(),
        archive_sha256: String::new(),
    };
    let mut resolved_assets = Vec::new();
    if let (Some(dir), Some(assets)) = (data_dir, &prof.assets) {
        let source_dir = source_id.map(|id| dir.join("theme-assets").join(sanitize_id(id)));
        let staging_dir = dir.join("theme-assets").join("_staging");
        for a in assets {
            let Some(canonical_rel) = normalize_safe_asset_rel_path(&a.path) else {
                continue;
            };
            let bytes_opt = source_dir
                .as_ref()
                .and_then(|base| std::fs::read(base.join(canonical_rel)).ok())
                .or_else(|| std::fs::read(staging_dir.join(canonical_rel)).ok())
                .or_else(|| {
                    source_dir.as_ref().and_then(|base| {
                        std::fs::read(base.join("assets").join(canonical_rel)).ok()
                    })
                })
                .or_else(|| std::fs::read(staging_dir.join("assets").join(canonical_rel)).ok());
            if let Some(bytes) = bytes_opt {
                let mut normalized_asset = a.clone();
                normalized_asset.path = canonical_rel.to_string();
                holder.asset_bytes.insert(canonical_rel.to_string(), bytes);
                resolved_assets.push(normalized_asset);
            }
        }
    }
    if holder.asset_bytes.is_empty() {
        prof.assets = None;
        prof.icon_bindings = None;
    } else {
        let valid_ids: std::collections::HashSet<&str> =
            resolved_assets.iter().map(|a| a.id.as_str()).collect();
        if let Some(ref mut bindings) = prof.icon_bindings {
            bindings.retain(|_, aid| valid_ids.contains(aid.as_str()));
            if bindings.is_empty() {
                prof.icon_bindings = None;
            }
        }
        prof.assets = Some(resolved_assets);
    }
    let bytes = write_theme_archive_bytes(&prof, &holder.asset_bytes).map_err(|e| e.to_string())?;
    Ok((prof, bytes))
}

fn save_workspace_theme_selection(
    m: &mut AppearanceWorkspaceModel,
    library: &mut ThemeLibraryDocument,
    data_dir: &Path,
) -> (ThemeSelection, Option<ThemeProfileV2>, bool) {
    if m.selected_preset_id.starts_with("workshop:") {
        // This helper is called only by Apply, after the generated package was
        // installed. Saving a project draft never enters theme activation.
        let selection = workshop_install::selection(&m.workshop.project.id);
        library.active_theme = selection.clone();
        return (selection, None, false);
    }
    let mut sel = parse_selection_from_key(&m.selected_preset_id);
    let was_non_user = !matches!(sel, ThemeSelection::User { .. });
    let saved_prof = promote_or_upsert_user_profile_for_save(m, &mut sel, library, data_dir);
    let auto_forked = was_non_user && matches!(sel, ThemeSelection::User { .. });
    library.active_theme = sel.clone();
    (sel, saved_prof, auto_forked)
}

#[cfg(test)]
fn apply_create_profile(
    name: String,
    m: &mut AppearanceWorkspaceModel,
    _dom: &mut DomainState,
    data_dir: Option<&Path>,
) -> ThemeProfileV2 {
    let prev_id = m.selected_profile.as_ref().map(|p| p.id.clone());
    let prof = build_editable_profile_from_model(m, None, Some(name));
    if let Some(dir) = data_dir {
        copy_profile_assets_dir(dir, prev_id.as_deref(), &prof.id, prof.assets.as_deref());
    }
    let pid = prof.id.clone();
    m.selected_preset_id = format!("profile:{pid}");
    load_profile_into_workspace(Some(&prof), m);
    m.source_notice = format!("已新建用户方案: {}", prof.name);
    prof
}

fn apply_rename_profile(
    pid: &str,
    new_name: &str,
    m: &mut AppearanceWorkspaceModel,
    dom: &mut DomainState,
) -> bool {
    let trimmed = new_name.trim();
    if trimmed.is_empty() || twilight_theme::is_built_in_theme_preset_id(pid) {
        return false;
    }
    let Some(p) = m.selected_profile.as_mut().filter(|p| p.id == pid) else {
        return false;
    };
    p.name = trimmed.to_string();
    let _ = dom;
    true
}

fn stage_icon_asset_bytes(
    data_dir: &Path,
    target_profile_dir: &str,
    ext: &str,
    bytes: &[u8],
) -> Result<ThemeAssetReference, String> {
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return Err("不支持的图标格式，请选择 PNG/JPG/WebP".into());
    }
    let dot_ext = format!(".{ext}");
    if !twilight_theme::is_valid_asset_magic_bytes(bytes, &dot_ext) {
        return Err("图标文件内容校验失败".into());
    }
    let asset_id = format!("icon-{}", uuid::Uuid::new_v4());
    let rel_path = format!("icons/{asset_id}.{ext}");
    let safe_dir = sanitize_id(target_profile_dir);
    let target = data_dir.join("theme-assets").join(safe_dir).join(&rel_path);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
    Ok(ThemeAssetReference {
        id: asset_id,
        path: rel_path,
        r#type: ThemeAssetType::Image,
    })
}

fn apply_select_source(key: &str, m: &mut AppearanceWorkspaceModel, dom: &DomainState) {
    if let Some(pid) = key.strip_prefix("profile:") {
        m.selected_preset_id = key.to_string();
        let prof = dom.library.profiles.iter().find(|p| p.id == pid).cloned();
        load_profile_into_workspace(prof.as_ref(), m);
        m.source_notice = "已切换用户主题方案".into();
    } else if let Some(plug) = key.strip_prefix("plugin:") {
        m.selected_preset_id = key.to_string();
        let (plugin_id, theme_id) = plug.split_once(':').unwrap_or((plug, "default"));
        let display_name = m
            .plugin_themes
            .iter()
            .find(|p| p.key == key || (p.plugin_id == plugin_id && p.theme_id == theme_id))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| theme_id.to_string());
        let matched_prof = dom.library.profiles.iter().find(|p| p.id == key).cloned();
        load_profile_into_workspace(matched_prof.as_ref(), m);
        m.source_notice = format!("已切换插件主题: {display_name}");
    } else if let Some(wid) = key.strip_prefix("workshop:") {
        m.selected_preset_id = key.to_string();
        if let Some(proj) = dom.workshop_projects.iter().find(|w| w.id == wid).cloned() {
            if let Some(layers) = workshop_store::load_project_layers(&proj) {
                m.layers = layers;
            }
            m.workshop.project = proj;
            m.workshop_tool = None;
            m.active_part = AppearancePartId::Overview;
            m.workshop_part_focus = false;
            m.workshop_context_visible = false;
            m.workshop.recompute_diagnostics();
            m.active_tab = AppearanceWorkspaceTab::Workshop;
            m.source_notice = format!("已载入工坊项目: {}", m.workshop.project.name);
        }
    } else if let Some(prof) = resolve_builtin_preset_from_key(key) {
        m.selected_preset_id = builtin_preset_source_key(&prof.id);
        load_profile_into_workspace(Some(prof), m);
        m.source_notice = format!("已切换内置预设: {}", prof.name);
    } else {
        m.selected_preset_id = key.to_string();
        if let Some(rest) = key.strip_prefix("preset:") {
            load_profile_into_workspace(None, m);
            m.source_notice = format!("已切换内置预设: {rest}");
        }
    }
}

pub(super) fn page_dock(m: &AppearanceWorkspaceModel, locale: twilight_core::AppLocale) -> Vec<PageDockActionItem> {
    use twilight_core::pick;
    use twilight_theme::ThemeIconSlot::*;
    let blocked = m.pending_leave || m.pending_builtin_source.is_some() || m.workshop_delete.is_some() || !m.source_prompt.is_empty();
    let item = |id: &str, title: &str, icon, active, disabled| PageDockActionItem {
        id: id.into(), title: title.into(), icon, active, disabled: blocked || disabled,
    };
    let dark = m.tone != ThemeTone::PureWhite;
    let layered = m.camera.exploded_3d;
    let mut items = vec![
        item("toggle-preview-tone", if dark { pick(locale, "深色预览", "Dark preview") } else { pick(locale, "浅色预览", "Light preview") }, if dark { NavigationNight } else { NavigationDay }, dark, false),
        item("toggle-3d-preview", if layered { pick(locale, "2D 预览", "2D preview") } else { pick(locale, "3D 预览", "3D preview") }, NavigationLayers, layered, false),
    ];
    if m.active_tab == AppearanceWorkspaceTab::Adjust {
        items.push(item("reset-preview", pick(locale, "重置预览", "Reset preview"), NavigationHome, false, false));
    } else {
        let valid = m.active_tab != AppearanceWorkspaceTab::Workshop || m.workshop.can_finish();
        items.extend([
            item("theme-undo", pick(locale, "撤销主题", "Undo"), NavigationBack, false, !m.can_undo),
            item("theme-redo", pick(locale, "重做主题", "Redo"), NavigationExpand, false, !m.can_redo),
            item("theme-apply", pick(locale, "应用主题", "Apply theme"), LibrarySelected, false, !valid),
        ]);
    }
    items
}

impl TwilightDesktopApp {
    pub(super) fn tick_appearance_domain(&mut self, cx: &mut Context<Self>) {
        // Draft scheduling is preview state and cannot change companion windows.
        if self.appearance_domain.session_active {
            return;
        }
        let now = std::time::Instant::now();
        let should_check = self
            .appearance_domain
            .last_timed_tone_check
            .is_none_or(|prev| now.duration_since(prev) >= std::time::Duration::from_secs(30));
        if !should_check {
            return;
        }
        self.appearance_domain.last_timed_tone_check = Some(now);
        let sched_info = self.shared.lock().ok().map(|g| {
            (
                g.appearance_workspace.studio_modes.clone(),
                g.appearance_workspace.studio_tone_schedule,
            )
        });
        let Some((modes, schedule)) = sched_info else {
            return;
        };
        let next_override = current_timed_tone_override(&modes, Some(schedule));
        let cur_override = cx.global::<ActiveThemeState>().timed_tone_override;
        if cur_override != next_override {
            ActiveThemeState::update_global(cx, |theme| {
                theme.timed_tone_override = next_override;
            });
            let next_tone = cx.global::<ActiveThemeState>().tone;
            let effective = if next_tone == ThemeTone::Dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            self.shell
                .update(cx, |sh, _| sh.model.theme_mode = effective);
            self.local_pages
                .update(cx, |lp, _| lp.model.theme_mode = effective);
            self.playing_music
                .update(cx, |pm, _| pm.model.theme_mode = effective);
            if let Ok(mut g) = self.shared.lock() {
                g.appearance_workspace.tone = next_tone;
            }
            self.sync_shell_chrome(cx);
        }
    }

    pub(super) fn decode_cached_wallpaper(
        &mut self,
        path_str: Option<&str>,
    ) -> Option<WallpaperImageBitmap> {
        let p_str = path_str?.trim();
        if p_str.is_empty() {
            return None;
        }
        if let Some(cached) = self.appearance_domain.wallpaper_cache.get(p_str) {
            return Some(cached.clone());
        }
        let bytes = twilight_ui::decode_data_uri_asset(p_str)
            .map(|(_, bytes)| bytes)
            .or_else(|| std::fs::read(p_str).ok())?;
        let img = image::load_from_memory(&bytes).ok()?;
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        let bmp = WallpaperImageBitmap {
            cache_key: p_str.to_string(),
            width,
            height,
            rgba_pixels: Arc::from(rgba.into_raw()),
        };
        if self.appearance_domain.wallpaper_cache.len() >= 4 {
            if let Some(first_key) = self
                .appearance_domain
                .wallpaper_cache
                .keys()
                .next()
                .cloned()
            {
                self.appearance_domain.wallpaper_cache.remove(&first_key);
            }
        }
        self.appearance_domain
            .wallpaper_cache
            .insert(p_str.to_string(), bmp.clone());
        Some(bmp)
    }

    pub(super) fn hydrate_appearance_from_runtime(&mut self, cx: &mut Context<Self>) {
        let editing = self
            .appearance_domain
            .session_active
            .then(|| {
                self.shared
                    .lock()
                    .ok()
                    .map(|g| g.appearance_workspace.clone())
            })
            .flatten();
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let data_dir = rt.app().paths().data_dir.clone();
        let (_, font_warnings) = register_user_theme_fonts(&data_dir, cx);
        for w in font_warnings {
            warn!("register_user_theme_fonts warning: {w}");
        }
        let library = load_theme_library(&data_dir);
        let (projects, applied_ws) = load_workshop_projects(&data_dir);
        let settings = rt.app().settings().snapshot();
        let installed_fonts = cx.text_system().all_font_names();

        self.appearance_domain.library = library;
        self.appearance_domain.library.active_theme = settings.active_theme.clone();
        self.appearance_domain.workshop_projects = projects;
        self.appearance_domain.applied_workshop =
            workshop_install::selected_snapshot(&data_dir, &settings.active_theme).or(applied_ws);

        let active_selection = settings.active_theme.clone();
        let active_user_profile = match &active_selection {
            ThemeSelection::User { id } => self
                .appearance_domain
                .library
                .profiles
                .iter()
                .find(|p| &p.id == id)
                .cloned(),
            _ => None,
        };
        let preset_id = match &active_selection {
            ThemeSelection::Builtin { id } => *id,
            _ => active_user_profile
                .as_ref()
                .and_then(|p| p.source.as_ref())
                .map(|s| s.preset_id)
                .unwrap_or(BuiltInThemePresetId::TwilightEchoDefault),
        };
        self.preset_id = preset_id;
        self.theme_mode = settings.theme;

        let ws_runtime = workshop_install::selected_runtime(
            self.appearance_domain.applied_workshop.as_ref(),
            &active_selection,
        );
        let applied_ws_id = self
            .appearance_domain
            .applied_workshop
            .as_ref()
            .map(|p| p.id.clone());

        let active_profile_for_sched =
            active_user_profile
                .as_ref()
                .or_else(|| match &active_selection {
                    ThemeSelection::Builtin { id } => get_built_in_theme_preset(id.as_str()),
                    _ => None,
                });
        let timed_override = active_profile_for_sched
            .and_then(|p| current_timed_tone_override(&p.modes, p.tone_schedule));
        let np_bg_str = match settings.now_playing_background {
            twilight_core::NowPlayingBackground::Fluid => "fluid".to_string(),
            twilight_core::NowPlayingBackground::Blur => "blur".to_string(),
            twilight_core::NowPlayingBackground::Solid => "solid".to_string(),
        };

        ActiveThemeState::update_global(cx, |theme| {
            theme.native_assets =
                Some(Arc::new(twilight_ui::theme_assets::NativeThemeAssets::new(
                    data_dir.clone(),
                    rt.app().paths().cache_dir.clone(),
                    rt.app().paths().legacy_userdata_dir.clone(),
                )));
            theme.clear_workshop();
            theme.selection = active_selection.clone();
            theme.user_profile = active_user_profile.clone();
            theme.mode = settings.theme;
            theme.timed_tone_override = timed_override;
            theme.surface_material = settings.surface_material;
            theme.liquid_glass = settings.liquid_glass;
            theme.appearance_layers = settings.appearance_layers.clone();
            theme.card_appearance = settings.card_appearance.clone();
            theme.app_background = settings.app_background.clone();
            theme.now_playing_background = np_bg_str.clone();
            theme.now_playing_fluid_speed = settings.now_playing_fluid.speed;
            theme.now_playing_audio_reactive = settings.now_playing_fluid.audio_reactive;
            theme.window_transparency = WindowTransparencyFx {
                enabled: settings.window_transparency,
                surface_opacity: settings.window_transparency_effect.surface_opacity as f32,
                surface_blur: settings.window_transparency_effect.surface_blur as f32,
                card_opacity: settings.window_transparency_effect.card_opacity as f32,
                card_blur: settings.window_transparency_effect.card_blur as f32,
            };
            theme.set_font_settings(settings.font_family.clone(), settings.font_rendering);
            theme.ui_density = match settings.ui_density {
                twilight_core::UiDensity::Compact => UiDensityMode::Compact,
                twilight_core::UiDensity::Standard => UiDensityMode::Standard,
                twilight_core::UiDensity::Comfortable => UiDensityMode::Comfortable,
            };
            theme.theme_window_inheritance = settings.theme_window_inheritance;
            theme.preference_accents = Some([
                settings.light_accent_color.clone(),
                settings.dark_accent_color.clone(),
            ]);
            theme.nova_look = settings.nova_look.clone();
            theme.workshop_runtime = ws_runtime;
        });

        let tone = cx.global::<ActiveThemeState>().tone;
        if let Ok(mut g) = self.shared.lock() {
            let m = &mut g.appearance_workspace;
            m.tone = tone;
            m.selected_preset_id = selection_to_source_key(&active_selection);
            m.cover_accent_enabled = settings.use_cover_theme;
            m.draft = AppearanceDraft {
                app_background: settings.app_background.clone(),
                surface_material: settings.surface_material,
                liquid_glass: settings.liquid_glass,
                card_appearance: settings.card_appearance.clone(),
                appearance_layers: Some(settings.appearance_layers.clone()),
                navigation_pages: None,
                player_bar: None,
            };
            m.layers = settings.appearance_layers.clone();
            m.card_appearance = settings.card_appearance.clone();
            m.surface_material = settings.surface_material;
            m.font_family = settings.font_family.clone();
            m.font_rendering = settings.font_rendering;
            m.ui_density = match settings.ui_density {
                twilight_core::UiDensity::Compact => "compact".into(),
                twilight_core::UiDensity::Standard => "standard".into(),
                twilight_core::UiDensity::Comfortable => "comfortable".into(),
            };
            m.installed_fonts = installed_fonts.clone();
            m.now_playing_background = match settings.now_playing_background {
                twilight_core::NowPlayingBackground::Fluid => "fluid".into(),
                twilight_core::NowPlayingBackground::Blur => "blur".into(),
                twilight_core::NowPlayingBackground::Solid => "solid".into(),
            };
            m.now_playing_fluid_speed = settings.now_playing_fluid.speed;
            m.now_playing_audio_reactive = settings.now_playing_fluid.audio_reactive;
            m.studio_window_inheritance = settings.theme_window_inheritance;
            m.workshop_applied_id = applied_ws_id;

            let profile_ref = active_user_profile
                .as_ref()
                .or_else(|| match &active_selection {
                    ThemeSelection::Builtin { id } => get_built_in_theme_preset(id.as_str()),
                    _ => None,
                });
            load_profile_into_workspace(profile_ref, m);
            let projects = &self.appearance_domain.workshop_projects;
            if let Some(first_ws) = projects.iter().find(|p| workshop_install::selection(&p.id) == active_selection)
                .or_else(|| projects.first()).cloned() {
                m.workshop.project = first_ws;
                m.workshop.recompute_diagnostics();
            }
            sync_background_customizer_from_draft(m);
            recompute_contrast_and_summaries(m, &self.appearance_domain);

            g.settings_workspace.appearance.installed_fonts = installed_fonts;
        }
        self.apply_theme_selection(
            active_selection,
            active_user_profile,
            settings.theme,
            false,
            cx,
        );
        if let Some(editing) = editing
            && let Ok(mut g) = self.shared.lock()
        {
            g.appearance_workspace = editing;
            recompute_contrast_and_summaries(&mut g.appearance_workspace, &self.appearance_domain);
        }
    }

    fn sync_active_theme_from_workspace(&mut self, cx: &mut Context<Self>) {
        if self.appearance_domain.session_active {
            self.save_appearance_recovery(cx);
            cx.notify();
            return;
        }
        self.apply_workspace_theme(cx);
    }

    fn apply_workspace_theme(&mut self, cx: &mut Context<Self>) {
        let snap_opt = self
            .shared
            .lock()
            .ok()
            .map(|g| g.appearance_workspace.clone());
        let Some(m) = snap_opt else {
            return;
        };

        let is_workshop_source = m.selected_preset_id.starts_with("workshop:");
        let sel = if is_workshop_source {
            self.appearance_domain.library.active_theme.clone()
        } else {
            parse_selection_from_key(&m.selected_preset_id)
        };

        let prof = if is_workshop_source {
            match &sel {
                ThemeSelection::User { id } => self
                    .appearance_domain
                    .library
                    .profiles
                    .iter()
                    .find(|p| &p.id == id)
                    .cloned(),
                ThemeSelection::Builtin { id } => get_built_in_theme_preset(id.as_str()).cloned(),
                ThemeSelection::Plugin { .. } => None,
            }
        } else {
            match &sel {
                ThemeSelection::User { .. } => {
                    let id = m.selected_preset_id.strip_prefix("profile:").unwrap_or("");
                    Some(build_editable_profile_from_model(&m, Some(id), None))
                }
                ThemeSelection::Builtin { id } => {
                    let mut base = get_built_in_theme_preset(id.as_str())
                        .cloned()
                        .unwrap_or_else(|| build_editable_profile_from_model(&m, None, None));
                    base.overrides.pure_white.clear();
                    for (k, v) in &m.studio_light_overrides {
                        base.overrides.pure_white.insert(k.clone(), v.clone());
                    }
                    base.overrides.dark.clear();
                    for (k, v) in &m.studio_dark_overrides {
                        base.overrides.dark.insert(k.clone(), v.clone());
                    }
                    base.modes = m.studio_modes.clone();
                    base.modes
                        .appearance
                        .get_or_insert_with(Default::default)
                        .contrast_guard = Some(m.contrast_guard_mode);
                    base.tone_schedule = Some(m.studio_tone_schedule);
                    base.window_defaults = Some(m.studio_window_defaults.clone());
                    if !m.studio_icon_bindings.is_empty() {
                        base.icon_bindings = Some(m.studio_icon_bindings.clone());
                    }
                    if let Some(ref sp) = m.selected_profile
                        && sp.assets.is_some()
                    {
                        base.assets = sp.assets.clone();
                    }
                    Some(base)
                }
                ThemeSelection::Plugin { .. } => m.selected_profile.clone(),
            }
        };

        let ws_runtime = if m.workshop_live_preview {
            build_workshop_runtime_state(&m.workshop.project, true)
        } else {
            workshop_install::selected_runtime(
                self.appearance_domain.applied_workshop.as_ref(),
                &sel,
            )
        };

        let target_preset = match &sel {
            ThemeSelection::Builtin { id } => *id,
            _ => prof
                .as_ref()
                .and_then(|p| p.source.as_ref())
                .map(|s| s.preset_id)
                .unwrap_or(BuiltInThemePresetId::TwilightEchoDefault),
        };
        self.preset_id = target_preset;
        let timed_override =
            current_timed_tone_override(&m.studio_modes, Some(m.studio_tone_schedule));

        ActiveThemeState::update_global(cx, |theme| {
            theme.clear_workshop();
            theme.selection = sel.clone();
            theme.user_profile = prof.clone();
            theme.timed_tone_override = timed_override;
            theme.surface_material = m.surface_material;
            theme.liquid_glass = m.draft.liquid_glass;
            theme.appearance_layers = m.layers.clone();
            theme.card_appearance = m.card_appearance.clone();
            theme.app_background = m.draft.app_background.clone();
            theme.now_playing_background = m.now_playing_background.clone();
            theme.now_playing_fluid_speed = m.now_playing_fluid_speed;
            theme.now_playing_audio_reactive = m.now_playing_audio_reactive;
            theme.set_font_settings(m.font_family.clone(), m.font_rendering);
            theme.ui_density = UiDensityMode::from_str_lossy(&m.ui_density);
            theme.theme_window_inheritance = m.studio_window_inheritance;
            theme.workshop_runtime = ws_runtime;
        });

        let synced_tone = cx.global::<ActiveThemeState>().tone;
        if !self.appearance_domain.session_active
            && let Ok(mut g) = self.shared.lock()
        {
            g.appearance_workspace.tone = synced_tone;
        }
        let effective = if synced_tone == ThemeTone::Dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        self.shell.update(cx, |sh, _| {
            sh.model.preset_id = target_preset;
            sh.model.theme_mode = effective;
        });
        self.local_pages.update(cx, |lp, _| {
            lp.model.preset_id = target_preset;
            lp.model.theme_mode = effective;
        });
        self.playing_music.update(cx, |pm, _| {
            pm.model.theme_mode = effective;
        });
        self.sync_shell_chrome(cx);
    }

    fn mutate_appearance_with_undo(
        &mut self,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut AppearanceWorkspaceModel, &mut DomainState),
    ) {
        if let Ok(mut g) = self.shared.lock() {
            self.appearance_domain.push_undo(&g.appearance_workspace);
            let workshop_layers = (g.appearance_workspace.active_tab
                == AppearanceWorkspaceTab::Workshop)
                .then(|| g.appearance_workspace.layers.clone());
            mutate(&mut g.appearance_workspace, &mut self.appearance_domain);
            if workshop_layers
                .as_ref()
                .is_some_and(|previous| previous != &g.appearance_workspace.layers)
            {
                let model = &mut g.appearance_workspace;
                workshop_store::set_project_layers(&mut model.workshop.project, &model.layers);
            }
            g.appearance_workspace.dirty = self
                .appearance_domain
                .draft_differs(&g.appearance_workspace)
                || g.draft_bar.read(cx).dirty();
            g.appearance_workspace.can_undo = !self.appearance_domain.undo_stack.is_empty();
            g.appearance_workspace.can_redo = !self.appearance_domain.redo_stack.is_empty();
            recompute_contrast_and_summaries(&mut g.appearance_workspace, &self.appearance_domain);
        }
        self.schedule_workshop_save(cx);
        self.sync_active_theme_from_workspace(cx);
    }

    fn activate_adjust_builtin(&mut self, id: BuiltInThemePresetId, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if let Err(e) = rt.app().settings().activate_builtin_theme(id) {
            if let Ok(mut g) = self.shared.lock() {
                g.appearance_workspace.source_notice = format!("未能切换主题：{e}");
            }
            self.report_error(format!("未能切换主题：{e}"), cx);
            return;
        }
        self.appearance_domain.undo_stack.clear();
        self.appearance_domain.redo_stack.clear();
        let session = self.appearance_domain.session_active;
        let tone = self.shared.lock().ok().map(|g| g.appearance_workspace.tone);
        self.appearance_domain.session_active = false;
        self.hydrate_appearance_from_runtime(cx);
        self.appearance_domain.session_active = session;
        if let Ok(mut g) = self.shared.lock() {
            let m = &mut g.appearance_workspace;
            m.pending_builtin_source = None;
            m.dirty = false;
            m.can_undo = false;
            m.can_redo = false;
            if let Some(tone) = tone {
                m.tone = tone;
            }
        }
        self.accept_appearance_baseline();
        self.refresh_settings_projection();
    }

    fn persist_workspace_to_runtime(&mut self, cx: &mut Context<Self>) {
        if self.block_workshop_candidate_finish(cx) {
            return;
        }
        if self.in_advanced_workshop() && !self.persist_workshop_draft(cx) {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let mut m = match self.shared.lock() {
            Ok(g) => g.appearance_workspace.clone(),
            Err(_) => return,
        };

        let (bar_base, bar_value) = match self.shared.lock() {
            Ok(g) => (
                g.draft_bar.read(cx).base.clone(),
                g.draft_bar.read(cx).value.clone(),
            ),
            Err(_) => return,
        };
        if bar_base.materials != bar_value.materials {
            let scope = m
                .layers
                .scopes
                .entry(AppearanceLayerScope::PlayerBar)
                .or_default();
            scope.light.material = bar_value.materials[0].clone();
            scope.dark.material = bar_value.materials[1].clone();
        }
        let data_dir = rt.app().paths().data_dir.clone();
        let workshop = m.active_tab == AppearanceWorkspaceTab::Workshop
            || m.selected_preset_id.starts_with("workshop:");
        if workshop {
            if m.workshop.diagnostics.errors>0 { if let Ok(mut s)=self.shared.lock(){s.appearance_workspace.source_error="请先修复检测中的错误，再应用主题".into();}cx.notify();return; }
            m.selected_preset_id = format!("workshop:{}", m.workshop.project.id);
            if !self.take_prepared_workshop(&m.workshop.project) {
                self.install_workshop_candidate(&m.workshop.project, cx);
                return;
            }
            m.selected_profile = None;
            m.workshop.project.last_applied = Some(twilight_theme::WorkshopLastApplied {
                version: m.workshop.project.version.clone(),
                at: chrono::Utc::now().to_rfc3339(),
                revision: Some(m.workshop.project.revision),
            });
        }
        let mut library = self.appearance_domain.library.clone();
        let (sel, profile, auto_forked) =
            save_workspace_theme_selection(&mut m, &mut library, &data_dir);
        library.window_inheritance = m.studio_window_inheritance;
        let res = profile
            .as_ref()
            .map_or(Ok(()), |p| persistence::check_bound_assets(&data_dir, p))
            .and_then(|()| {
                persistence::persist_candidate(
                    &data_dir,
                    &library,
                    workshop.then_some(&m.workshop.project),
                    || {
                        rt.app().try_update_settings(|s| {
                            // Validate against live leaves before changing the candidate appearance.
                            bar_value.write(s, &bar_base)?;
                            let merged_bar = s
                                .appearance_layers
                                .scopes
                                .get(&AppearanceLayerScope::PlayerBar)
                                .cloned();
                            s.active_theme = sel.clone();
                            if workshop {
                                // Other skins live in the applied project, not in shared preferences.
                                let scope = AppearanceLayerScope::PlayerBar;
                                if let Some(bar) = m.layers.scopes.get(&scope) {
                                    s.appearance_layers.scopes.insert(scope, bar.clone());
                                }
                            } else {
                                s.use_cover_theme = m.cover_accent_enabled;
                                s.app_background = m.draft.app_background.clone();
                                s.appearance_layers = m.layers.clone();
                                s.card_appearance = m.card_appearance.clone();
                                s.surface_material = m.surface_material;
                                s.liquid_glass = m.draft.liquid_glass;
                                s.font_family = m.font_family.clone();
                                s.font_rendering = m.font_rendering;
                                s.ui_density = match m.ui_density.as_str() {
                                    "compact" => twilight_core::UiDensity::Compact,
                                    "comfortable" => twilight_core::UiDensity::Comfortable,
                                    _ => twilight_core::UiDensity::Standard,
                                };
                                s.theme_window_inheritance = m.studio_window_inheritance;
                            }
                            s.now_playing_background = match m.now_playing_background.as_str() {
                                "fluid" => twilight_core::NowPlayingBackground::Fluid,
                                "solid" => twilight_core::NowPlayingBackground::Solid,
                                _ => twilight_core::NowPlayingBackground::default(),
                            };
                            s.now_playing_fluid.speed = m.now_playing_fluid_speed;
                            s.now_playing_fluid.audio_reactive = m.now_playing_audio_reactive;
                            if bar_value.materials != bar_base.materials
                                && let Some(merged) = merged_bar
                            {
                                let scope = s
                                    .appearance_layers
                                    .scopes
                                    .entry(AppearanceLayerScope::PlayerBar)
                                    .or_default();
                                scope.light.material = merged.light.material;
                                scope.dark.material = merged.dark.material;
                            }
                            Ok(())
                        })?;
                        Ok(())
                    },
                )
            });
        if let Err(err) = res {
            if let Ok(mut g) = self.shared.lock() {
                g.appearance_workspace.source_error = format!("保存主题失败：{err}");
                g.appearance_workspace.dirty = true;
            }
            self.save_appearance_recovery(cx);
            cx.notify();
            return;
        }
        self.appearance_domain.library = library;
        if workshop {
            self.appearance_domain.applied_workshop = Some(m.workshop.project.clone());
            if let Some(slot) = self
                .appearance_domain
                .workshop_projects
                .iter_mut()
                .find(|p| p.id == m.workshop.project.id)
            {
                *slot = m.workshop.project.clone();
            } else {
                self.appearance_domain
                    .workshop_projects
                    .push(m.workshop.project.clone());
            }
            m.workshop_applied_id = Some(m.workshop.project.id.clone());
            m.workshop_live_preview = false;
        }
        m.dirty = false;
        m.source_error.clear();
        m.source_notice = if auto_forked {
            "已创建个人主题并应用".into()
        } else {
            "主题已应用".into()
        };
        if let Ok(mut g) = self.shared.lock() {
            g.appearance_workspace = m;
            recompute_contrast_and_summaries(&mut g.appearance_workspace, &self.appearance_domain);
        }
        let saved = rt.app().settings().snapshot();
        if let Ok(mut g) = self.shared.lock() {
            g.draft_bar.update(cx, |bar, cx| {
                bar.accept_saved(&saved);
                cx.notify();
            });
            g.live_bar.update(cx, |bar, cx| {
                bar.accept_saved(&saved);
                cx.notify();
            });
            g.bar_preview = g.draft_bar.read(cx).value.clone();
            if !workshop {
                g.appearance_workspace.layers = saved.appearance_layers.clone();
            }
        }
        self.accept_appearance_baseline();
        self.refresh_settings_projection();
        if workshop {
            // The open editor keeps all project layers, including Classic-only skins.
            self.hydrate_appearance_from_runtime(cx);
        } else {
            self.apply_workspace_theme(cx);
        }
    }

    pub(super) fn handle_appearance_domain_event(&mut self, event: Event, cx: &mut Context<Self>) {
        self.clear_workshop_parameter_notice(&event);
        match event {
            Event::ResolveLeave(discard) => self.resolve_appearance_leave(discard, cx),
            Event::SelectPreviewSurface(surf) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.preview_surface = surf;
                }
            }
            Event::WorkshopPreviewState(state) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.preview_state = state;
                }
            }
            Event::WorkshopPreviewZoom(zoom) => {
                if zoom.is_finite() {
                    if let Ok(mut g) = self.shared.lock() {
                        g.appearance_workspace.camera.zoom = f64::from(zoom.clamp(0.35, 4.));
                        g.appearance_workspace.preview_zoom = zoom.clamp(0.35, 4.);
                    }
                }
            }
            Event::ResolveSourceSwitch(discard) => {
                self.resolve_appearance_source_command(discard, cx)
            }
            Event::SelectSource(key) => self.select_appearance_source(&key, cx),
            Event::FixContrast(fg_token_id) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let active_profile = m
                        .selected_profile
                        .as_ref()
                        .or_else(|| resolve_builtin_preset_from_key(&m.selected_preset_id));
                    let mut tokens = resolve_theme_profile_tokens(active_profile, m.tone);
                    let map = if m.tone == ThemeTone::Dark {
                        &mut m.studio_dark_overrides
                    } else {
                        &mut m.studio_light_overrides
                    };
                    for (k, v) in map.iter() {
                        tokens.insert(k.clone(), v.clone());
                    }
                    if let Some((_, bg_id)) = twilight_theme::CONTRAST_GUARD_PAIRS
                        .iter()
                        .find(|(fg, _)| *fg == fg_token_id)
                    {
                        let fg_val = tokens.get(&fg_token_id).cloned().unwrap_or_default();
                        let bg_val = tokens.get(*bg_id).cloned().unwrap_or_default();
                        let canvas = tokens.get("surface.app").map(String::as_str).unwrap_or(
                            if m.tone == ThemeTone::Dark {
                                "#111318"
                            } else {
                                "#ffffff"
                            },
                        );
                        let fixed = ensure_theme_text_contrast(&fg_val, &bg_val, 4.5, canvas);
                        map.insert(fg_token_id, fixed);
                        m.source_notice = "已自动修复 WCAG 文字对比度".into();
                    }
                });
            }
            Event::SelectLayerScope(scope) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.active_layer_scope = scope;
                }
            }
            Event::UpdateMaterialMode(scope, mode) => {
                let tone = self
                    .shared
                    .lock()
                    .map(|g| g.appearance_workspace.tone)
                    .unwrap_or(ThemeTone::Dark);
                let l_tone = if tone == ThemeTone::Dark {
                    AppearanceLayerTone::Dark
                } else {
                    AppearanceLayerTone::Light
                };
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let pair = m.layers.scopes.entry(scope).or_default();
                    let target = match l_tone {
                        AppearanceLayerTone::Light => &mut pair.light,
                        AppearanceLayerTone::Dark => &mut pair.dark,
                    };
                    target.material.mode = mode;
                });
            }
            Event::UpdateLiquidGlass(lg) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.draft.liquid_glass = twilight_theme::clamp_liquid_glass_settings(lg);
                });
            }
            Event::SearchTokens(q) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.search_query = q;
                }
            }
            Event::WorkshopMode(mode) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.workshop.mode = mode;
                }
            }
            Event::WorkshopTemplate(tpl_id) => self.create_workshop_from_template(&tpl_id, cx),
            Event::WorkshopSelectSurface(surf) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.workshop.active_surface = surf;
                    g.appearance_workspace.workshop.selected_layer_id = None;
                }
            }
            Event::WorkshopAddLayer(kind) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let t = m.tone;
                    if !m.workshop.add_layer(t, kind) {
                        m.source_error = "当前表面装饰层已达上限 (8 层)".into();
                    } else {
                        m.source_error.clear();
                    }
                });
            }
            Event::WorkshopMoveLayer(delta) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let t = m.tone;
                    m.workshop.move_selected_layer(t, delta);
                });
            }
            Event::WorkshopToggleLayer(layer_id) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let t = m.tone;
                    m.workshop.toggle_layer_visibility(t, &layer_id);
                });
            }
            Event::WorkshopGridBrush(brush) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.workshop.grid_brush = brush;
                }
            }
            Event::WorkshopPaintCell(r, c) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.workshop.paint_shell_cell(r, c);
                });
            }
            Event::WorkshopNavMode(nav_mode) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.workshop.ensure_layout_mut().navigation = Some(nav_mode);
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopTrack(is_row, idx, track) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let layout = m.workshop.ensure_layout_mut();
                    let list = if is_row {
                        &mut layout.desktop.rows
                    } else {
                        &mut layout.desktop.columns
                    };
                    if let Some(slot) = list.get_mut(idx) {
                        *slot = match *slot {
                            ThemeShellTrackId::Standard => track,
                            ThemeShellTrackId::Narrow => ThemeShellTrackId::Wide,
                            ThemeShellTrackId::Wide => ThemeShellTrackId::Standard,
                            _ => track,
                        };
                    }
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopLocateCss(project,diag)=>{
                use twilight_theme::{CssDiagnosticSource,WorkshopDiagnosticKind};
                if let Ok(mut shared)=self.shared.lock(){
                    let m=&mut shared.appearance_workspace;
                    if m.workshop.project.id!=project || diag.location.kind!=WorkshopDiagnosticKind::Css || !m.workshop.diagnostics.diagnostics.contains(&diag){return}
                    let source=diag.location.source.unwrap_or(CssDiagnosticSource::Draft);
                    let raw=if source==CssDiagnosticSource::Base{&m.workshop.project.base.css}else{&m.workshop.project.css};
                    let start=raw.split('\n').take(diag.location.line.unwrap_or(1).saturating_sub(1) as usize)
                        .map(|line|line.encode_utf16().count()+1).sum::<usize>()+diag.location.column.unwrap_or(1).saturating_sub(1) as usize;
                    m.workshop.mode=twilight_ui::workspaces::appearance_workspace::WorkshopMode::Professional;
                    m.workshop.active_simple_group="高级 CSS".into();m.workshop_tool=Some(WorkshopTool::Css);
                    m.open_dropdown=(source==CssDiagnosticSource::Base).then(||"ws-source-css".into());
                    m.workshop_css_focus=Some((project,source,twilight_ui::controls::TextSelectionRequest::new(start..start.saturating_add(1))));
                }
            }
            Event::WorkshopRepair(diag) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.workshop.apply_repair(&diag);
                    m.source_notice = "已自动修复工坊诊断项".into();
                });
            }
            Event::WorkshopImport => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("导入 Theme Workshop 项目 (.teworkshop / .json)".into()),
                });
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let res =
                            std::fs::read(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|bytes| {
                                    parse_teworkshop_bytes(&bytes).map_err(|e| e.to_string())
                                });
                        push_event(
                            &q,
                            AppEvent::AppearanceDomainEvent(Event::WorkshopImported(res)),
                        );
                    }
                })
                .detach();
            }
            Event::WorkshopImported(Ok(proj)) => self.import_workshop_project(proj, cx),
            Event::WorkshopImported(Err(err)) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("导入工坊项目失败: {err}");
                }
            }
            Event::WorkshopExportTep => self.export_current_appearance(cx),
            Event::ExportFinished(result) => {
                if let Ok(mut g) = self.shared.lock() {
                    let model = &mut g.appearance_workspace;
                    match result {
                        Ok(Some(path)) => {
                            model.source_notice = format!("已导出：{}", path.display());
                            model.source_error.clear();
                        }
                        Ok(None) => {}
                        Err(error) => {
                            model.source_notice.clear();
                            model.source_error = format!("导出主题失败：{error}");
                        }
                    }
                }
            }
            Event::ToggleDropdown(val) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.open_dropdown = val;
                }
            }
            Event::ToggleFullPreview(en) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.full_window_preview = en;
                }
                self.sync_shell_chrome(cx);cx.notify();
            }
            Event::TogglePreviewNavigation(expanded) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.preview_navigation_expanded = expanded;
                }
            }
            Event::SelectPlayerTarget(target) => {
                if matches!(target.as_str(), "stage" | "cover" | "lyrics") {
                    if let Ok(mut g) = self.shared.lock() {
                        g.appearance_workspace.player_preview_target = target;
                        g.appearance_workspace.open_dropdown = None;
                    }
                }
            }
            Event::ResetCategory => {
                if self.shared.lock().is_ok_and(|g| {
                    let m=&g.appearance_workspace;
                    m.active_tab==AppearanceWorkspaceTab::Workshop
                        && !twilight_ui::workspaces::appearance_workspace::workshop_context_data::can_reset_group(&m.workshop.project,&m.workshop.active_simple_group)
                }) { return; }
                self.mutate_appearance_with_undo(cx, |m, _| {
                    if m.active_tab == AppearanceWorkspaceTab::Workshop {
                        twilight_ui::workspaces::appearance_workspace::workshop_context_data::reset_group(
                            &mut m.workshop.project, m.tone,
                            &m.workshop.active_simple_group,
                        );
                        m.workshop.recompute_diagnostics();
                        return;
                    }
                    match m.active_part {
                        AppearancePartId::Background => {
                            m.draft.app_background = Default::default();
                            sync_background_customizer_from_draft(m);
                        }
                        AppearancePartId::Card => {
                            m.card_appearance = Default::default();
                        }
                        AppearancePartId::GlobalFont => {
                            m.font_family = "system".into();
                            m.font_rendering = AppFontRendering::Auto;
                            m.ui_density = "standard".into();
                        }
                        AppearancePartId::Material | AppearancePartId::PlayerBar => {
                            m.draft.liquid_glass = LiquidGlassSettings::default();
                            m.surface_material = SurfaceMaterial::Standard;
                        }
                        _ => {
                            m.layers = default_appearance_layers();
                        }
                    }
                    m.source_notice = format!("已重置 {} 默认外观", m.active_part.meta().label);
                });
            }
            Event::ImportTheme => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("导入主题包 (.tetheme / .tep / .teworkshop)".into()),
                });
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let ext = path
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let res =
                            std::fs::read(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|bytes| match ext.as_str() {
                                    "tep" => theme_import::tep_project(&bytes),
                                    "teworkshop" | "json" => parse_teworkshop_bytes(&bytes)
                                        .map_err(|e| e.to_string())
                                        .map(|project| ThemeImportPayload::WorkshopJson {
                                            project,
                                        }),
                                    _ => parse_theme_archive_bytes(&bytes)
                                        .map_err(|e| e.to_string())
                                        .map(|parsed| ThemeImportPayload::UserArchive {
                                            profile: parsed.profile,
                                            assets: parsed.asset_bytes.into_iter().collect(),
                                        }),
                                });
                        push_event(
                            &q,
                            AppEvent::AppearanceDomainEvent(Event::ThemeImported(res)),
                        );
                    }
                })
                .detach();
            }
            Event::ThemeImported(Ok(payload)) => {
                let data_dir = self
                    .runtime
                    .as_ref()
                    .map(|rt| rt.app().paths().data_dir.clone());
                match payload {
                    ThemeImportPayload::UserArchive {
                        mut profile,
                        assets,
                    } => {
                        profile.id = format!("user-{}", uuid::Uuid::new_v4());
                        if let Some(ref dir) = data_dir
                            && !assets.is_empty()
                            && let Err(err) =
                                write_imported_archive_assets(dir, &profile.id, &assets)
                        {
                            if let Ok(mut g) = self.shared.lock() {
                                g.appearance_workspace.source_error =
                                    format!("写入导入主题资源失败: {err}");
                            }
                            return;
                        }
                        self.mutate_appearance_with_undo(cx, |m, _| {
                            m.selected_preset_id = format!("profile:{}", profile.id);
                            load_profile_into_workspace(Some(&profile), m);
                            m.source_notice = format!("已导入主题档案: {}", profile.name);
                            m.source_error.clear();
                        });
                    }
                    ThemeImportPayload::TepPackage {
                        project,
                        plugin_id,
                        theme_id,
                        name,
                    } => {
                        self.mutate_appearance_with_undo(cx, |m, _| {
                            let key = format!("plugin:{plugin_id}:{theme_id}");
                            if !m.plugin_themes.iter().any(|p| p.key == key) {
                                m.plugin_themes.push(PluginThemeSummary {
                                    key,
                                    plugin_id,
                                    theme_id,
                                    name: name.clone(),
                                });
                            }
                            m.workshop.project = project;
                            m.workshop.recompute_diagnostics();
                            m.active_tab = AppearanceWorkspaceTab::Workshop;
                            m.source_notice = format!("已导入 .TEP 主题插件: {name}");
                            m.source_error.clear();
                        });
                    }
                    ThemeImportPayload::WorkshopJson { project } => {
                        self.import_workshop_project(project, cx)
                    }
                }
            }
            Event::ThemeImported(Err(err)) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("导入主题失败: {err}");
                }
            }
            Event::ExportTetheme => {
                let m_opt = self
                    .shared
                    .lock()
                    .ok()
                    .map(|g| g.appearance_workspace.clone());
                let Some(m) = m_opt else {
                    return;
                };
                let data_dir = self
                    .runtime
                    .as_ref()
                    .map(|rt| rt.app().paths().data_dir.clone());
                match build_tetheme_export_bytes(&m, data_dir.as_deref()) {
                    Ok((prof, bytes)) => {
                        self.prompt_appearance_export(&prof.name, "tetheme", bytes, cx)
                    }
                    Err(err) => {
                        if let Ok(mut g) = self.shared.lock() {
                            g.appearance_workspace.source_error =
                                format!("导出 .tetheme 失败: {err}");
                        }
                    }
                }
            }
            Event::CreateProfile(name) => self.create_managed_appearance(name, cx),
            Event::DuplicateProfile => {
                let data_dir = self
                    .runtime
                    .as_ref()
                    .map(|rt| rt.app().paths().data_dir.clone());
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let prev_id = m.selected_profile.as_ref().map(|p| p.id.clone());
                    let base_name = m
                        .selected_profile
                        .as_ref()
                        .map(|p| format!("{} 副本", p.name))
                        .unwrap_or_else(|| "自定义副本".into());
                    let prof = build_editable_profile_from_model(m, None, Some(base_name));
                    if let Some(ref dir) = data_dir {
                        copy_profile_assets_dir(
                            dir,
                            prev_id.as_deref(),
                            &prof.id,
                            prof.assets.as_deref(),
                        );
                    }
                    let pid = prof.id.clone();
                    m.selected_preset_id = format!("profile:{pid}");
                    load_profile_into_workspace(Some(&prof), m);
                    m.source_notice = format!("已复制主题方案: {}", prof.name);
                });
            }
            Event::DeleteProfile(pid) => self.delete_managed_appearance(pid, cx),
            Event::RenameProfile(pid, new_name) => {
                if new_name.trim().is_empty()
                    || twilight_theme::is_built_in_theme_preset_id(&pid)
                    || !self.shared.lock().is_ok_and(|g| {
                        g.appearance_workspace
                            .selected_profile
                            .as_ref()
                            .is_some_and(|p| p.id == pid)
                    })
                {
                    return;
                }
                self.mutate_appearance_with_undo(cx, |m, dom| {
                    apply_rename_profile(&pid, &new_name, m, dom);
                });
            }
            Event::RestoreHistory(idx) => {
                self.mutate_appearance_with_undo(cx, |m, dom| {
                    let Some(pid) = m.selected_profile.as_ref().map(|p| p.id.clone()) else {
                        return;
                    };
                    if let Some(entry) = dom
                        .library
                        .profile_history
                        .get(&pid)
                        .and_then(|list| list.get(idx))
                        .cloned()
                    {
                        load_profile_into_workspace(Some(&entry.profile), m);
                        m.source_notice = format!("已恢复历史快照: {}", entry.saved_at);
                    }
                });
            }
            Event::SetSurfaceMaterial(mat) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.surface_material = mat;
                    m.draft.surface_material = mat;
                });
            }
            Event::UpdateCardAppearance(card) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.card_appearance = twilight_theme::normalize_card_appearance_settings(&card);
                    m.draft.card_appearance = m.card_appearance.clone();
                });
            }
            Event::UpdateLayerScope(scope, tone, layers) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let pair = m.layers.scopes.entry(scope).or_default();
                    match tone {
                        AppearanceLayerTone::Light => pair.light = layers,
                        AppearanceLayerTone::Dark => pair.dark = layers,
                    }
                });
            }
            Event::SetInnerRadius(radius) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.layers.inner_radius = radius.clamp(0.0, 48.0);
                });
            }
            Event::PickLayerSkin(scope, tone) => {
                if scope == AppearanceLayerScope::Controls {
                    return;
                }
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择部件皮肤 PNG (20MB 以内)".into()),
                });
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let res = if path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                        {
                            background_assets::import_picture(&rt, &path).map_err(|e| e.to_string())
                        } else {
                            Err("请选择 20MB 以内的 PNG 图片".into())
                        };
                        push_event(
                            &q,
                            AppEvent::AppearanceDomainEvent(Event::LayerSkinPicked(
                                scope, tone, res,
                            )),
                        );
                    }
                })
                .detach();
            }
            Event::LayerSkinPicked(scope, tone, Ok(bg_handle)) => {
                if scope == AppearanceLayerScope::Controls {
                    return;
                }
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let pair = m.layers.scopes.entry(scope).or_default();
                    let target = match tone {
                        AppearanceLayerTone::Light => &mut pair.light,
                        AppearanceLayerTone::Dark => &mut pair.dark,
                    };
                    target.skin = twilight_theme::AppearanceSkinLayer {
                        enabled: true,
                        image: bg_handle,
                        ..Default::default()
                    };
                    if scope == AppearanceLayerScope::InnerPanel {
                        target.body.enabled = false;
                    }
                    m.source_notice = "已导入部件皮肤 PNG".into();
                });
            }
            Event::LayerSkinPicked(_, _, Err(err)) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("导入皮肤失败: {err}");
                }
            }
            Event::OpenBackgroundCustomizer(page) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.background_customizer.target_page = page;
                    sync_background_customizer_from_draft(&mut g.appearance_workspace);
                    g.appearance_workspace.background_customizer_open = true;
                }
            }
            Event::BgSelectPage(page) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.background_customizer.target_page = page;
                    sync_background_customizer_from_draft(&mut g.appearance_workspace);
                }
            }
            Event::BgUpdate(model) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let t = m.tone;
                    apply_customizer_to_draft(&model, &mut m.draft, t);
                    m.background_customizer = model;
                });
            }
            Event::BgPickImage => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let target_page = self
                    .shared
                    .lock()
                    .ok()
                    .and_then(|g| g.appearance_workspace.background_customizer.target_page);
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择背景图片 (.png / .jpg / .webp)".into()),
                });
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let res = background_assets::import_picture(&rt, &path)
                            .map_err(|e| e.to_string())
                            .map(|handle| {
                                let analysis = std::fs::read(&path)
                                    .ok()
                                    .and_then(|bytes| image::load_from_memory(&bytes).ok())
                                    .map(|img| {
                                        let small = img.resize_exact(
                                            48,
                                            48,
                                            image::imageops::FilterType::Triangle,
                                        );
                                        let rgba = small.to_rgba8();
                                        let pal =
                                            extract_image_palette_from_rgba(&rgba, 48, 48, &handle);
                                        let recipe =
                                            recommend_transparent_appearance(&rgba, 48, 48);
                                        (pal, recipe)
                                    });
                                let (palette, recipe) = match analysis {
                                    Some((pal, rec)) => (pal, Some(rec)),
                                    None => (None, None),
                                };
                                (handle, palette, recipe)
                            });
                        push_event(
                            &q,
                            AppEvent::AppearanceDomainEvent(Event::BgImagePicked(target_page, res)),
                        );
                    }
                })
                .detach();
            }
            Event::BgImagePicked(page, Ok((handle, palette, recipe))) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.background_customizer.target_page = page;
                    m.background_customizer.inherit_global = false;
                    m.background_customizer.kind = AppBackgroundKind::Image;
                    m.background_customizer.image_path = handle.clone();
                    if let Some(ref pal) = palette {
                        m.background_customizer.average_color_hex = Some(pal.average.clone());
                        m.background_customizer.accent_color_hex = Some(pal.accent.clone());
                    }
                    m.background_customizer.recommended_recipe = recipe;
                    let t = m.tone;
                    apply_customizer_to_draft(&m.background_customizer, &mut m.draft, t);
                    match page {
                        None => m.draft.app_background.global.image_palette = palette,
                        Some(pg) => {
                            m.draft
                                .app_background
                                .pages
                                .entry(pg)
                                .or_default()
                                .base
                                .image_palette = palette;
                        }
                    }
                    m.source_notice = "已导入背景图片并提取主色板".into();
                });
            }
            Event::BgImagePicked(_, Err(err)) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("导入背景图片失败: {err}");
                }
            }
            Event::BgApplyRecipe(page) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    if let Some(ref recipe) = m.background_customizer.recommended_recipe {
                        m.background_customizer.dim_percent = recipe.dim;
                        m.background_customizer.text_tone = recipe.text_tone;
                        m.background_customizer.target_page = page;
                        let t = m.tone;
                        apply_customizer_to_draft(&m.background_customizer, &mut m.draft, t);
                        m.source_notice = "已应用图片通透推荐搭配".into();
                    }
                });
            }
            Event::BgReset => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.draft.app_background = Default::default();
                    sync_background_customizer_from_draft(m);
                    m.source_notice = "已恢复背景默认设置".into();
                });
            }
            Event::BgClose => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.background_customizer_open = false;
                }
            }
            Event::SetFontSettings(fam, rend, density) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.font_family = normalize_app_font_family(Some(&fam));
                    m.font_rendering = rend;
                    m.ui_density = density;
                });
            }
            Event::SetNowPlayingFx(mode, speed, reactive) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.now_playing_background = mode;
                    m.now_playing_fluid_speed = speed.clamp(0.25, 2.5);
                    m.now_playing_audio_reactive = reactive;
                });
            }
            Event::SetContrastGuardMode(mode) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.contrast_guard_mode = mode;
                    m.studio_modes
                        .appearance
                        .get_or_insert_with(Default::default)
                        .contrast_guard = Some(mode);
                });
            }
            Event::SetToken(tone, token_id, value) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    if m.active_tab == AppearanceWorkspaceTab::Workshop {
                        m.workshop
                            .project
                            .tokens
                            .for_tone_mut(tone)
                            .insert(token_id, value);
                        m.workshop.recompute_diagnostics();
                    } else {
                        let map = if tone == ThemeTone::Dark {
                            &mut m.studio_dark_overrides
                        } else {
                            &mut m.studio_light_overrides
                        };
                        map.insert(token_id, value);
                    }
                });
            }
            Event::ResetToken(tone, token_id) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let map = if tone == ThemeTone::Dark {
                        &mut m.studio_dark_overrides
                    } else {
                        &mut m.studio_light_overrides
                    };
                    map.shift_remove(&token_id);
                });
            }
            Event::UpdateStudioModes(modes) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.studio_modes = modes;
                });
            }
            Event::UpdateToneSchedule(sched) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    if let Some(norm) = twilight_theme::normalize_theme_tone_schedule(sched) {
                        m.studio_tone_schedule = norm;
                    }
                });
            }
            Event::UpdateWindowInheritance(inh) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.studio_window_inheritance = inh;
                });
            }
            Event::UpdateWindowDefaults(defs) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.studio_window_defaults = defs;
                });
            }
            Event::SearchIcons(q) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.studio_icon_search = q;
                }
            }
            Event::PickIconAsset(slot) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let target_profile_dir = self
                    .shared
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.appearance_workspace
                            .selected_preset_id
                            .strip_prefix("profile:")
                            .map(sanitize_id)
                    })
                    .unwrap_or_else(|| "_staging".into());
                let data_dir = rt.app().paths().data_dir.clone();
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择自定义图标 (.png / .webp / .jpg)".into()),
                });
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let res =
                            std::fs::read(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|bytes| {
                                    let ext =
                                        path.extension().and_then(|s| s.to_str()).unwrap_or("");
                                    stage_icon_asset_bytes(
                                        &data_dir,
                                        &target_profile_dir,
                                        ext,
                                        &bytes,
                                    )
                                });
                        push_event(
                            &q,
                            AppEvent::AppearanceDomainEvent(Event::IconAssetPicked(slot, res)),
                        );
                    }
                })
                .detach();
            }
            Event::IconAssetPicked(slot, Ok(asset_ref)) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let asset_id = asset_ref.id.clone();
                    if m.selected_profile.is_none() {
                        let base_id = m
                            .selected_preset_id
                            .strip_prefix("profile:")
                            .map(str::to_string)
                            .or_else(|| {
                                resolve_builtin_preset_from_key(&m.selected_preset_id)
                                    .map(|p| p.id.clone())
                            })
                            .unwrap_or_else(|| {
                                m.selected_preset_id
                                    .strip_prefix("preset:")
                                    .unwrap_or(&m.selected_preset_id)
                                    .to_string()
                            });
                        m.selected_profile =
                            Some(build_editable_profile_from_model(m, Some(&base_id), None));
                    }
                    if let Some(ref mut prof) = m.selected_profile {
                        let list = prof.assets.get_or_insert_with(Vec::new);
                        list.retain(|a| a.id != asset_ref.id);
                        list.push(asset_ref);
                    }
                    m.studio_icon_bindings.insert(slot, asset_id);
                    m.source_notice = "已绑定自定义图标资源".into();
                    m.source_error.clear();
                });
            }
            Event::IconAssetPicked(_, Err(err)) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("导入图标失败: {err}");
                }
            }
            Event::ClearIconAsset(slot) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.studio_icon_bindings.shift_remove(&slot);
                });
            }
            Event::ImportWoff2Font(slot_key) => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择字体文件 (.woff2 / .ttf / .otf)".into()),
                });
                let data_dir = self
                    .runtime
                    .as_ref()
                    .map(|rt| rt.app().paths().data_dir.clone())
                    .unwrap_or_else(std::env::temp_dir);
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let res =
                            std::fs::read(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|bytes| {
                                    let ext = path
                                        .extension()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or("woff2")
                                        .to_ascii_lowercase();
                                    let valid = match ext.as_str() {
                                        "woff2" => twilight_theme::is_valid_woff2_container(&bytes),
                                        "ttf" | "otf" => is_valid_sfnt_font(&bytes),
                                        _ => false,
                                    };
                                    if !valid {
                                        return Err(
                                            "文件不是有效的 WOFF2 / TrueType / OpenType 字体容器"
                                                .into(),
                                        );
                                    }
                                    let fonts_dir = data_dir.join("theme-assets").join("fonts");
                                    std::fs::create_dir_all(&fonts_dir)
                                        .map_err(|e| e.to_string())?;
                                    let stem = path
                                        .file_stem()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or("custom-font");
                                    let target =
                                        fonts_dir.join(format!("{}.{ext}", sanitize_id(stem)));
                                    std::fs::write(&target, &bytes).map_err(|e| e.to_string())?;
                                    Ok((stem.to_string(), target))
                                });
                        push_event(
                            &q,
                            AppEvent::AppearanceDomainEvent(Event::Woff2FontImported(
                                slot_key, res,
                            )),
                        );
                    }
                })
                .detach();
            }
            Event::Woff2FontImported(slot_key, Ok((font_name, saved_path))) => {
                let mut reg_warning = None;
                match std::fs::read(&saved_path) {
                    Ok(bytes) => {
                        if let Err(err) = cx
                            .text_system()
                            .add_fonts(vec![std::borrow::Cow::Owned(bytes)])
                        {
                            reg_warning = Some(format!(
                                "字体已保存，但当前 DirectWrite 未直接加载该容器（建议使用 TTF/OTF）: {err}"
                            ));
                        }
                    }
                    Err(err) => {
                        reg_warning = Some(format!("读取已保存字体失败: {err}"));
                    }
                }
                let updated_fonts = cx.text_system().all_font_names();
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let token_id = match slot_key.as_str() {
                        "display" => "typography.display",
                        "rounded" => "typography.rounded",
                        _ => "typography.sans",
                    };
                    let map = if m.tone == ThemeTone::Dark {
                        &mut m.studio_dark_overrides
                    } else {
                        &mut m.studio_light_overrides
                    };
                    map.insert(token_id.into(), format!("'{font_name}', sans-serif"));
                    m.installed_fonts = updated_fonts.clone();
                    if let Some(w) = reg_warning {
                        m.source_notice = w;
                    } else {
                        m.source_notice = format!("已导入并注册字体: {font_name}");
                    }
                });
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.installed_fonts = updated_fonts;
                }
            }
            Event::Woff2FontImported(_, Err(err)) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("导入字体失败: {err}");
                }
            }
            Event::WorkshopSelectSimpleGroup(grp) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.workshop.active_simple_group = grp;
                }
            }
            Event::WorkshopUpdateMeta(name, author, version, desc) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.workshop.project.name = name;
                    m.workshop.project.author = author;
                    m.workshop.project.version = version;
                    m.workshop.project.description = desc;
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopMetaField(field,value) => self.update_workshop_meta_field(field,value,cx),
            Event::WorkshopSelectLayer(lid) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.workshop.selected_layer_id = lid;
                }
            }
            Event::WorkshopUpdateLayer(tone, surf, layer) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let layers_wrap = m
                        .workshop
                        .project
                        .layers
                        .get_or_insert_with(Default::default);
                    let list = layers_wrap.for_tone_mut(tone).entry(surf).or_default();
                    if let Some(slot) = list.iter_mut().find(|l| l.id == layer.id) {
                        *slot = layer;
                    } else {
                        list.push(layer);
                    }
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopDeleteLayer(tone, surf, lid) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    if let Some(ref mut layers_wrap) = m.workshop.project.layers
                        && let Some(list) = layers_wrap.for_tone_mut(tone).get_mut(&surf)
                    {
                        list.retain(|l| l.id != lid);
                    }
                    if m.workshop.selected_layer_id.as_deref() == Some(lid.as_str()) {
                        m.workshop.selected_layer_id = None;
                    }
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopSetLayoutPreset(preset_key) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let mut layout = default_shell_layout();
                    match preset_key.as_str() {
                        "right-nav" => {
                            layout.desktop.columns =
                                vec![ThemeShellTrackId::Fill, ThemeShellTrackId::Standard];
                            layout.desktop.areas[1] = vec![
                                ThemeShellGridArea::Slot(twilight_theme::ThemeShellSlotId::Content),
                                ThemeShellGridArea::Slot(
                                    twilight_theme::ThemeShellSlotId::Navigation,
                                ),
                            ];
                        }
                        "top-player" => {
                            layout.desktop.areas[0] = vec![
                                ThemeShellGridArea::Slot(
                                    twilight_theme::ThemeShellSlotId::TitleBar,
                                ),
                                ThemeShellGridArea::Slot(
                                    twilight_theme::ThemeShellSlotId::PlayerBar,
                                ),
                            ];
                            layout.desktop.areas[2] = vec![
                                ThemeShellGridArea::Slot(
                                    twilight_theme::ThemeShellSlotId::Navigation,
                                ),
                                ThemeShellGridArea::Slot(twilight_theme::ThemeShellSlotId::Content),
                            ];
                        }
                        "minimal" => {
                            layout.navigation = Some(ThemeShellNavigationMode::Hidden);
                        }
                        _ => {}
                    }
                    m.workshop.project.layout = Some(Some(layout));
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopSetCss(css) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.workshop.project.css = css;
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopSetValue(tone, ctrl_id, val) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.workshop
                        .project
                        .values
                        .for_tone_mut(tone)
                        .insert(ctrl_id, val);
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopParameterContinuous=>self.appearance_domain.parameter_history.continuous(),
            Event::WorkshopParameterGesture(phase)=>self.workshop_parameter_gesture(&phase,cx),
            Event::WorkshopContextColor(value) => {
                if let Ok(mut g) = self.shared.lock() {g.appearance_workspace.workshop_context_color = value;}
            }
            Event::WorkshopPickImage(tone, key) => {
                self.pick_workshop_asset(ThemeAssetType::Image, Some((tone, key)), cx);
            }
            Event::WorkshopBoundAssetPicked(project, tone, key, result) => {
                self.accept_workshop_bound_asset(&project, tone, &key, result, cx);
            }
            Event::WorkshopColorPicked(project, tone, key, previous, result) => {
                self.accept_workshop_color(&project, tone, &key, &previous, result, cx);
            }
            Event::WorkshopPickAsset(asset_type) => {
                self.pick_workshop_asset(asset_type, None, cx);
            }
            Event::WorkshopAssetPicked(Ok(asset)) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    let list = m.workshop.project.assets.get_or_insert_with(Vec::new);
                    list.push(asset);
                    m.workshop.recompute_diagnostics();
                    m.source_notice = "已添加工坊内嵌素材".into();
                });
            }
            Event::WorkshopAssetPicked(Err(err)) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("添加工坊素材失败: {err}");
                }
            }
            Event::WorkshopRemoveAsset(aid) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    if let Some(ref mut assets) = m.workshop.project.assets {
                        assets.retain(|a| a.id != aid);
                    }
                    m.workshop.recompute_diagnostics();
                });
            }
            Event::WorkshopToggleLivePreview(en) => {
                if en && self.block_workshop_candidate_finish(cx) { return; }
                if let Ok(mut g) = self.shared.lock() {
                    let m=&mut g.appearance_workspace;
                    if en && !m.workshop.can_finish() {
                        m.source_error="请先修复检测中的错误，再整窗试用".into();
                    } else {
                        m.workshop_live_preview=en;
                        m.workshop_tool=None;
                        m.source_error.clear();
                    }

                }
                self.sync_active_theme_from_workspace(cx);
            }
            Event::WorkshopTool(tool) => {
                if tool.is_some() && !self.in_advanced_workshop() {
                    self.transfer_appearance_to_advanced(cx);
                }
                if self.in_advanced_workshop()
                    && let Ok(mut shared) = self.shared.lock()
                {
                    let m = &mut shared.appearance_workspace;
                    m.workshop_tool = tool;
                    m.open_dropdown = None;
                    if let Some(group)=tool.and_then(|tool|twilight_ui::workspaces::appearance_workspace::workshop_context_data::tool_group(tool,m.active_part)) {
                        m.workshop.active_simple_group = group.into();
                    }
                }
            }
            Event::WorkshopCanvasEditing(value) => {if let Ok(mut g)=self.shared.lock(){g.appearance_workspace.workshop_canvas_editing=value;} }
            Event::WorkshopWidth(width) => {
                if matches!(width, 640 | 760 | 1180 | 1600)
                    && let Ok(mut g) = self.shared.lock()
                {
                    g.appearance_workspace.workshop_width = width;
                }
            }
            Event::WorkshopReplaceProject(project) => {
                if self
                    .shared
                    .lock()
                    .is_ok_and(|g| g.appearance_workspace.workshop.project.id == project.id)
                {
                    self.mutate_appearance_with_undo(cx, |m, _| {
                        m.workshop.project = *project;
                        m.workshop.recompute_diagnostics();
                    });
                }
            }
            Event::WorkshopCopyProject(project, tone) => {
                self.copy_workshop_parameter_project(*project, tone, cx);
            }
            Event::WorkshopSaveDraft(generation) => {
                if self.in_advanced_workshop()
                    && self.appearance_domain.workshop_save_generation == generation
                {
                    self.persist_workshop_draft(cx);
                }
            }
            Event::WorkshopSaveNow => {
                self.persist_workshop_draft(cx);
            }
            Event::WorkshopDuplicate => self.duplicate_workshop_project(cx),
            Event::WorkshopDelete => self.request_workshop_delete(cx),
            Event::WorkshopConfirmDelete(confirm) => self.resolve_workshop_delete(confirm, cx),
            Event::WorkshopRestoreApplied => self.restore_applied_workshop_project(cx),
            Event::WorkshopUpdateBase => self.check_workshop_base(cx),
            Event::WorkshopBaseLoaded(project, generation, result) => self.accept_workshop_base(&project,generation,result,cx),
            Event::WorkshopAdoptBase => self.adopt_workshop_base(cx),
            Event::WorkshopCancelBase => self.cancel_workshop_base(cx),
            Event::WorkshopApply => self.persist_workspace_to_runtime(cx),
            Event::WorkshopPackageInstalled(result) => self.accept_workshop_install(result, cx),
            Event::WorkshopPackageRemoved(id, result) => self.accept_workshop_removal(&id, result, cx),
            Event::WorkshopUninstall => self.uninstall_workshop_package(cx),
            Event::WorkshopExportProject => {
                if !self.persist_workshop_draft(cx){return;}
                let proj_opt = self
                    .shared
                    .lock()
                    .ok()
                    .map(|g| g.appearance_workspace.workshop.project.clone());
                if let Some(proj) = proj_opt {
                    match serde_json::to_vec_pretty(&proj) {
                        Ok(bytes) => {
                            self.prompt_appearance_export(&proj.name, "teworkshop", bytes, cx)
                        }
                        Err(e) => self.handle_appearance_domain_event(
                            Event::ExportFinished(Err(e.to_string())),
                            cx,
                        ),
                    }
                }
            }
            Event::SettingsCommand(cmd) => self.handle_appearance_settings_command(cmd, cx),
        }
    }

    fn handle_appearance_settings_command(
        &mut self,
        cmd: AppearanceSettingsCommand,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            AppearanceSettingsCommand::OpenThemeStudio => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.active_tab = AppearanceWorkspaceTab::Studio;
                    g.appearance_workspace.active_part = AppearancePartId::AppearanceTheme;
                }
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            }
            AppearanceSettingsCommand::OpenBackgroundCustomizer => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.active_tab = AppearanceWorkspaceTab::Adjust;
                    g.appearance_workspace.active_part = AppearancePartId::Background;
                    g.appearance_workspace.background_customizer_open = true;
                    sync_background_customizer_from_draft(&mut g.appearance_workspace);
                }
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            }
            AppearanceSettingsCommand::ToggleExperienceMenu(open) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.experience_menu_open = open;
                }
            }
            AppearanceSettingsCommand::ToggleMotionMenu(open) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.motion_menu_open = open;
                }
            }
            AppearanceSettingsCommand::ToggleFontMenu(open) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.font_menu_open = open;
                }
            }
            AppearanceSettingsCommand::ToggleRenderingMenu(open) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.rendering_menu_open = open;
                }
            }
            AppearanceSettingsCommand::ToggleDensityMenu(open) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.density_menu_open = open;
                }
            }
            AppearanceSettingsCommand::ToggleAccentDisclosure => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.accent_disclosure_open =
                        !g.settings_workspace.appearance.accent_disclosure_open;
                }
            }
            AppearanceSettingsCommand::ToggleTransparencyDisclosure => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.transparency_disclosure_open =
                        !g.settings_workspace.appearance.transparency_disclosure_open;
                }
            }
            AppearanceSettingsCommand::SetThemeMode(mode_str) => {
                let mode = match mode_str.as_str() {
                    "pureWhite" | "light" => ThemeMode::Light,
                    "dark" => ThemeMode::Dark,
                    _ => ThemeMode::System,
                };
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| s.theme = mode);
                }
                let menu_open = self.shell.read(cx).model.menu_open;
                self.apply_theme_and_menu(self.preset_id, mode, menu_open, cx);
                self.refresh_settings_projection();
            }
            AppearanceSettingsCommand::SetStartupExperience(val) => {
                if let Some(rt) = &self.runtime {
                    let next = if val.trim().is_empty() {
                        None
                    } else if let Some((plugin_id, exp_id)) = val.split_once(':') {
                        Some(twilight_core::settings::StartupExperienceSelection {
                            plugin_id: plugin_id.into(),
                            experience_id: exp_id.into(),
                        })
                    } else {
                        None
                    };
                    let _ = rt.app().update_settings(|s| s.startup_experience = next);
                }
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.experience_menu_open = false;
                }
                self.refresh_settings_projection();
            }
            AppearanceSettingsCommand::SetMotionPreference(val) => {
                let pref = match val.as_str() {
                    "full" => twilight_core::MotionPreference::Full,
                    "reduced" => twilight_core::MotionPreference::Reduced,
                    "off" => twilight_core::MotionPreference::Off,
                    _ => twilight_core::MotionPreference::System,
                };
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| s.motion_preference = pref);
                }
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.motion_menu_open = false;
                }
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetLightAccent(hex) => {
                let norm = normalize_app_accent_color(Some(&hex), "blue");
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| {
                        s.light_accent_color = norm.clone();
                        s.accent_color = norm.clone();
                    });
                }
                ActiveThemeState::update_global(cx, |theme| {
                    let dark_acc = theme
                        .preference_accents
                        .as_ref()
                        .map(|a| a[1].clone())
                        .unwrap_or_else(|| "blue".into());
                    theme.preference_accents = Some([norm, dark_acc]);
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetDarkAccent(hex) => {
                let norm = normalize_app_accent_color(Some(&hex), "blue");
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| {
                        s.dark_accent_color = norm.clone();
                        s.accent_color = norm.clone();
                    });
                }
                ActiveThemeState::update_global(cx, |theme| {
                    let light_acc = theme
                        .preference_accents
                        .as_ref()
                        .map(|a| a[0].clone())
                        .unwrap_or_else(|| "blue".into());
                    theme.preference_accents = Some([light_acc, norm]);
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetWindowSurfaceOpacity(v) => {
                let clamped = v.round().clamp(20.0, 100.0) as u32;
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| {
                        s.window_transparency_effect.surface_opacity = clamped;
                    });
                }
                ActiveThemeState::update_global(cx, |theme| {
                    theme.window_transparency.surface_opacity = clamped as f32;
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetWindowSurfaceBlur(v) => {
                let clamped = v.round().clamp(0.0, 60.0) as u32;
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| {
                        s.window_transparency_effect.surface_blur = clamped;
                    });
                }
                ActiveThemeState::update_global(cx, |theme| {
                    theme.window_transparency.surface_blur = clamped as f32;
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetWindowCardOpacity(v) => {
                let clamped = v.round().clamp(0.0, 100.0) as u32;
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| {
                        s.window_transparency_effect.card_opacity = clamped;
                    });
                }
                ActiveThemeState::update_global(cx, |theme| {
                    theme.window_transparency.card_opacity = clamped as f32;
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetWindowCardBlur(v) => {
                let clamped = v.round().clamp(0.0, 60.0) as u32;
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| {
                        s.window_transparency_effect.card_blur = clamped;
                    });
                }
                ActiveThemeState::update_global(cx, |theme| {
                    theme.window_transparency.card_blur = clamped as f32;
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetFontFamily(fam) => {
                let norm = normalize_app_font_family(Some(&fam));
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| s.font_family = norm.clone());
                }
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.font_menu_open = false;
                    g.appearance_workspace.font_family = norm.clone();
                }
                ActiveThemeState::update_global(cx, |theme| {
                    let rend = theme.font_rendering;
                    theme.set_font_settings(norm, rend);
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetFontRendering(val) => {
                let rend = match val.as_str() {
                    "crisp" => AppFontRendering::Crisp,
                    "smooth" => AppFontRendering::Smooth,
                    _ => AppFontRendering::Auto,
                };
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| s.font_rendering = rend);
                }
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.rendering_menu_open = false;
                    g.appearance_workspace.font_rendering = rend;
                }
                ActiveThemeState::update_global(cx, |theme| {
                    let fam = theme.font_family.clone();
                    theme.set_font_settings(fam, rend);
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
            AppearanceSettingsCommand::SetUiDensity(val) => {
                let (dens, dens_mode) = match val.as_str() {
                    "compact" => (twilight_core::UiDensity::Compact, UiDensityMode::Compact),
                    "comfortable" => (
                        twilight_core::UiDensity::Comfortable,
                        UiDensityMode::Comfortable,
                    ),
                    _ => (twilight_core::UiDensity::Standard, UiDensityMode::Standard),
                };
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().update_settings(|s| s.ui_density = dens);
                }
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.appearance.density_menu_open = false;
                    g.appearance_workspace.ui_density = val;
                }
                ActiveThemeState::update_global(cx, |theme| {
                    theme.set_ui_density(dens_mode);
                });
                self.refresh_settings_projection();
                self.sync_shell_chrome(cx);
            }
        }
    }

    pub(super) fn dispatch_appearance_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::BarEdited(staged) => {
                if let Ok(mut g) = self.shared.lock() {
                    if !staged && !g.draft_bar.read(cx).dirty() {
                        g.draft_bar.update(cx, |b, cx| {
                            b.reload();
                            cx.notify();
                        });
                    }
                    let b = g.draft_bar.read(cx);
                    g.bar_preview = b.value.clone();
                    if staged {
                        g.appearance_workspace.dirty = b.dirty()
                            || self
                                .appearance_domain
                                .draft_differs(&g.appearance_workspace);
                        g.appearance_workspace.can_undo =
                            b.can_undo() || !self.appearance_domain.undo_stack.is_empty();
                        g.appearance_workspace.can_redo =
                            b.can_redo() || !self.appearance_domain.redo_stack.is_empty();
                    }
                }
                if !staged {
                    self.sync_shell_chrome(cx);
                }
                self.save_appearance_recovery(cx);
            }
            AppEvent::BarDiscard => {
                self.discard_appearance_draft(cx);
                push_event(&self.event_queue, AppEvent::BarEdited(true));
            }
            AppEvent::AppearanceTab(tab) => {
                if tab != AppearanceWorkspaceTab::Workshop
                    && self.in_advanced_workshop()
                    && !self.persist_workshop_draft(cx)
                {
                    return;
                }
                if tab == AppearanceWorkspaceTab::Workshop
                    && self.shared.lock().is_ok_and(|g| {
                        g.appearance_workspace.active_tab != AppearanceWorkspaceTab::Workshop
                    })
                {
                    self.transfer_appearance_to_advanced(cx);
                    return;
                }
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.active_tab = tab;
                    if tab == AppearanceWorkspaceTab::Adjust {
                        g.appearance_workspace.active_part = AppearancePartId::Overview;
                    } else if g.appearance_workspace.active_part == AppearancePartId::Overview {
                        g.appearance_workspace.active_part = AppearancePartId::AppearanceTheme;
                    }
                }
                self.sync_shell_chrome(cx);
            }
            AppEvent::AppearanceTone(tone) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.tone = tone;
                    sync_background_customizer_from_draft(&mut g.appearance_workspace);
                    recompute_contrast_and_summaries(
                        &mut g.appearance_workspace,
                        &self.appearance_domain,
                    );
                }
                self.save_appearance_recovery(cx);
                cx.notify();
            }
            AppEvent::AppearancePreset(id) => {
                self.handle_appearance_domain_event(Event::SelectSource(id), cx);
            }
            AppEvent::AppearancePart(part) => {
                let part = part.canonical();
                if let Ok(mut g) = self.shared.lock() {
                    if g.appearance_workspace.active_part != part {
                        g.draft_bar.update(cx, |v, cx| {
                            v.select_part();
                            cx.notify();
                        });
                    }
                    g.appearance_workspace.active_part = part;
                    g.appearance_workspace.open_dropdown = None;
                    if g.appearance_workspace.active_tab == AppearanceWorkspaceTab::Workshop {
                        let m = &mut g.appearance_workspace;
                        m.workshop_part_focus = part != AppearancePartId::Overview;
                        m.workshop_context_visible = part != AppearancePartId::Overview;
                        m.workshop_tool = None;
                        m.workshop.active_simple_group = twilight_ui::workspaces::appearance_workspace::workshop_context_data::context_group(part).into();
                        let options = twilight_ui::workspaces::appearance_workspace::workshop_context_data::color_options(&m.workshop.project,part,m.tone,"local");
                        m.workshop_context_color = twilight_ui::workspaces::appearance_workspace::workshop_context_data::selected_color(&options,&m.workshop_context_color);
                    }
                    if part == AppearancePartId::Navigation {
                        g.appearance_workspace.preview_navigation_expanded = true;
                    }
                    g.appearance_workspace.studio_domain = match part {
                        AppearancePartId::Navigation => ThemeStudioDomain::Navigation,
                        AppearancePartId::GlobalFont => ThemeStudioDomain::Typography,
                        AppearancePartId::PlayerBar | AppearancePartId::PlayerPage => {
                            ThemeStudioDomain::Player
                        }
                        AppearancePartId::AppearanceTheme => ThemeStudioDomain::Personalization,
                        AppearancePartId::Card => ThemeStudioDomain::Library,
                        AppearancePartId::Overview => ThemeStudioDomain::Presets,
                        _ => ThemeStudioDomain::Shell,
                    };
                    if let Some(scope) = part.meta().layer_scope {
                        g.appearance_workspace.active_layer_scope = scope;
                    }
                }
            }
            AppEvent::AppearanceDomain(dom) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.studio_domain = dom;
                }
            }
            AppEvent::AppearanceCoverAccent(en) => {
                self.mutate_appearance_with_undo(cx, |m, _| {
                    m.cover_accent_enabled = en;
                });
            }
            AppEvent::AppearanceCamera(cam) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.camera = cam.clamp();
                }
                self.sync_shell_chrome(cx);
            }
            AppEvent::AppearanceUndo => {
                self.workshop_parameter_gesture("cancel",cx);
                self.appearance_domain.parameter_history.clear_input();
                // An undo during a pointer gesture first discards its transient layer.
                if let Ok(mut g)=self.shared.lock() && g.appearance_workspace.active_tab==AppearanceWorkspaceTab::Workshop{
                    let epoch=&mut g.appearance_workspace.workshop_history_epoch;*epoch=epoch.wrapping_add(1);
                }
                if let Ok(g) = self.shared.lock()
                    && g.draft_bar.read(cx).can_undo()
                {
                    g.draft_bar.update(cx, |b, cx| {
                        b.undo();
                        cx.notify();
                    });
                    push_event(&self.event_queue, AppEvent::BarEdited(true));
                    return;
                }
                if let Some(prev) = self.appearance_domain.undo_stack.pop() {
                    if let Ok(mut g) = self.shared.lock() {
                        let cur = DomainState::capture_snapshot(&g.appearance_workspace);
                        if self.appearance_domain.redo_stack.len() >= MAX_UNDO_HISTORY {
                            self.appearance_domain.redo_stack.remove(0);
                        }
                        self.appearance_domain.redo_stack.push(cur);
                        DomainState::apply_snapshot(&prev, &mut g.appearance_workspace);
                        g.appearance_workspace.can_undo =
                            !self.appearance_domain.undo_stack.is_empty();
                        g.appearance_workspace.can_redo = true;
                        g.appearance_workspace.dirty = self
                            .appearance_domain
                            .draft_differs(&g.appearance_workspace)
                            || g.draft_bar.read(cx).dirty();
                        recompute_contrast_and_summaries(
                            &mut g.appearance_workspace,
                            &self.appearance_domain,
                        );
                    }
                    self.schedule_workshop_save(cx);
                    self.sync_active_theme_from_workspace(cx);
                }
            }
            AppEvent::AppearanceRedo => {
                self.workshop_parameter_gesture("cancel",cx);
                self.appearance_domain.parameter_history.clear_input();
                // An undo during a pointer gesture first discards its transient layer.
                if let Ok(mut g)=self.shared.lock() && g.appearance_workspace.active_tab==AppearanceWorkspaceTab::Workshop{
                    let epoch=&mut g.appearance_workspace.workshop_history_epoch;*epoch=epoch.wrapping_add(1);
                }
                if let Ok(g) = self.shared.lock()
                    && g.draft_bar.read(cx).can_redo()
                {
                    g.draft_bar.update(cx, |b, cx| {
                        b.redo();
                        cx.notify();
                    });
                    push_event(&self.event_queue, AppEvent::BarEdited(true));
                    return;
                }
                if let Some(next) = self.appearance_domain.redo_stack.pop() {
                    if let Ok(mut g) = self.shared.lock() {
                        let cur = DomainState::capture_snapshot(&g.appearance_workspace);
                        if self.appearance_domain.undo_stack.len() >= MAX_UNDO_HISTORY {
                            self.appearance_domain.undo_stack.remove(0);
                        }
                        self.appearance_domain.undo_stack.push(cur);
                        DomainState::apply_snapshot(&next, &mut g.appearance_workspace);
                        g.appearance_workspace.can_undo = true;
                        g.appearance_workspace.can_redo =
                            !self.appearance_domain.redo_stack.is_empty();
                        g.appearance_workspace.dirty = self
                            .appearance_domain
                            .draft_differs(&g.appearance_workspace)
                            || g.draft_bar.read(cx).dirty();
                        recompute_contrast_and_summaries(
                            &mut g.appearance_workspace,
                            &self.appearance_domain,
                        );
                    }
                    self.schedule_workshop_save(cx);
                    self.sync_active_theme_from_workspace(cx);
                }
            }
            AppEvent::AppearanceSave => self.persist_workspace_to_runtime(cx),
            _ => {}
        }
    }

    pub(super) fn handle_appearance_dock_action(
        &mut self,
        action_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action_id {
            "toggle-preview-tone" => {
                let tone = self
                    .shared
                    .lock()
                    .map(|g| g.appearance_workspace.tone)
                    .unwrap_or(ThemeTone::Dark);
                let next = if tone == ThemeTone::PureWhite {
                    ThemeTone::Dark
                } else {
                    ThemeTone::PureWhite
                };
                self.dispatch_appearance_event(AppEvent::AppearanceTone(next), cx);
            }
            "toggle-3d-preview" => {
                if let Ok(mut g) = self.shared.lock() {
                    let next = !g.appearance_workspace.camera.exploded_3d;
                    g.appearance_workspace.camera.exploded_3d = next;
                }
                self.sync_shell_chrome(cx);
            }
            "reset-preview" => {
                self.dispatch_appearance_event(AppEvent::AppearancePart(AppearancePartId::Overview), cx);
                self.sync_shell_chrome(cx);
            }
            "theme-undo" => self.dispatch_app_event(AppEvent::AppearanceUndo, window, cx),
            "theme-redo" => self.dispatch_app_event(AppEvent::AppearanceRedo, window, cx),
            "appearance-end-workshop-trial"=>self.handle_appearance_domain_event(Event::WorkshopToggleLivePreview(false),cx),
            "theme-apply" => self.dispatch_app_event(AppEvent::AppearanceSave, window, cx),
            _ => {}
        }
    }
}

fn domain_cb<F>(eq: &SharedEventQueue, f: F) -> std::rc::Rc<dyn Fn(&mut Window, &mut App)>
where
    F: Fn() -> Event + 'static,
{
    let q = eq.clone();
    std::rc::Rc::new(move |_, _| push_event(&q, AppEvent::AppearanceDomainEvent(f())))
}

fn domain_cb1<T, F>(eq: &SharedEventQueue, f: F) -> std::rc::Rc<dyn Fn(T, &mut Window, &mut App)>
where
    F: Fn(T) -> Event + 'static,
{
    let q = eq.clone();
    std::rc::Rc::new(move |arg, _, _| push_event(&q, AppEvent::AppearanceDomainEvent(f(arg))))
}

fn domain_cb2<A, B, F>(
    eq: &SharedEventQueue,
    f: F,
) -> std::rc::Rc<dyn Fn(A, B, &mut Window, &mut App)>
where
    F: Fn(A, B) -> Event + 'static,
{
    let q = eq.clone();
    std::rc::Rc::new(move |a, b, _, _| push_event(&q, AppEvent::AppearanceDomainEvent(f(a, b))))
}

fn domain_cb3<A, B, C, F>(
    eq: &SharedEventQueue,
    f: F,
) -> std::rc::Rc<dyn Fn(A, B, C, &mut Window, &mut App)>
where
    F: Fn(A, B, C) -> Event + 'static,
{
    let q = eq.clone();
    std::rc::Rc::new(move |a, b, c, _, _| {
        push_event(&q, AppEvent::AppearanceDomainEvent(f(a, b, c)))
    })
}

fn domain_cb4<A, B, C, D, F>(
    eq: &SharedEventQueue,
    f: F,
) -> std::rc::Rc<dyn Fn(A, B, C, D, &mut Window, &mut App)>
where
    F: Fn(A, B, C, D) -> Event + 'static,
{
    let q = eq.clone();
    std::rc::Rc::new(move |a, b, c, d, _, _| {
        push_event(&q, AppEvent::AppearanceDomainEvent(f(a, b, c, d)))
    })
}

/// The Adjustment preview uses the live routed page and its real player, behind this strip.
pub(super) fn full_preview_toolbar(queue:SharedEventQueue)->AnyElement{
    camera_toolbar::Toolbar(queue).into_any_element()
}
#[path="appearance_controller/camera_toolbar.rs"] mod camera_toolbar;

pub(super) fn render_appearance_workspace(
    model: &AppearanceWorkspaceModel,
    eq: SharedEventQueue,
    editor: gpui::AnyView,
    bar: &bar_preferences::EditorValue,
    shell: &ShellViewModel,
) -> AnyElement {
    let q_tab = eq.clone();
    let q_tone = eq.clone();
    let q_part = eq.clone();
    let q_dom = eq.clone();
    let q_cov = eq.clone();
    let q_cam = eq.clone();
    let q_undo = eq.clone();
    let q_redo = eq.clone();
    let q_save = eq.clone();
    let q_drop = eq.clone();

    let background_actions = BackgroundCustomizerActions {
        on_select_page: Some(domain_cb1(&eq, Event::BgSelectPage)),
        on_update: Some(domain_cb1(&eq, Event::BgUpdate)),
        on_pick_image: Some(domain_cb(&eq, || Event::BgPickImage)),
        on_apply_recipe: Some(domain_cb1(&eq, Event::BgApplyRecipe)),
        on_reset: Some(domain_cb(&eq, || Event::BgReset)),
        on_close: Some(domain_cb(&eq, || Event::BgClose)),
    };

    let actions = AppearanceWorkspaceActions {
        on_select_tab: Some(std::rc::Rc::new(move |tab, _, _| {
            push_event(&q_tab, AppEvent::AppearanceTab(tab));
        })),
        on_set_tone: Some(std::rc::Rc::new(move |t, _, _| {
            push_event(&q_tone, AppEvent::AppearanceTone(t));
        })),
        on_select_part: Some(std::rc::Rc::new(move |part, _, _| {
            push_event(&q_part, AppEvent::AppearancePart(part));
        })),
        on_select_domain: Some(std::rc::Rc::new(move |dom, _, _| {
            push_event(&q_dom, AppEvent::AppearanceDomain(dom));
        })),
        on_select_preview_surface: Some(domain_cb1(&eq, Event::SelectPreviewSurface)),
        on_resolve_source_switch: Some(domain_cb1(&eq, Event::ResolveSourceSwitch)),
        on_resolve_leave: Some(domain_cb1(&eq, Event::ResolveLeave)),
        on_select_preset: Some(domain_cb1(&eq, Event::SelectSource)),
        on_toggle_cover_accent: Some(std::rc::Rc::new(move |en, _, _| {
            push_event(&q_cov, AppEvent::AppearanceCoverAccent(en));
        })),
        on_fix_contrast: Some(domain_cb1(&eq, Event::FixContrast)),
        on_update_camera: Some(std::rc::Rc::new(move |cam, _, _| {
            push_event(&q_cam, AppEvent::AppearanceCamera(cam));
        })),
        on_select_layer_scope: Some(domain_cb1(&eq, Event::SelectLayerScope)),
        on_update_material_mode: Some(domain_cb2(&eq, Event::UpdateMaterialMode)),
        on_update_liquid_glass: Some(domain_cb1(&eq, Event::UpdateLiquidGlass)),
        on_search_tokens: Some(domain_cb1(&eq, Event::SearchTokens)),
        on_workshop_mode: Some(domain_cb1(&eq, Event::WorkshopMode)),
        on_workshop_template: Some(domain_cb1(&eq, Event::WorkshopTemplate)),
        on_workshop_select_surface: Some(domain_cb1(&eq, Event::WorkshopSelectSurface)),
        on_workshop_add_layer: Some(domain_cb1(&eq, Event::WorkshopAddLayer)),
        on_workshop_move_layer: Some(domain_cb1(&eq, Event::WorkshopMoveLayer)),
        on_workshop_toggle_layer: Some(domain_cb1(&eq, Event::WorkshopToggleLayer)),
        on_workshop_grid_brush: Some(domain_cb1(&eq, Event::WorkshopGridBrush)),
        on_workshop_paint_cell: Some(domain_cb2(&eq, Event::WorkshopPaintCell)),
        on_workshop_nav_mode: Some(domain_cb1(&eq, Event::WorkshopNavMode)),
        on_workshop_track: Some(domain_cb3(&eq, Event::WorkshopTrack)),
        on_workshop_locate_css: Some(domain_cb2(&eq,Event::WorkshopLocateCss)),
        on_workshop_repair: Some(domain_cb1(&eq, Event::WorkshopRepair)),
        on_workshop_import: Some(domain_cb(&eq, || Event::WorkshopImport)),
        on_workshop_export_tep: Some(domain_cb(&eq, || Event::WorkshopExportTep)),
        on_toggle_dropdown: Some(domain_cb1(&eq, Event::ToggleDropdown)),
        on_undo: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_undo, AppEvent::AppearanceUndo);
        })),
        on_redo: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_redo, AppEvent::AppearanceRedo);
        })),
        on_save: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_save, AppEvent::AppearanceSave);
        })),
        on_discard: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_drop, AppEvent::BarDiscard);
        })),
        on_toggle_full_preview: Some(domain_cb1(&eq, Event::ToggleFullPreview)),
        on_toggle_preview_navigation: Some(domain_cb1(&eq, Event::TogglePreviewNavigation)),
        on_select_player_target: Some(domain_cb1(&eq, Event::SelectPlayerTarget)),
        on_reset_category: Some(domain_cb(&eq, || Event::ResetCategory)),
        on_import_theme: Some(domain_cb(&eq, || Event::ImportTheme)),
        on_export_tetheme: Some(domain_cb(&eq, || Event::ExportTetheme)),
        on_create_profile: Some(domain_cb1(&eq, Event::CreateProfile)),
        on_duplicate_profile: Some(domain_cb(&eq, || Event::DuplicateProfile)),
        on_delete_profile: Some(domain_cb1(&eq, Event::DeleteProfile)),
        on_rename_profile: Some(domain_cb2(&eq, Event::RenameProfile)),
        on_restore_history: Some(domain_cb1(&eq, Event::RestoreHistory)),
        on_set_surface_material: Some(domain_cb1(&eq, Event::SetSurfaceMaterial)),
        on_update_card_appearance: Some(domain_cb1(&eq, Event::UpdateCardAppearance)),
        on_update_layer_scope: Some(domain_cb3(&eq, Event::UpdateLayerScope)),
        on_pick_layer_skin: Some(domain_cb2(&eq, Event::PickLayerSkin)),
        on_open_background_customizer: Some(domain_cb1(&eq, Event::OpenBackgroundCustomizer)),
        background_actions,
        on_set_font_settings: Some(domain_cb3(&eq, Event::SetFontSettings)),
        on_set_now_playing_fx: Some(domain_cb3(&eq, Event::SetNowPlayingFx)),
        on_set_contrast_guard_mode: Some(domain_cb1(&eq, Event::SetContrastGuardMode)),
        on_set_token: Some(domain_cb3(&eq, Event::SetToken)),
        on_reset_token: Some(domain_cb2(&eq, Event::ResetToken)),
        on_update_studio_modes: Some(domain_cb1(&eq, Event::UpdateStudioModes)),
        on_update_tone_schedule: Some(domain_cb1(&eq, Event::UpdateToneSchedule)),
        on_update_window_inheritance: Some(domain_cb1(&eq, Event::UpdateWindowInheritance)),
        on_update_window_defaults: Some(domain_cb1(&eq, Event::UpdateWindowDefaults)),
        on_search_icons: Some(domain_cb1(&eq, Event::SearchIcons)),
        on_pick_icon_asset: Some(domain_cb1(&eq, Event::PickIconAsset)),
        on_clear_icon_asset: Some(domain_cb1(&eq, Event::ClearIconAsset)),
        on_import_woff2_font: Some(domain_cb1(&eq, Event::ImportWoff2Font)),
        on_workshop_select_simple_group: Some(domain_cb1(&eq, Event::WorkshopSelectSimpleGroup)),
        on_workshop_update_meta: Some(domain_cb4(&eq, Event::WorkshopUpdateMeta)),
        on_workshop_meta_field: Some(domain_cb2(&eq, Event::WorkshopMetaField)),
        on_workshop_select_layer: Some(domain_cb1(&eq, Event::WorkshopSelectLayer)),
        on_workshop_update_layer: Some(domain_cb3(&eq, Event::WorkshopUpdateLayer)),
        on_workshop_delete_layer: Some(domain_cb3(&eq, Event::WorkshopDeleteLayer)),
        on_workshop_set_layout_preset: Some(domain_cb1(&eq, Event::WorkshopSetLayoutPreset)),
        on_workshop_set_css: Some(domain_cb1(&eq, Event::WorkshopSetCss)),
        on_workshop_set_value: Some(domain_cb3(&eq, Event::WorkshopSetValue)),
        on_workshop_parameter_gesture: Some({let queue=eq.clone();std::rc::Rc::new(move|phase,_,_|{
            push_event(&queue,AppEvent::AppearanceDomainEvent(if phase=="continuous"{Event::WorkshopParameterContinuous}else{Event::WorkshopParameterGesture(phase.into())}));
        })}),
        on_workshop_pick_asset: Some(domain_cb1(&eq, Event::WorkshopPickAsset)),
        on_workshop_context_color: Some(domain_cb1(&eq, Event::WorkshopContextColor)),
        on_workshop_pick_image: Some(domain_cb2(&eq, Event::WorkshopPickImage)),
        on_workshop_pick_color: Some(workshop_context::color_picker(eq.clone(),model.workshop.project.id.clone())),
        on_workshop_remove_asset: Some(domain_cb1(&eq, Event::WorkshopRemoveAsset)),
        on_workshop_toggle_live_preview: Some(domain_cb1(&eq, Event::WorkshopToggleLivePreview)),
        on_workshop_tool: Some(domain_cb1(&eq, Event::WorkshopTool)),
        on_workshop_canvas_editing: Some(domain_cb1(&eq,Event::WorkshopCanvasEditing)),
        on_workshop_width: Some(domain_cb1(&eq, Event::WorkshopWidth)),
        on_workshop_replace_project: Some(domain_cb1(&eq, |p| {
            Event::WorkshopReplaceProject(Box::new(p))
        })),
        on_workshop_copy_project: Some(domain_cb2(&eq, |p, tone| {
            Event::WorkshopCopyProject(Box::new(p), tone)
        })),
        on_workshop_save_project: Some(domain_cb(&eq, || Event::WorkshopSaveNow)),
        on_workshop_duplicate: Some(domain_cb(&eq, || Event::WorkshopDuplicate)),
        on_workshop_delete: Some(domain_cb(&eq, || Event::WorkshopDelete)),
        on_workshop_confirm_delete: Some(domain_cb1(&eq, Event::WorkshopConfirmDelete)),
        on_workshop_restore_applied: Some(domain_cb(&eq, || Event::WorkshopRestoreApplied)),
        on_workshop_update_base: Some(domain_cb(&eq, || Event::WorkshopUpdateBase)),
        on_workshop_adopt_base: Some(domain_cb(&eq, || Event::WorkshopAdoptBase)),
        on_workshop_cancel_base: Some(domain_cb(&eq, || Event::WorkshopCancelBase)),
        on_workshop_apply: Some(domain_cb(&eq, || Event::WorkshopApply)),
        on_workshop_uninstall: Some(domain_cb(&eq, || Event::WorkshopUninstall)),
        on_workshop_export_project: Some(domain_cb(&eq, || Event::WorkshopExportProject)),
        on_set_inner_radius: Some(domain_cb1(&eq, Event::SetInnerRadius)),
    };

    let mut preview = shell.clone();
    bar.apply_shell(&mut preview, shell.player_bar_mode);
    preview.player_bar_materials = Some(bar.materials.clone());
    preview.window.immersive = false;
    preview.window.has_player_bar = true;
    let preview_bar_max_w = if model.full_window_preview {
        if model.camera.exploded_3d {
            700.0
        } else {
            860.0
        }
    } else if model.camera.exploded_3d {
        570.0
    } else {
        660.0
    };
    preview.window.width = (shell.window.width - 140.).clamp(300., preview_bar_max_w);
    preview.window.height = 120.;
    preview.playback.track_id = Some("appearance-preview".into());
    preview.playback.title = "夜空中最亮的星".into();
    preview.playback.artist = "逃跑计划".into();
    preview.playback.cover_url = None;
    preview.playback.duration_sec = 250.;
    preview.playback.position_sec = 83.;
    preview.auto_hide_revealed = true;
    let geometry = twilight_shell::player_bar::resolve_player_bar_geometry(&preview);
    let preview = std::rc::Rc::new(move || {
        twilight_shell::player_bar::render_player_bar(
            &preview,
            &geometry,
            None,
            &Default::default(),
        )
    });
    let native_bar = bar.clone();
    let state_queue = eq.clone();
    let zoom_queue = eq.clone();
    AppearancePageView::new("appearance-workspace", model.clone())
        .bar_inspector(editor, preview)
        .on_workshop_preview_state(move |state, _, _| {
            push_event(&state_queue, AppEvent::AppearanceDomainEvent(Event::WorkshopPreviewState(state)));
        })
        .on_workshop_preview_zoom(move |zoom, _, _| {
            push_event(&zoom_queue, AppEvent::AppearanceDomainEvent(Event::WorkshopPreviewZoom(zoom)));
        })
        .native_preview(std::rc::Rc::new(
            move |model, actions, tools, window, cx| {
                native_preview::render(model, actions, &native_bar, tools, window, cx)
            },
        ))
        .actions(actions)
        .size_full()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_history_caps_at_50_steps_and_redo_clears_on_branch() {
        let mut domain = DomainState::default();
        let mut model = AppearanceWorkspaceModel::default();
        for step in 0..55u32 {
            domain.push_undo(&model);
            model.font_family = format!("font-{step}");
        }
        assert_eq!(domain.undo_stack.len(), MAX_UNDO_HISTORY);
        assert!(domain.redo_stack.is_empty());

        let cur = DomainState::capture_snapshot(&model);
        let prev = domain.undo_stack.pop().expect("latest undo snapshot");
        domain.redo_stack.push(cur);
        DomainState::apply_snapshot(&prev, &mut model);
        assert_eq!(model.font_family, "font-53");
        assert_eq!(domain.redo_stack.len(), 1);

        // New edit clears redo stack
        domain.push_undo(&model);
        model.font_family = "branched".into();
        assert!(domain.redo_stack.is_empty());
    }

    #[test]
    fn theme_library_and_workshop_projects_persist_across_reload() {
        let dir = std::env::temp_dir().join(format!(
            "twilight_m4_app_ctrl_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(dir.join("theme-workshop").join("projects"));

        let mut doc = ThemeLibraryDocument::default();
        let mut test_prof = get_built_in_theme_preset("builtin:twilight-echo-default")
            .expect("builtin preset")
            .clone();
        test_prof.id = "u1".into();
        test_prof.name = "测试主题".into();
        doc.profiles.push(test_prof);
        save_theme_library(&dir, &doc).expect("save theme library");
        let loaded = load_theme_library(&dir);
        assert_eq!(loaded.profiles.len(), 1);
        assert_eq!(loaded.profiles[0].id, "u1");

        let proj = WorkshopProject::new("ws-1", "工坊项目", None);
        let proj_bytes = serde_json::to_vec_pretty(&proj).expect("serialize project");
        std::fs::write(
            dir.join("theme-workshop")
                .join("projects")
                .join("ws-1.json"),
            &proj_bytes,
        )
        .expect("write workshop json");
        std::fs::write(
            dir.join("theme-workshop")
                .join("projects")
                .join("ws-1.applied.json"),
            &proj_bytes,
        )
        .expect("write applied workshop json");

        let (list, applied) = load_workshop_projects(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "ws-1");
        assert_eq!(applied.as_ref().map(|p| p.id.as_str()), Some("ws-1"));
        assert!(build_workshop_runtime_state(&proj, false).is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn minimal_test_png_bytes() -> Vec<u8> {
        vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ]
    }

    fn zip_entry_names(archive: &[u8]) -> Vec<String> {
        assert!(archive.len() >= 22, "archive too short for ZIP EOCD");
        let min_eocd = archive.len().saturating_sub(65_535 + 22);
        let mut cursor = archive.len() - 22;
        let eocd = loop {
            if u32::from_le_bytes(archive[cursor..cursor + 4].try_into().unwrap()) == 0x0605_4b50 {
                break cursor;
            }
            assert!(cursor > min_eocd, "missing ZIP EOCD signature");
            cursor -= 1;
        };
        let total = u16::from_le_bytes(archive[eocd + 10..eocd + 12].try_into().unwrap());
        let mut offset =
            u32::from_le_bytes(archive[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        let mut names = Vec::with_capacity(total as usize);
        for _ in 0..total {
            assert_eq!(
                u32::from_le_bytes(archive[offset..offset + 4].try_into().unwrap()),
                0x0201_4b50,
                "invalid ZIP central directory entry signature"
            );
            let name_len =
                u16::from_le_bytes(archive[offset + 28..offset + 30].try_into().unwrap()) as usize;
            let extra_len =
                u16::from_le_bytes(archive[offset + 30..offset + 32].try_into().unwrap()) as usize;
            let comment_len =
                u16::from_le_bytes(archive[offset + 32..offset + 34].try_into().unwrap()) as usize;
            let name = std::str::from_utf8(&archive[offset + 46..offset + 46 + name_len])
                .expect("utf8 zip entry name")
                .to_string();
            names.push(name);
            offset += 46 + name_len + extra_len + comment_len;
        }
        names
    }

    #[test]
    fn builtin_studio_save_auto_forks_and_persists_overrides_modes_and_icon_assets() {
        let dir = std::env::temp_dir().join(format!(
            "twilight_m4_autofork_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);

        // 1. Unmodified built-in preset should NOT spuriously auto-fork
        let mut m = AppearanceWorkspaceModel::default();
        m.selected_preset_id = "preset:builtin:twilight-echo-default".into();
        let builtin = get_built_in_theme_preset("builtin:twilight-echo-default").expect("builtin");
        load_profile_into_workspace(Some(builtin), &mut m);
        let mut sel = ThemeSelection::Builtin {
            id: BuiltInThemePresetId::TwilightEchoDefault,
        };
        let mut lib = ThemeLibraryDocument::default();
        assert!(
            promote_or_upsert_user_profile_for_save(&mut m, &mut sel, &mut lib, &dir).is_none()
        );
        assert!(matches!(sel, ThemeSelection::Builtin { .. }));
        assert!(lib.profiles.is_empty());

        // 2. Editing Studio primary token, modes, and staged icon asset SHOULD auto-fork & persist
        let png_bytes = minimal_test_png_bytes();
        let staged_asset =
            stage_icon_asset_bytes(&dir, "_staging", "png", &png_bytes).expect("stage icon asset");
        assert!(
            staged_asset.path.starts_with("icons/"),
            "PickIconAsset must store canonical icons/<id>.<ext>, got {}",
            staged_asset.path
        );
        assert!(
            !staged_asset.path.starts_with("assets/"),
            "PickIconAsset must NOT double-prefix with assets/: {}",
            staged_asset.path
        );

        m.studio_dark_overrides
            .insert("color.primary.500".into(), "#10b981".into());
        m.studio_modes
            .navigation
            .get_or_insert_with(Default::default)
            .style = Some(twilight_theme::ThemeNavigationStyle::Rail);
        m.studio_icon_bindings
            .insert(ThemeIconSlot::NavigationHome, staged_asset.id.clone());
        m.selected_profile
            .as_mut()
            .expect("selected profile")
            .assets = Some(vec![staged_asset.clone()]);

        let forked = promote_or_upsert_user_profile_for_save(&mut m, &mut sel, &mut lib, &dir)
            .expect("auto-forked user profile");
        assert!(matches!(sel, ThemeSelection::User { ref id } if id == &forked.id));
        assert_eq!(m.selected_preset_id, format!("profile:{}", forked.id));
        lib.active_theme = sel.clone();
        save_theme_library(&dir, &lib).expect("save library");

        let reloaded = load_theme_library(&dir);
        assert_eq!(reloaded.active_theme, sel);
        let stored = reloaded
            .profiles
            .iter()
            .find(|p| p.id == forked.id)
            .expect("reloaded forked profile");
        let mut theme = ActiveThemeState::default();
        theme.set_profile(reloaded.active_theme.clone(), Some(stored.clone()));
        assert!(theme.supports_nova_layout());
        assert_eq!(
            stored
                .overrides
                .dark
                .get("color.primary.500")
                .map(String::as_str),
            Some("#10b981")
        );
        assert_eq!(
            stored.modes.navigation.as_ref().and_then(|n| n.style),
            Some(twilight_theme::ThemeNavigationStyle::Rail)
        );
        assert_eq!(
            stored
                .icon_bindings
                .as_ref()
                .and_then(|b| b.get(&ThemeIconSlot::NavigationHome))
                .map(String::as_str),
            Some(staged_asset.id.as_str())
        );
        // Verify copied icon asset exists under new profile ID and exports cleanly into `.tetheme`!
        assert!(
            dir.join("theme-assets")
                .join(sanitize_id(&forked.id))
                .join(&staged_asset.path)
                .is_file()
        );
        let (_, zip_bytes) = build_tetheme_export_bytes(&m, Some(&dir)).expect("export tetheme");
        let entries = zip_entry_names(&zip_bytes);
        let expected_zip_entry = format!("assets/{}", staged_asset.path);
        assert!(
            entries.contains(&expected_zip_entry),
            "exported ZIP must contain single-prefixed `{expected_zip_entry}`, got {entries:?}"
        );
        assert!(
            !entries.iter().any(|e| e.starts_with("assets/assets/")),
            "exported ZIP must NEVER contain double assets/assets/ prefix, got {entries:?}"
        );
        let reparsed = parse_theme_archive_bytes(&zip_bytes).expect("reparse exported tetheme");
        assert!(reparsed.asset_bytes.contains_key(&staged_asset.path));
        assert!(
            !reparsed
                .asset_bytes
                .keys()
                .any(|k| k.starts_with("assets/")),
            "reparsed asset_bytes keys must not retain leading assets/: {:?}",
            reparsed.asset_bytes.keys().collect::<Vec<_>>()
        );
        assert_eq!(
            reparsed
                .profile
                .icon_bindings
                .as_ref()
                .and_then(|b| b.get(&ThemeIconSlot::NavigationHome))
                .map(String::as_str),
            Some(staged_asset.id.as_str())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn select_source_plugin_timed_tone_and_import_rollback_work() {
        let mut dom = DomainState::default();
        let mut m = AppearanceWorkspaceModel::default();
        m.plugin_themes.push(PluginThemeSummary {
            key: "plugin:com.twilight.neon:cyber".into(),
            plugin_id: "com.twilight.neon".into(),
            theme_id: "cyber".into(),
            name: "Cyber Neon".into(),
        });
        apply_select_source("plugin:com.twilight.neon:cyber", &mut m, &dom);
        assert_eq!(m.selected_preset_id, "plugin:com.twilight.neon:cyber");
        assert!(m.source_notice.contains("Cyber Neon"));

        // Timed tone schedule evaluation
        let mut modes = ThemeModes::default();
        assert_eq!(compute_timed_tone_override(&modes, None, 10, 0), None);
        modes
            .appearance
            .get_or_insert_with(Default::default)
            .tone_scheduling = Some(ThemeToneScheduling::Timed);
        let sched = ThemeToneSchedule {
            light_start_minutes: 7 * 60,
            dark_start_minutes: 19 * 60,
        };
        assert_eq!(
            compute_timed_tone_override(&modes, Some(sched), 10, 30),
            Some(ThemeTone::PureWhite)
        );
        assert_eq!(
            compute_timed_tone_override(&modes, Some(sched), 22, 15),
            Some(ThemeTone::Dark)
        );

        // Import asset write rollback on illegal path
        let dir = std::env::temp_dir().join(format!(
            "twilight_m4_rollback_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        let err = write_imported_archive_assets(
            &dir,
            "user-bad",
            &[
                ("assets/ok.png".into(), vec![1, 2, 3]),
                ("../escape.png".into(), vec![4, 5, 6]),
            ],
        );
        assert!(err.is_err());
        assert!(!dir.join("theme-assets").join("user-bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = &mut dom;
    }

    #[test]
    fn apply_select_source_resolves_all_7_builtin_presets_cleanly() {
        let dom = DomainState::default();
        assert_eq!(twilight_theme::BUILT_IN_THEME_PRESETS.len(), 7);

        for spec in twilight_theme::BUILT_IN_THEME_PRESETS.iter() {
            let expected_key = format!("preset:{}", spec.id);
            assert!(
                !expected_key.contains("builtin:builtin:"),
                "canonical preset key must not double-prefix: {expected_key}"
            );
            let slug = spec
                .id
                .strip_prefix("builtin:")
                .expect("built-in preset id has single builtin: prefix");
            let expected_id =
                BuiltInThemePresetId::from_str_id(&spec.id).expect("valid BuiltInThemePresetId");

            // Test canonical `"preset:builtin:<slug>"`, bare `"builtin:<slug>"`, slug, and legacy
            // double-prefixed `"preset:builtin:builtin:<slug>"` inputs.
            for input_key in [
                expected_key.clone(),
                spec.id.clone(),
                slug.to_string(),
                format!("preset:builtin:builtin:{slug}"),
            ] {
                let mut m = AppearanceWorkspaceModel::default();
                apply_select_source(&input_key, &mut m, &dom);

                assert_eq!(
                    m.selected_preset_id, expected_key,
                    "selected_preset_id should normalize `{input_key}` -> `{expected_key}`"
                );
                let loaded = m
                    .selected_profile
                    .as_ref()
                    .unwrap_or_else(|| panic!("preset {} did not load for `{input_key}`", spec.id));
                assert_eq!(loaded.id, spec.id);
                assert_eq!(loaded.name, spec.name);
                assert!(
                    m.source_notice.contains(&spec.name),
                    "source_notice `{}` should contain `{}` (not raw id fallback) for `{input_key}`",
                    m.source_notice,
                    spec.name
                );
                assert!(
                    !m.source_notice.contains("builtin:"),
                    "source_notice `{}` leaked raw builtin id for `{input_key}`",
                    m.source_notice
                );
                assert_eq!(
                    parse_selection_from_key(&m.selected_preset_id),
                    ThemeSelection::Builtin { id: expected_id }
                );
                assert_eq!(
                    parse_selection_from_key(&input_key),
                    ThemeSelection::Builtin { id: expected_id }
                );
                assert_eq!(
                    selection_to_source_key(&ThemeSelection::Builtin { id: expected_id }),
                    expected_key
                );
            }
        }
    }

    #[test]
    fn builtin_presets_export_tetheme_and_roundtrip_all_7() {
        let dir = std::env::temp_dir().join(format!(
            "twilight_m4_export_all7_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        let dom = DomainState::default();
        let png_bytes = minimal_test_png_bytes();

        assert_eq!(twilight_theme::BUILT_IN_THEME_PRESETS.len(), 7);
        for spec in twilight_theme::BUILT_IN_THEME_PRESETS.iter() {
            // 1. Unmodified built-in preset must export cleanly and round-trip.
            let mut m = AppearanceWorkspaceModel::default();
            apply_select_source(&format!("preset:{}", spec.id), &mut m, &dom);
            let (exported_prof, zip_bytes) = build_tetheme_export_bytes(&m, Some(&dir))
                .unwrap_or_else(|e| panic!("unmodified export failed for {}: {e}", spec.id));
            assert!(twilight_theme::assets::is_valid_theme_id(&exported_prof.id));
            assert!(!twilight_theme::is_built_in_theme_preset_id(
                &exported_prof.id
            ));
            let reparsed = parse_theme_archive_bytes(&zip_bytes)
                .unwrap_or_else(|e| panic!("reparse failed for {}: {e}", spec.id));
            assert_eq!(reparsed.profile.name, spec.name);
            assert_eq!(
                reparsed
                    .profile
                    .source
                    .as_ref()
                    .map(|s| s.preset_id.as_str()),
                Some(spec.id.as_str())
            );

            // 2. Built-in preset with staged icon asset via PickIconAsset codepath exports
            //    canonical `assets/icons/<id>.png` and NEVER `assets/assets/icons/...`.
            let staged_asset = stage_icon_asset_bytes(&dir, "_staging", "png", &png_bytes)
                .expect("stage icon asset for builtin");
            assert!(staged_asset.path.starts_with("icons/"));
            assert!(!staged_asset.path.starts_with("assets/"));
            m.studio_icon_bindings
                .insert(ThemeIconSlot::NavigationHome, staged_asset.id.clone());
            m.selected_profile
                .as_mut()
                .expect("builtin profile loaded")
                .assets = Some(vec![staged_asset.clone()]);

            let (_, icon_zip_bytes) = build_tetheme_export_bytes(&m, Some(&dir))
                .unwrap_or_else(|e| panic!("icon export failed for {}: {e}", spec.id));
            let entries = zip_entry_names(&icon_zip_bytes);
            let expected_entry = format!("assets/{}", staged_asset.path);
            assert!(
                entries.contains(&"theme.json".to_string()),
                "missing theme.json in export for {}",
                spec.id
            );
            assert!(
                entries.contains(&expected_entry),
                "missing `{expected_entry}` in export for {}: {entries:?}",
                spec.id
            );
            assert!(
                !entries.iter().any(|e| e.starts_with("assets/assets/")),
                "double assets/assets/ prefix emitted for {}: {entries:?}",
                spec.id
            );
            let reparsed_icon = parse_theme_archive_bytes(&icon_zip_bytes)
                .unwrap_or_else(|e| panic!("reparse icon archive failed for {}: {e}", spec.id));
            assert_eq!(
                reparsed_icon.asset_bytes.get(&staged_asset.path),
                Some(&png_bytes)
            );
            assert_eq!(
                reparsed_icon
                    .profile
                    .icon_bindings
                    .as_ref()
                    .and_then(|b| b.get(&ThemeIconSlot::NavigationHome)),
                Some(&staged_asset.id)
            );
        }

        // 3. Legacy profile with `assets/icons/legacy.png` stored under `assets/icons/` still
        //    exports with single `assets/icons/legacy.png` prefix (never `assets/assets/`).
        let legacy_path = dir
            .join("theme-assets")
            .join("user-legacy")
            .join("assets")
            .join("icons")
            .join("legacy.png");
        std::fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
        std::fs::write(&legacy_path, &png_bytes).unwrap();
        let mut legacy_model = AppearanceWorkspaceModel::default();
        let mut legacy_prof = get_built_in_theme_preset("builtin:twilight-echo-default")
            .expect("default")
            .clone();
        legacy_prof.id = "user-legacy".into();
        legacy_prof.assets = Some(vec![ThemeAssetReference {
            id: "icon-legacy".into(),
            path: "assets/icons/legacy.png".into(),
            r#type: ThemeAssetType::Image,
        }]);
        legacy_model.selected_preset_id = "profile:user-legacy".into();
        load_profile_into_workspace(Some(&legacy_prof), &mut legacy_model);
        legacy_model
            .studio_icon_bindings
            .insert(ThemeIconSlot::NavigationHome, "icon-legacy".into());
        let (_, legacy_zip) =
            build_tetheme_export_bytes(&legacy_model, Some(&dir)).expect("export legacy");
        let legacy_entries = zip_entry_names(&legacy_zip);
        assert!(legacy_entries.contains(&"assets/icons/legacy.png".to_string()));
        assert!(
            !legacy_entries
                .iter()
                .any(|e| e.starts_with("assets/assets/"))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_security_rejects_drive_letters_and_dotdot_sanitize() {
        // 1. sanitize_id hardening
        assert_ne!(sanitize_id(".."), "..");
        assert_ne!(sanitize_id("."), ".");
        assert_eq!(sanitize_id(".."), "default");
        assert_eq!(sanitize_id("."), "default");
        assert_eq!(sanitize_id("..."), "default");
        assert_eq!(sanitize_id(""), "default");
        assert_eq!(sanitize_id("_staging"), "_staging");
        assert_eq!(sanitize_id("user-abc_123"), "user-abc_123");
        for evil_id in ["..", ".", "../escape", r"..\..\win", r"C:\Windows", "a/b"] {
            let s = sanitize_id(evil_id);
            assert!(
                !s.contains("..")
                    && !s.contains('.')
                    && !s.contains('/')
                    && !s.contains('\\')
                    && !s.contains(':'),
                "sanitize_id({evil_id:?}) produced unsafe id: {s:?}"
            );
        }

        // 2. is_safe_relative_asset_path validation
        for bad in [
            "",
            r"C:\Windows\win.ini",
            "C:/Windows/win.ini",
            "C:relative.png",
            "/etc/passwd",
            r"\abs",
            "../escape",
            "icons/../escape.png",
            "./icons/a.png",
            "icons/./a.png",
            "a//b",
            "icons/a.png/",
        ] {
            assert!(
                !is_safe_relative_asset_path(bad),
                "expected unsafe relative asset path to be rejected: {bad:?}"
            );
        }
        assert!(is_safe_relative_asset_path("icons/icon-home.png"));
        assert!(is_safe_relative_asset_path("icon.png"));

        // 3. Filesystem boundary tests with a REAL file outside theme-assets/
        let dir = std::env::temp_dir().join(format!(
            "twilight_m4_pathsec_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        let png_bytes = minimal_test_png_bytes();
        let outside_secret = dir.join("outside_secret.png");
        std::fs::write(&outside_secret, &png_bytes).unwrap();
        let outside_native = outside_secret.to_string_lossy().to_string();
        let outside_fwd = outside_native.replace('\\', "/");

        // write_imported_archive_assets rejects all evil paths and cleans up
        for evil in [
            r"C:\Windows\win.ini",
            "C:/Windows/win.ini",
            "/etc/passwd",
            r"\abs",
            "../escape",
            outside_native.as_str(),
            outside_fwd.as_str(),
        ] {
            let res = write_imported_archive_assets(
                &dir,
                "user-evil",
                &[(evil.to_string(), png_bytes.clone())],
            );
            assert!(
                res.is_err(),
                "write_imported_archive_assets must reject {evil:?}"
            );
            assert!(!dir.join("theme-assets").join("user-evil").exists());
        }

        // copy_profile_assets_dir & build_tetheme_export_bytes must NEVER copy or read evil paths
        let evil_assets = vec![
            ThemeAssetReference {
                id: "evil-win-abs".into(),
                path: outside_native.clone(),
                r#type: ThemeAssetType::Image,
            },
            ThemeAssetReference {
                id: "evil-win-fwd".into(),
                path: outside_fwd.clone(),
                r#type: ThemeAssetType::Image,
            },
            ThemeAssetReference {
                id: "evil-win-ini".into(),
                path: r"C:\Windows\win.ini".into(),
                r#type: ThemeAssetType::Image,
            },
            ThemeAssetReference {
                id: "evil-win-ini-fwd".into(),
                path: "C:/Windows/win.ini".into(),
                r#type: ThemeAssetType::Image,
            },
            ThemeAssetReference {
                id: "evil-unix".into(),
                path: "/etc/passwd".into(),
                r#type: ThemeAssetType::Image,
            },
            ThemeAssetReference {
                id: "evil-bslash".into(),
                path: r"\abs".into(),
                r#type: ThemeAssetType::Image,
            },
            ThemeAssetReference {
                id: "evil-dotdot".into(),
                path: "../../outside_secret.png".into(),
                r#type: ThemeAssetType::Image,
            },
        ];

        copy_profile_assets_dir(&dir, Some("user-src"), "user-dst", Some(&evil_assets));
        assert!(
            !dir.join("theme-assets").join("user-dst").exists(),
            "copy_profile_assets_dir must not create files for rejected evil asset paths"
        );

        let mut m = AppearanceWorkspaceModel::default();
        let mut prof = get_built_in_theme_preset("builtin:twilight-echo-default")
            .expect("default")
            .clone();
        prof.id = "user-export-sec".into();
        prof.assets = Some(evil_assets);
        m.selected_preset_id = "profile:user-export-sec".into();
        load_profile_into_workspace(Some(&prof), &mut m);

        let (_, zip_bytes) =
            build_tetheme_export_bytes(&m, Some(&dir)).expect("export ignores unsafe assets");
        let reparsed = parse_theme_archive_bytes(&zip_bytes).expect("parse archive");
        assert!(
            reparsed.asset_bytes.is_empty(),
            "build_tetheme_export_bytes leaked unsafe asset bytes: {:?}",
            reparsed.asset_bytes.keys().collect::<Vec<_>>()
        );
        assert!(reparsed.profile.assets.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_profile_copies_assets_and_workshop_save_does_not_spuriously_fork_and_plugin_does_not_collide()
     {
        let dir = std::env::temp_dir().join(format!(
            "twilight_m4_state_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        let png_bytes = minimal_test_png_bytes();

        // 1. CreateProfile copies assets on disk to the new profile directory
        let mut dom = DomainState::default();
        let mut m = AppearanceWorkspaceModel::default();
        apply_select_source("preset:builtin:obsidian-glass", &mut m, &dom);
        let staged_asset =
            stage_icon_asset_bytes(&dir, "_staging", "png", &png_bytes).expect("stage icon");
        m.studio_icon_bindings
            .insert(ThemeIconSlot::NavigationHome, staged_asset.id.clone());
        m.selected_profile.as_mut().expect("profile loaded").assets =
            Some(vec![staged_asset.clone()]);

        let created = apply_create_profile("新建测试方案".into(), &mut m, &mut dom, Some(&dir));
        assert!(
            dom.library.profiles.is_empty(),
            "new editor draft must not escape into saved library"
        );
        let copied_file = dir
            .join("theme-assets")
            .join(sanitize_id(&created.id))
            .join(&staged_asset.path);
        assert!(
            copied_file.is_file(),
            "CreateProfile must copy assets on disk to new profile directory: {}",
            copied_file.display()
        );
        assert_eq!(std::fs::read(&copied_file).unwrap(), png_bytes);

        // Also test read-only built-in preset rename rejection vs user profile rename
        assert!(apply_rename_profile(
            &created.id,
            "已重命名用户方案",
            &mut m,
            &mut dom
        ));
        assert_eq!(
            m.selected_profile.as_ref().map(|p| p.name.as_str()),
            Some("已重命名用户方案")
        );
        assert!(
            dom.library.profiles.is_empty(),
            "renaming the draft must wait for Apply"
        );

        // 2. Selecting and saving a Workshop draft leaves the active theme
        //    alone. Apply selects the generated plugin without forking a profile.
        let mut ws_dom = DomainState::default();
        ws_dom.library.active_theme = ThemeSelection::Builtin {
            id: BuiltInThemePresetId::ObsidianGlass,
        };
        ws_dom
            .workshop_projects
            .push(WorkshopProject::new("ws-aurora", "极光工坊", None));
        let obsidian_name = get_built_in_theme_preset("builtin:obsidian-glass")
            .expect("obsidian-glass preset")
            .name
            .clone();
        let mut ws_model = AppearanceWorkspaceModel::default();
        apply_select_source("preset:builtin:obsidian-glass", &mut ws_model, &ws_dom);
        assert_eq!(
            ws_model.selected_profile.as_ref().map(|p| p.name.as_str()),
            Some(obsidian_name.as_str())
        );
        // Attempted rename on read-only built-in preset must be rejected without mutating memory
        assert!(!apply_rename_profile(
            "builtin:obsidian-glass",
            "非法改名",
            &mut ws_model,
            &mut ws_dom,
        ));
        assert_eq!(
            ws_model.selected_profile.as_ref().map(|p| p.name.as_str()),
            Some(obsidian_name.as_str())
        );

        apply_select_source("workshop:ws-aurora", &mut ws_model, &ws_dom);
        assert_eq!(ws_model.selected_preset_id, "workshop:ws-aurora");
        assert_eq!(ws_model.active_tab, AppearanceWorkspaceTab::Workshop);
        assert_eq!(ws_dom.library.active_theme, ThemeSelection::Builtin { id: BuiltInThemePresetId::ObsidianGlass });

        let (saved_sel, saved_prof, auto_forked) =
            save_workspace_theme_selection(&mut ws_model, &mut ws_dom.library, &dir);
        assert_eq!(
            saved_sel,
            workshop_install::selection("ws-aurora")
        );
        assert_eq!(
            ws_dom.library.active_theme,
            workshop_install::selection("ws-aurora")
        );
        assert!(saved_prof.is_none());
        assert!(!auto_forked);
        assert!(
            ws_dom.library.profiles.is_empty(),
            "saving a workshop source must NEVER spuriously auto-fork a user profile"
        );
        assert_eq!(ws_model.selected_preset_id, "workshop:ws-aurora");

        // 3. apply_select_source("plugin:com.acme:paper-light") MUST NOT collide with
        //    an unrelated user profile whose `id == "paper-light"`.
        let mut plug_dom = DomainState::default();
        let mut colliding_user = get_built_in_theme_preset("builtin:twilight-echo-default")
            .expect("default")
            .clone();
        colliding_user.id = "paper-light".into();
        colliding_user.name = "User Paper Profile".into();
        colliding_user
            .overrides
            .dark
            .insert("color.primary.500".into(), "#ff00ff".into());
        plug_dom.library.profiles.push(colliding_user);

        let mut plug_model = AppearanceWorkspaceModel::default();
        plug_model.plugin_themes.push(PluginThemeSummary {
            key: "plugin:com.acme:paper-light".into(),
            plugin_id: "com.acme".into(),
            theme_id: "paper-light".into(),
            name: "Acme Paper Plugin".into(),
        });
        apply_select_source("plugin:com.acme:paper-light", &mut plug_model, &plug_dom);
        assert_eq!(plug_model.selected_preset_id, "plugin:com.acme:paper-light");
        assert!(
            plug_model.selected_profile.is_none(),
            "plugin source must NOT load unrelated user profile with matching theme_id"
        );
        assert!(
            !plug_model
                .studio_dark_overrides
                .contains_key("color.primary.500")
        );
        assert!(plug_model.source_notice.contains("Acme Paper Plugin"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

