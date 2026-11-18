//! Theme Studio / Theme Workshop `.teworkshop` project parser, templates,
//! decoration layer compiler, editor control normalizer, compiler, and diagnostics.

use crate::assets::{
    ThemeAssetType, is_valid_asset_magic_bytes, is_valid_woff2_container, parse_font_data_url,
    parse_image_data_url,
};
use crate::color::{ThemeTone, ensure_theme_text_contrast, theme_contrast_ratio};
use crate::css::{CssDiagnosticSeverity, CssDiagnosticSource, diagnose_workshop_css};
use crate::error::{ThemeError, ThemeResult};
use crate::layout::{
    ThemeShellLayout, find_invalid_theme_shell_layout_fields, normalize_theme_shell_layout_json,
    theme_shell_layout_to_css_variables, theme_shell_layout_to_data_attributes,
};
use crate::modes::{
    ThemeIconSlot, ThemeModes, find_unsupported_theme_mode_ids, resolve_theme_modes,
    theme_modes_to_data_attributes,
};
use crate::presets::{
    StructuredPluginTheme, StructuredPluginVariant, StructuredPluginVariants,
    normalize_structured_plugin_theme_json,
};
use crate::tokens::{
    get_theme_token_definition, has_unsafe_css_value_constructs, normalize_theme_token_overrides,
    normalize_theme_token_value, theme_tokens_to_css_variables, twilight_default_tokens,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Maximum `.teworkshop` file size (`64 MiB`).
pub const MAX_TEWORKSHOP_BYTES: usize = 64 * 1024 * 1024;
/// Maximum single decoded asset size inside a Workshop project (`16 MiB`).
pub const MAX_WORKSHOP_ASSET_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of embedded assets in a Workshop project (`128`).
pub const MAX_WORKSHOP_ASSETS: usize = 128;
/// Maximum controls permitted in a `ThemeEditorDescriptor` (`512`).
pub const MAX_EDITOR_CONTROLS: usize = 512;
/// Maximum decoration layers per surface per tone (`8`).
pub const WORKSHOP_LAYER_LIMIT: usize = 8;

/// Built-in Workshop starter template IDs (`WORKSHOP_TEMPLATES`).
pub const WORKSHOP_TEMPLATE_IDS: &[&str] = &[
    "minimal",
    "wallpaper",
    "illustration",
    "glass",
    "high-contrast",
    "compact",
];

// ---------------------------------------------------------------------------
// ThemeEditorDescriptor & Controls (`src/shared/themeEditor.ts`)
// ---------------------------------------------------------------------------

/// Input control kind inside a `ThemeEditorDescriptor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeEditorControlType {
    Color,
    Number,
    Select,
    Boolean,
    Image,
    Text,
}

/// Optional page split targets (`local` vs `streaming`) when unlinked in Workshop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeEditorControlTargets {
    pub local: String,
    pub streaming: String,
}

/// Light & dark default values for an editor control.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToneDefaultValues {
    pub pure_white: String,
    pub dark: String,
}

impl ToneDefaultValues {
    pub fn for_tone(&self, tone: ThemeTone) -> &str {
        match tone {
            ThemeTone::PureWhite => &self.pure_white,
            ThemeTone::Dark => &self.dark,
        }
    }

    pub fn set_tone(&mut self, tone: ThemeTone, val: String) {
        match tone {
            ThemeTone::PureWhite => self.pure_white = val,
            ThemeTone::Dark => self.dark = val,
        }
    }
}

/// Customizable Theme Studio / Workshop control (`ThemeEditorControl`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeEditorControl {
    pub id: String,
    pub label: String,
    pub group: String,
    pub r#type: ThemeEditorControlType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<ThemeIconSlot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub targets: Option<ThemeEditorControlTargets>,
    pub defaults: ToneDefaultValues,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unchecked_value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Collection of user-configurable controls exported by a theme (`schemaVersion: 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeEditorDescriptor {
    pub schema_version: u32,
    pub controls: Vec<ThemeEditorControl>,
}

/// Returns the attribute selector `[data-theme-icon-slot="..."]` for `slot` (`WORKSHOP_IMAGE_SLOTS`).
pub fn workshop_image_slot_selector(slot: ThemeIconSlot) -> String {
    format!("[data-theme-icon-slot=\"{}\"]", slot.as_str())
}

/// Validates and filters an untrusted `ThemeEditorDescriptor` (`normalizeThemeEditor`).
pub fn normalize_theme_editor_json(value: &serde_json::Value) -> Option<ThemeEditorDescriptor> {
    let obj = value.as_object()?;
    if obj.get("schemaVersion")?.as_u64()? != 1 {
        return None;
    }
    let raw_controls = obj.get("controls")?.as_array()?;
    let mut ids = BTreeSet::new();
    let mut controls = Vec::new();

    for raw in raw_controls.iter().take(MAX_EDITOR_CONTROLS) {
        let Some(control) = normalize_single_editor_control(raw) else {
            continue;
        };
        if !ids.insert(control.id.clone()) {
            continue;
        }
        controls.push(control);
    }

    Some(ThemeEditorDescriptor {
        schema_version: 1,
        controls,
    })
}

fn normalize_single_editor_control(raw: &serde_json::Value) -> Option<ThemeEditorControl> {
    let obj = raw.as_object()?;
    let id = obj.get("id")?.as_str()?;
    if !is_bounded_str(id, 100)
        || matches!(id, "__proto__" | "constructor" | "prototype")
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return None;
    }
    let label = obj.get("label")?.as_str()?;
    let group = obj.get("group")?.as_str()?;
    if !is_bounded_str(label, 160) || !is_bounded_str(group, 160) {
        return None;
    }
    let ctrl_type =
        serde_json::from_value::<ThemeEditorControlType>(obj.get("type")?.clone()).ok()?;

    let variable = match obj.get("variable") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => {
            let s = v.as_str()?;
            if !is_valid_css_var_name(s) {
                return None;
            }
            Some(s.to_string())
        }
    };
    let token = match obj.get("token") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => {
            let s = v.as_str()?;
            get_theme_token_definition(s)?;
            Some(s.to_string())
        }
    };
    let slot = match obj.get("slot") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => Some(ThemeIconSlot::from_str_id(v.as_str()?)?),
    };
    let binding_count = usize::from(variable.is_some())
        + usize::from(token.is_some())
        + usize::from(slot.is_some());
    if binding_count != 1 {
        return None;
    }

    let selector = match obj.get("selector") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => {
            let s = v.as_str()?;
            if !is_safe_selector(s) {
                return None;
            }
            Some(s.to_string())
        }
    };
    let targets = match obj.get("targets") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => {
            let t = v.as_object()?;
            let local = t.get("local")?.as_str()?;
            let streaming = t.get("streaming")?.as_str()?;
            if !is_safe_selector(local) || !is_safe_selector(streaming) {
                return None;
            }
            Some(ThemeEditorControlTargets {
                local: local.to_string(),
                streaming: streaming.to_string(),
            })
        }
    };

    let defaults_obj = obj.get("defaults")?.as_object()?;
    let defaults = ToneDefaultValues {
        pure_white: defaults_obj.get("pureWhite")?.as_str()?.to_string(),
        dark: defaults_obj.get("dark")?.as_str()?.to_string(),
    };

    let opt_finite = |key: &str| -> Result<Option<f64>, ()> {
        match obj.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(v) => match v.as_f64() {
                Some(n) if n.is_finite() => Ok(Some(n)),
                _ => Err(()),
            },
        }
    };
    let min = opt_finite("min").ok()?;
    let max = opt_finite("max").ok()?;
    let step = opt_finite("step").ok()?;
    if let (Some(lo), Some(hi)) = (min, max) {
        if lo > hi {
            return None;
        }
    }
    if step.is_some_and(|s| s <= 0.0) {
        return None;
    }
    let unit = match obj.get("unit") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => {
            let s = v.as_str()?;
            if !matches!(s, "" | "px" | "%" | "ms" | "s" | "deg" | "em" | "rem") {
                return None;
            }
            Some(s.to_string())
        }
    };
    let options = match obj.get("options") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => {
            let arr = v.as_array()?;
            if arr.len() > 64 {
                return None;
            }
            let mut opts = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str()?;
                if !is_bounded_str(s, 256) {
                    return None;
                }
                opts.push(s.to_string());
            }
            Some(opts)
        }
    };
    if ctrl_type == ThemeEditorControlType::Select && options.as_ref().is_none_or(Vec::is_empty) {
        return None;
    }
    let opt_bounded = |key: &str, max_len: usize| -> Result<Option<String>, ()> {
        match obj.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(v) => {
                let s = v.as_str().ok_or(())?;
                if is_bounded_str(s, max_len) {
                    Ok(Some(s.to_string()))
                } else {
                    Err(())
                }
            }
        }
    };
    let checked_value = opt_bounded("checkedValue", 256).ok()?;
    let unchecked_value = opt_bounded("uncheckedValue", 256).ok()?;
    let description = opt_bounded("description", 512).ok()?;

    Some(ThemeEditorControl {
        id: id.to_string(),
        label: label.to_string(),
        group: group.to_string(),
        r#type: ctrl_type,
        variable,
        token,
        slot,
        selector,
        targets,
        defaults,
        min,
        max,
        step,
        unit,
        options,
        checked_value,
        unchecked_value,
        description,
    })
}

/// Resolves value storage key for unlinked vs linked multi-target controls (`workshopControlKey`).
pub fn workshop_control_key(
    control: &ThemeEditorControl,
    unlinked: Option<&IndexMap<String, bool>>,
    target: &str,
) -> String {
    if control.targets.is_some()
        && unlinked
            .and_then(|u| u.get(&control.id))
            .copied()
            .unwrap_or(false)
    {
        format!("{}.{target}", control.id)
    } else {
        control.id.clone()
    }
}

// ---------------------------------------------------------------------------
// Decoration Surfaces & Layers (`src/shared/themeWorkshopLayers.ts`, `themeWorkshopLayerCss.ts`)
// ---------------------------------------------------------------------------

/// All 7 target decoration surfaces supported in Workshop (`WORKSHOP_SURFACES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum WorkshopSurface {
    #[serde(rename = "app")]
    App,
    #[serde(rename = "local.home")]
    LocalHome,
    #[serde(rename = "streaming.home")]
    StreamingHome,
    #[serde(rename = "local.library")]
    LocalLibrary,
    #[serde(rename = "streaming.library")]
    StreamingLibrary,
    #[serde(rename = "settings")]
    Settings,
    #[serde(rename = "player")]
    Player,
}

impl WorkshopSurface {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::LocalHome => "local.home",
            Self::StreamingHome => "streaming.home",
            Self::LocalLibrary => "local.library",
            Self::StreamingLibrary => "streaming.library",
            Self::Settings => "settings",
            Self::Player => "player",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::App => "整个窗口",
            Self::LocalHome => "本地首页",
            Self::StreamingHome => "流媒体首页",
            Self::LocalLibrary => "本地歌曲列表",
            Self::StreamingLibrary => "流媒体歌曲列表",
            Self::Settings => "设置",
            Self::Player => "播放栏",
        }
    }

    /// Host CSS selector for `WORKSHOP_SURFACE_SELECTORS`.
    pub const fn css_selector(self) -> &'static str {
        match self {
            Self::App => ".app-shell",
            Self::LocalHome => ".dashboard-wrapper",
            Self::StreamingHome => ".streaming-content:has(.music-home)",
            Self::LocalLibrary => ".song-list",
            Self::StreamingLibrary => ".streaming-content:not(:has(.music-home))",
            Self::Settings => ".settings-preview-page",
            Self::Player => ".player-bar",
        }
    }
}

/// Ordered array of all 7 `WORKSHOP_SURFACES`.
pub const WORKSHOP_SURFACES: &[WorkshopSurface] = &[
    WorkshopSurface::App,
    WorkshopSurface::LocalHome,
    WorkshopSurface::StreamingHome,
    WorkshopSurface::LocalLibrary,
    WorkshopSurface::StreamingLibrary,
    WorkshopSurface::Settings,
    WorkshopSurface::Player,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkshopLayerKind {
    Image,
    Gradient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkshopLayerStateCondition {
    Always,
    Empty,
    Loading,
    Done,
    Listening,
}

impl WorkshopLayerStateCondition {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Empty => "empty",
            Self::Loading => "loading",
            Self::Done => "done",
            Self::Listening => "listening",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkshopLayerAttachment {
    Fixed,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkshopLayerFit {
    Cover,
    Contain,
}

/// Edge insets (`0..=49%`) used for both edge feather fade and crop (`fade`, `crop`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopEdgeInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl WorkshopEdgeInsets {
    pub fn is_valid(&self) -> bool {
        [self.top, self.right, self.bottom, self.left]
            .into_iter()
            .all(|v| v.is_finite() && (0.0..=49.0).contains(&v))
    }
}

/// Single image or gradient decoration layer inside a Workshop surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopLayer {
    pub id: String,
    pub name: String,
    pub kind: WorkshopLayerKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    pub visible: bool,
    pub condition: WorkshopLayerStateCondition,
    pub attachment: WorkshopLayerAttachment,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub fit: WorkshopLayerFit,
    pub opacity: f64,
    pub blur: f64,
    pub rotation: f64,
    pub color_start: String,
    pub color_end: String,
    pub angle: f64,
    pub mask_color: String,
    pub mask_opacity: f64,
    pub fade: WorkshopEdgeInsets,
    pub crop: WorkshopEdgeInsets,
}

impl WorkshopLayer {
    /// Creates a default `WorkshopLayer` (`createWorkshopLayer`).
    pub fn new(id: impl Into<String>, kind: WorkshopLayerKind) -> Self {
        Self {
            id: id.into(),
            name: match kind {
                WorkshopLayerKind::Image => "图片图层".into(),
                WorkshopLayerKind::Gradient => "渐变图层".into(),
            },
            kind,
            asset_id: None,
            visible: true,
            condition: WorkshopLayerStateCondition::Always,
            attachment: WorkshopLayerAttachment::Fixed,
            x: 50.0,
            y: 50.0,
            width: 100.0,
            height: 100.0,
            scale: 1.0,
            fit: WorkshopLayerFit::Cover,
            opacity: 1.0,
            blur: 0.0,
            rotation: 0.0,
            color_start: "#e1f2ef".into(),
            color_end: "#b8d9e8".into(),
            angle: 135.0,
            mask_color: "#ffffff".into(),
            mask_opacity: 0.0,
            fade: WorkshopEdgeInsets::default(),
            crop: WorkshopEdgeInsets::default(),
        }
    }

    /// Validates all string & numeric invariants matching `isWorkshopLayer`.
    pub fn is_valid(&self) -> bool {
        if self.id.is_empty()
            || self.id.len() > 80
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            || self.name.chars().count() > 160
        {
            return false;
        }
        let in_range = |v: f64, min: f64, max: f64| v.is_finite() && (min..=max).contains(&v);
        if !in_range(self.x, -100.0, 200.0)
            || !in_range(self.y, -100.0, 200.0)
            || !in_range(self.width, 1.0, 300.0)
            || !in_range(self.height, 1.0, 300.0)
            || !in_range(self.scale, 0.1, 5.0)
            || !in_range(self.opacity, 0.0, 1.0)
            || !in_range(self.blur, 0.0, 40.0)
            || !in_range(self.rotation, -180.0, 180.0)
            || !in_range(self.angle, 0.0, 360.0)
            || !in_range(self.mask_opacity, 0.0, 1.0)
        {
            return false;
        }
        [&self.color_start, &self.color_end, &self.mask_color]
            .into_iter()
            .all(|c| {
                c.strip_prefix('#')
                    .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            })
            && self.fade.is_valid()
            && self.crop.is_valid()
    }
}

// ---------------------------------------------------------------------------
// WorkshopProject Schema (`src/shared/themeWorkshop.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopAsset {
    pub id: String,
    pub name: String,
    pub r#type: ThemeAssetType,
    pub data_url: String,
    pub license: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_data_url: Option<String>,
}

impl WorkshopAsset {
    /// Decoded byte length computed directly from the base64 payload (`workshopAssetBytes`).
    pub fn decoded_byte_len(&self) -> usize {
        let encoded = match self.data_url.find(',') {
            Some(idx) => &self.data_url[idx + 1..],
            None => &self.data_url,
        };
        let padding = if encoded.ends_with("==") {
            2
        } else if encoded.ends_with('=') {
            1
        } else {
            0
        };
        ((encoded.len() * 3) / 4).saturating_sub(padding)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopBase {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    pub author: String,
    pub license: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notices: Option<IndexMap<String, String>>,
    pub css: String,
    pub variables: IndexMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structured: Option<StructuredPluginTheme>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor: Option<ThemeEditorDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopLastApplied {
    pub version: String,
    pub at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

/// Tone-indexed string maps (`pureWhite` & `dark`) used for `values` and `tokens`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopToneMaps {
    #[serde(default)]
    pub pure_white: IndexMap<String, String>,
    #[serde(default)]
    pub dark: IndexMap<String, String>,
}

impl WorkshopToneMaps {
    pub fn for_tone(&self, tone: ThemeTone) -> &IndexMap<String, String> {
        match tone {
            ThemeTone::PureWhite => &self.pure_white,
            ThemeTone::Dark => &self.dark,
        }
    }

    pub fn for_tone_mut(&mut self, tone: ThemeTone) -> &mut IndexMap<String, String> {
        match tone {
            ThemeTone::PureWhite => &mut self.pure_white,
            ThemeTone::Dark => &mut self.dark,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopToneLayers {
    #[serde(default)]
    pub pure_white: IndexMap<WorkshopSurface, Vec<WorkshopLayer>>,
    #[serde(default)]
    pub dark: IndexMap<WorkshopSurface, Vec<WorkshopLayer>>,
}

impl WorkshopToneLayers {
    pub fn for_tone(&self, tone: ThemeTone) -> &IndexMap<WorkshopSurface, Vec<WorkshopLayer>> {
        match tone {
            ThemeTone::PureWhite => &self.pure_white,
            ThemeTone::Dark => &self.dark,
        }
    }

    pub fn for_tone_mut(
        &mut self,
        tone: ThemeTone,
    ) -> &mut IndexMap<WorkshopSurface, Vec<WorkshopLayer>> {
        match tone {
            ThemeTone::PureWhite => &mut self.pure_white,
            ThemeTone::Dark => &mut self.dark,
        }
    }
}

/// Theme Workshop `.teworkshop` project (`schemaVersion: 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopProject {
    pub schema_version: u32,
    pub id: String,
    pub revision: u64,
    pub name: String,
    pub author: String,
    pub description: String,
    pub version: String,
    pub updated_at: String,
    pub base: WorkshopBase,
    pub values: WorkshopToneMaps,
    pub tokens: WorkshopToneMaps,
    pub css: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_applied: Option<WorkshopLastApplied>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor: Option<ThemeEditorDescriptor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlinked: Option<IndexMap<String, bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<Vec<WorkshopAsset>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layers: Option<WorkshopToneLayers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modes: Option<ThemeModes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<Option<ThemeShellLayout>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fonts: Option<IndexMap<String, String>>,
}

impl WorkshopProject {
    /// Creates an empty `WorkshopProject` (`createWorkshopProject`).
    pub fn new(id: impl Into<String>, name: impl Into<String>, base: Option<WorkshopBase>) -> Self {
        Self {
            schema_version: 1,
            id: id.into(),
            revision: 0,
            name: name.into(),
            author: String::new(),
            description: String::new(),
            version: "1.0.0".into(),
            updated_at: "1970-01-01T00:00:00.000Z".into(),
            base: base.unwrap_or_else(|| WorkshopBase {
                license: "UNLICENSED".into(),
                ..WorkshopBase::default()
            }),
            values: WorkshopToneMaps::default(),
            tokens: WorkshopToneMaps::default(),
            css: String::new(),
            last_applied: None,
            editor: None,
            unlinked: None,
            enabled: None,
            assets: None,
            layers: None,
            modes: None,
            layout: None,
            fonts: None,
        }
    }

    /// Returns the effective `ThemeEditorDescriptor` (`project.editor ?? project.base.editor`).
    pub fn active_editor(&self) -> Option<&ThemeEditorDescriptor> {
        self.editor.as_ref().or(self.base.editor.as_ref())
    }
}

/// Instantiates one of the 6 starter templates (`minimal`, `wallpaper`, `illustration`, `glass`,
/// `high-contrast`, `compact`) from `src/shared/themeWorkshopTemplates.ts`.
pub fn create_workshop_template(
    id: impl Into<String>,
    template: &str,
) -> ThemeResult<WorkshopProject> {
    if !WORKSHOP_TEMPLATE_IDS.contains(&template) {
        return Err(ThemeError::InvalidWorkshopProject(format!(
            "unknown workshop template: {template}"
        )));
    }
    let display_name = match template {
        "minimal" => "简洁配色",
        "wallpaper" => "全屏壁纸",
        "glass" => "玻璃质感",
        "high-contrast" => "高对比",
        "compact" => "紧凑列表",
        _ => "插画主题",
    };
    let mut project = WorkshopProject::new(id, display_name, None);
    let make_ctrl = |cid: &str,
                     label: &str,
                     group: &str,
                     ctrl_type: ThemeEditorControlType,
                     pw: &str,
                     dk: &str,
                     unit: Option<&str>| ThemeEditorControl {
        id: cid.into(),
        label: label.into(),
        group: group.into(),
        r#type: ctrl_type,
        variable: Some(format!("--workshop-{cid}")),
        token: None,
        slot: None,
        selector: None,
        targets: None,
        defaults: ToneDefaultValues {
            pure_white: pw.into(),
            dark: dk.into(),
        },
        min: None,
        max: None,
        step: None,
        unit: unit.map(str::to_string),
        options: None,
        checked_value: None,
        unchecked_value: None,
        description: None,
    };

    let mut controls = vec![
        make_ctrl(
            "paper",
            "背景颜色",
            "背景",
            ThemeEditorControlType::Color,
            "#edf5f5",
            "#14282e",
            None,
        ),
        make_ctrl(
            "image",
            "背景图片",
            "背景",
            ThemeEditorControlType::Image,
            "none",
            "none",
            None,
        ),
        ThemeEditorControl {
            min: Some(0.0),
            max: Some(100.0),
            ..make_ctrl(
                "wash",
                "蒙版强度",
                "背景",
                ThemeEditorControlType::Number,
                "55%",
                "65%",
                Some("%"),
            )
        },
        make_ctrl(
            "position",
            "图片位置",
            "背景",
            ThemeEditorControlType::Text,
            "center center",
            "center center",
            None,
        ),
        ThemeEditorControl {
            options: Some(vec![
                "cover".into(),
                "contain".into(),
                "100% auto".into(),
                "auto 100%".into(),
            ]),
            ..make_ctrl(
                "size",
                "图片缩放",
                "背景",
                ThemeEditorControlType::Select,
                "cover",
                "cover",
                None,
            )
        },
        make_ctrl(
            "card",
            "卡片底色",
            "卡片",
            ThemeEditorControlType::Color,
            "#f8fcfa",
            "#193137",
            None,
        ),
        ThemeEditorControl {
            min: Some(0.0),
            max: Some(64.0),
            ..make_ctrl(
                "radius",
                "卡片圆角",
                "卡片",
                ThemeEditorControlType::Number,
                "20px",
                "20px",
                Some("px"),
            )
        },
    ];

    project.base.css = "html {--workshop-paper:#edf5f5;--workshop-image:none;--workshop-wash:55%;--workshop-position:center center;--workshop-size:cover;--workshop-card:#f8fcfa;--workshop-radius:20px}\nhtml[data-theme='dark'] {--workshop-paper:#14282e;--workshop-card:#193137;--workshop-wash:65%}\nbody:has(.app-shell) {background:linear-gradient(color-mix(in srgb,var(--workshop-paper) var(--workshop-wash),transparent),color-mix(in srgb,var(--workshop-paper) var(--workshop-wash),transparent)),var(--workshop-image) var(--workshop-position)/var(--workshop-size) fixed,var(--workshop-paper) !important}\n:is(.dashboard-wrapper,.song-list,.streaming-page,.settings-page) {background:transparent !important}\n:is(.settings-section,.dashboard-card) {background:var(--workshop-card) !important;border-radius:var(--workshop-radius) !important}".into();

    if template == "minimal" {
        controls.retain(|c| !matches!(c.id.as_str(), "image" | "wash" | "position" | "size"));
        if let Some(radius) = controls.iter_mut().find(|c| c.id == "radius") {
            radius.defaults = ToneDefaultValues {
                pure_white: "12px".into(),
                dark: "12px".into(),
            };
        }
        project.base.css = "html {--workshop-paper:#edf5f5;--workshop-card:#f8fcfa;--workshop-radius:12px}\nhtml[data-theme='dark'] {--workshop-paper:#14282e;--workshop-card:#193137}\nbody:has(.app-shell) {background:var(--workshop-paper) !important}\n:is(.settings-section,.dashboard-card) {background:var(--workshop-card) !important;border-radius:var(--workshop-radius) !important}".into();
    } else if template == "illustration" {
        controls.extend([
            make_ctrl(
                "illustration",
                "人物插画",
                "人物插画",
                ThemeEditorControlType::Image,
                "none",
                "none",
                None,
            ),
            ThemeEditorControl {
                min: Some(10.0),
                max: Some(100.0),
                ..make_ctrl(
                    "illustration-size",
                    "人物宽度",
                    "人物插画",
                    ThemeEditorControlType::Number,
                    "45%",
                    "45%",
                    Some("%"),
                )
            },
            ThemeEditorControl {
                min: Some(0.0),
                max: Some(100.0),
                ..make_ctrl(
                    "illustration-wash",
                    "人物蒙版",
                    "人物插画",
                    ThemeEditorControlType::Number,
                    "40%",
                    "55%",
                    Some("%"),
                )
            },
            ThemeEditorControl {
                min: Some(0.0),
                max: Some(80.0),
                ..make_ctrl(
                    "illustration-fade",
                    "左侧淡化范围",
                    "人物插画",
                    ThemeEditorControlType::Number,
                    "25%",
                    "25%",
                    Some("%"),
                )
            },
            make_ctrl(
                "illustration-position",
                "人物位置",
                "人物插画",
                ThemeEditorControlType::Text,
                "right center",
                "right center",
                None,
            ),
        ]);
        project.base.css.push_str("\nhtml {--workshop-illustration:none;--workshop-illustration-size:45%;--workshop-illustration-wash:40%;--workshop-illustration-fade:25%;--workshop-illustration-position:right center}\nhtml[data-theme='dark'] {--workshop-illustration-wash:55%}\n:is(.song-list,.streaming-content) {isolation:isolate}\n:is(.song-list,.streaming-content)::before {content:'';position:absolute;inset:0;z-index:-1;pointer-events:none;background-image:linear-gradient(color-mix(in srgb,var(--workshop-paper) var(--workshop-illustration-wash),transparent),color-mix(in srgb,var(--workshop-paper) var(--workshop-illustration-wash),transparent)),var(--workshop-illustration);background-size:var(--workshop-illustration-size) auto;background-position:var(--workshop-illustration-position);background-repeat:no-repeat;mask-image:linear-gradient(90deg,transparent,var(--workshop-paper) var(--workshop-illustration-fade))}");
    } else if template == "glass" {
        let mut modes = ThemeModes::default();
        modes.appearance = Some(crate::modes::AppearanceModeSettings {
            background_treatment: Some(crate::modes::ThemeBackgroundTreatment::Gradient),
            ..Default::default()
        });
        project.modes = Some(modes);
        project
            .tokens
            .pure_white
            .insert("surface.card".into(), "rgba(255,255,255,0.8)".into());
        project
            .tokens
            .dark
            .insert("surface.card".into(), "rgba(25,49,55,0.85)".into());
        project
            .values
            .pure_white
            .insert("card".into(), "rgba(248,252,250,0.8)".into());
        project
            .values
            .dark
            .insert("card".into(), "rgba(25,49,55,0.85)".into());
    } else if template == "high-contrast" {
        let mut modes = ThemeModes::default();
        modes.appearance = Some(crate::modes::AppearanceModeSettings {
            contrast_guard: Some(crate::color::ContrastGuardMode::Enforce),
            ..Default::default()
        });
        project.modes = Some(modes);
        for (k, v) in [
            ("color.neutral.900", "#111827"),
            ("surface.app", "#ffffff"),
            ("navigation.text", "#111827"),
            ("navigation.surface", "#ffffff"),
        ] {
            project.tokens.pure_white.insert(k.into(), v.into());
        }
        for (k, v) in [
            ("color.neutral.900", "#f8fafc"),
            ("surface.app", "#111827"),
            ("navigation.text", "#f8fafc"),
            ("navigation.surface", "#111827"),
        ] {
            project.tokens.dark.insert(k.into(), v.into());
        }
        project
            .values
            .pure_white
            .insert("paper".into(), "#ffffff".into());
        project.values.dark.insert("paper".into(), "#111827".into());
    } else if template == "compact" {
        let mut modes = ThemeModes::default();
        modes.library = Some(crate::modes::LibraryModeSettings {
            density: Some(crate::modes::ThemeLibraryDensity::Compact),
            ..Default::default()
        });
        project.modes = Some(modes);
        project
            .values
            .pure_white
            .insert("radius".into(), "8px".into());
        project.values.dark.insert("radius".into(), "8px".into());
    }

    project.base.editor = Some(ThemeEditorDescriptor {
        schema_version: 1,
        controls,
    });
    Ok(project)
}

// ---------------------------------------------------------------------------
// Compiler & Validator (`src/shared/themeWorkshopCompiler.ts`, `LayerCss`, `Validation`)
// ---------------------------------------------------------------------------

/// Result of `compile_workshop_theme`.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkshopCompiledTheme {
    pub css: String,
    pub structured: StructuredPluginTheme,
    pub variables: IndexMap<String, String>,
}

/// Validates a control value before CSS emission (`validateWorkshopValue`).
pub fn validate_workshop_value(control: &ThemeEditorControl, value: &str) -> ThemeResult<()> {
    if control.r#type == ThemeEditorControlType::Image {
        if value == "none" {
            return Ok(());
        }
        let inner = extract_css_url_data_image(value).ok_or_else(|| {
            ThemeError::InvalidWorkshopProject(format!("无效图片参数：{}", control.label))
        })?;
        if parse_image_data_url(inner).is_none() {
            return Err(ThemeError::InvalidWorkshopProject(format!(
                "无效图片参数：{}",
                control.label
            )));
        }
        return Ok(());
    }
    if value.chars().count() > 4096
        || has_unsafe_css_value_constructs(value)
        || value.to_ascii_lowercase().contains("<style")
        || value.to_ascii_lowercase().contains("</style")
    {
        return Err(ThemeError::InvalidWorkshopProject(format!(
            "无效参数：{}",
            control.label
        )));
    }
    match control.r#type {
        ThemeEditorControlType::Number => {
            let fallback_unit = extract_trailing_unit(&control.defaults.pure_white);
            let unit = control.unit.as_deref().unwrap_or(fallback_unit);
            let raw = if unit.is_empty() {
                value
            } else {
                value.strip_suffix(unit).unwrap_or("")
            };
            let number: f64 = raw.trim().parse().map_err(|_| {
                ThemeError::InvalidWorkshopProject(format!("无效数值：{}", control.label))
            })?;
            if raw.trim().is_empty()
                || !number.is_finite()
                || control.min.is_some_and(|m| number < m)
                || control.max.is_some_and(|m| number > m)
            {
                return Err(ThemeError::InvalidWorkshopProject(format!(
                    "无效数值：{}",
                    control.label
                )));
            }
        }
        ThemeEditorControlType::Color => {
            if !crate::color::is_theme_color(value) {
                return Err(ThemeError::InvalidWorkshopProject(format!(
                    "无效颜色：{}",
                    control.label
                )));
            }
        }
        ThemeEditorControlType::Select => {
            let valid = control
                .options
                .as_ref()
                .is_some_and(|opts| opts.iter().any(|o| o == value));
            if !valid {
                return Err(ThemeError::InvalidWorkshopProject(format!(
                    "无效选项：{}",
                    control.label
                )));
            }
        }
        ThemeEditorControlType::Boolean => {
            let checked = control.checked_value.as_deref().unwrap_or("1");
            let unchecked = control.unchecked_value.as_deref().unwrap_or("0");
            if value != checked && value != unchecked {
                return Err(ThemeError::InvalidWorkshopProject(format!(
                    "无效开关：{}",
                    control.label
                )));
            }
        }
        ThemeEditorControlType::Image | ThemeEditorControlType::Text => {}
    }

    if let Some(token_id) = &control.token {
        if normalize_theme_token_value(token_id, value).is_none() {
            return Err(ThemeError::InvalidWorkshopProject(format!(
                "无效标准参数：{}",
                control.label
            )));
        }
    }
    Ok(())
}

/// Emits CSS rules for every visible decoration layer across both tones (`compileWorkshopLayers`).
pub fn compile_workshop_layers(project: &WorkshopProject) -> String {
    let mut css = Vec::new();
    let Some(layers_by_tone) = &project.layers else {
        return String::new();
    };
    for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
        let tone_map = layers_by_tone.for_tone(tone);
        for (surface, layers) in tone_map {
            let host = format!(
                "html[data-theme='{}'] {}",
                tone.as_str(),
                surface.css_selector()
            );
            css.push(format!("{host}{{isolation:isolate;position:relative}}"));
            for (index, layer) in layers.iter().enumerate() {
                if !layer.visible {
                    continue;
                }
                let asset = layer.asset_id.as_ref().and_then(|aid| {
                    project
                        .assets
                        .as_ref()
                        .and_then(|list| list.iter().find(|a| a.id == *aid))
                });
                let image = match layer.kind {
                    WorkshopLayerKind::Gradient => format!(
                        "linear-gradient({}deg,{},{})",
                        format_num(layer.angle),
                        layer.color_start,
                        layer.color_end
                    ),
                    WorkshopLayerKind::Image => asset
                        .map(|a| format!("url('{}')", a.data_url))
                        .unwrap_or_else(|| "none".into()),
                };
                let selector = format!("{host} > .workshop-decoration > :nth-child({})", index + 1);
                let fade = &layer.fade;
                let crop = &layer.crop;
                let masks = format!(
                    "linear-gradient(to right,transparent,#000 {}%,#000 {}%,transparent),linear-gradient(to bottom,transparent,#000 {}%,#000 {}%,transparent)",
                    format_num(fade.left),
                    format_num(100.0 - fade.right),
                    format_num(fade.top),
                    format_num(100.0 - fade.bottom),
                );
                let scroll_expr = if layer.attachment == WorkshopLayerAttachment::Scroll {
                    "var(--te-workshop-scroll-y,0px)"
                } else {
                    "0px"
                };
                let fit_str = match layer.fit {
                    WorkshopLayerFit::Cover => "cover",
                    WorkshopLayerFit::Contain => "contain",
                };
                let bg_attach = if layer.attachment == WorkshopLayerAttachment::Scroll {
                    "local"
                } else {
                    "scroll"
                };
                css.push(format!(
                    "{selector}{{display:block;left:{}%;top:{}%;width:{}%;height:{}%;opacity:{};filter:blur({}px);transform:translate(-50%,calc(-50% - {scroll_expr})) scale({}) rotate({}deg);background-image:{image};background-size:{fit_str};background-position:center;background-repeat:no-repeat;mask-image:{masks};mask-composite:intersect;clip-path:inset({}% {}% {}% {}%);background-attachment:{bg_attach}}}",
                    format_num(layer.x),
                    format_num(layer.y),
                    format_num(layer.width),
                    format_num(layer.height),
                    format_num(layer.opacity),
                    format_num(layer.blur),
                    format_num(layer.scale),
                    format_num(layer.rotation),
                    format_num(crop.top),
                    format_num(crop.right),
                    format_num(crop.bottom),
                    format_num(crop.left),
                ));
                css.push(format!(
                    "{selector}::after{{content:'';position:absolute;inset:0;background:{};opacity:{}}}",
                    layer.mask_color,
                    format_num(layer.mask_opacity),
                ));
                if layer.condition != WorkshopLayerStateCondition::Always {
                    let condition = match layer.condition {
                        WorkshopLayerStateCondition::Empty => {
                            ":is(.empty-state,.empty-placeholder,.empty)"
                        }
                        WorkshopLayerStateCondition::Loading => {
                            ":is(.loading,.loading-state,.spinner)"
                        }
                        WorkshopLayerStateCondition::Done => ":is(.success,.completed)",
                        WorkshopLayerStateCondition::Listening => ":is(.playing,.is-playing)",
                        WorkshopLayerStateCondition::Always => "",
                    };
                    css.push(format!(
                        "{host}:not(:has({condition})):not([data-workshop-state='{}']) > .workshop-decoration > :nth-child({}){{display:none}}",
                        layer.condition.as_str(),
                        index + 1,
                    ));
                }
            }
        }
    }
    css.join("\n")
}

/// Compiles a `WorkshopProject` into final CSS and `StructuredPluginThemeV3` (`compileWorkshopTheme`).
pub fn compile_workshop_theme(project: &WorkshopProject) -> ThemeResult<WorkshopCompiledTheme> {
    let source = project.base.structured.as_ref();
    let build_variant = |tone: ThemeTone| -> Option<StructuredPluginVariant> {
        let mut tokens = source
            .and_then(|s| s.variants().for_tone(tone))
            .map(|v| v.tokens.clone())
            .unwrap_or_default();
        for (k, v) in normalize_theme_token_overrides(project.tokens.for_tone(tone)) {
            tokens.insert(k, v);
        }
        Some(StructuredPluginVariant { tokens })
    };

    let modes = project
        .modes
        .clone()
        .or_else(|| source.and_then(|s| s.modes().cloned()));
    let layout = match &project.layout {
        Some(None) => None,
        Some(Some(l)) => Some(l.clone()),
        None => source.and_then(|s| s.layout().cloned()),
    };

    let structured = match source {
        Some(StructuredPluginTheme::V3 {
            window_defaults,
            appearance_layers,
            appearance,
            tone_schedule,
            icon_assets,
            ..
        }) => StructuredPluginTheme::V3 {
            variants: StructuredPluginVariants {
                pure_white: build_variant(ThemeTone::PureWhite),
                dark: build_variant(ThemeTone::Dark),
            },
            modes,
            window_defaults: window_defaults.clone(),
            layout: layout.clone(),
            appearance_layers: appearance_layers.clone(),
            appearance: appearance.clone(),
            tone_schedule: *tone_schedule,
            icon_assets: icon_assets.clone(),
        },
        _ => StructuredPluginTheme::V3 {
            variants: StructuredPluginVariants {
                pure_white: build_variant(ThemeTone::PureWhite),
                dark: build_variant(ThemeTone::Dark),
            },
            modes,
            window_defaults: source.and_then(|s| s.window_defaults().cloned()),
            layout: layout.clone(),
            appearance_layers: None,
            appearance: None,
            tone_schedule: None,
            icon_assets: None,
        },
    };

    let replace_assets = |input: &str| -> String {
        let mut s = input.to_string();
        if let Some(assets) = &project.assets {
            for asset in assets {
                if let Some(orig) = &asset.original_data_url {
                    s = s.replace(orig, &asset.data_url);
                }
            }
        }
        s
    };

    let mut blocks = vec![replace_assets(&project.base.css)];
    let inherited_controls: BTreeSet<&str> = project
        .base
        .editor
        .as_ref()
        .map(|e| e.controls.iter().map(|c| c.id.as_str()).collect())
        .unwrap_or_default();

    for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
        let mut root_decls = IndexMap::new();
        for (k, v) in &project.base.variables {
            root_decls.insert(k.clone(), replace_assets(v));
        }
        if let Some(v) = structured.variants().for_tone(tone) {
            for (k, v) in theme_tokens_to_css_variables(&v.tokens) {
                root_decls.insert(k, v);
            }
        }
        for (k, v) in theme_shell_layout_to_css_variables(layout.as_ref()) {
            root_decls.insert(k, v);
        }
        blocks.push(emit_important_rule(tone, None, &root_decls));

        if let Some(editor) = project.active_editor() {
            for control in &editor.controls {
                let is_unlinked = project
                    .unlinked
                    .as_ref()
                    .and_then(|u| u.get(&control.id))
                    .copied()
                    .unwrap_or(false);
                let targets: Vec<(&str, Option<&str>)> = match (&control.targets, is_unlinked) {
                    (Some(t), true) => vec![
                        ("local", Some(t.local.as_str())),
                        ("streaming", Some(t.streaming.as_str())),
                    ],
                    _ => vec![("", control.selector.as_deref())],
                };
                for (target_name, selector) in targets {
                    let key = if target_name.is_empty() {
                        control.id.clone()
                    } else {
                        format!("{}.{target_name}", control.id)
                    };
                    let val_opt = project
                        .values
                        .for_tone(tone)
                        .get(&key)
                        .map(String::as_str)
                        .or_else(|| {
                            if project.editor.is_some()
                                && !inherited_controls.contains(control.id.as_str())
                            {
                                Some(control.defaults.for_tone(tone))
                            } else {
                                None
                            }
                        });
                    let Some(raw_val) = val_opt else {
                        continue;
                    };
                    let effective = replace_assets(raw_val);
                    validate_workshop_value(control, &effective)?;

                    if let Some(slot) = control.slot {
                        let slot_sel = workshop_image_slot_selector(slot);
                        let mut decls = IndexMap::new();
                        decls.insert("background-image".into(), effective.clone());
                        decls.insert("background-size".into(), "contain".into());
                        decls.insert("background-repeat".into(), "no-repeat".into());
                        decls.insert("background-position".into(), "center".into());
                        blocks.push(emit_important_rule(tone, Some(&slot_sel), &decls));
                        if effective != "none" {
                            let mut hide = IndexMap::new();
                            hide.insert("visibility".into(), "hidden".into());
                            blocks.push(emit_important_rule(
                                tone,
                                Some(&format!("{slot_sel} > *")),
                                &hide,
                            ));
                        }
                    } else if let Some(tok_id) = &control.token {
                        let mut tok_map = IndexMap::new();
                        tok_map.insert(tok_id.clone(), effective);
                        let vars = theme_tokens_to_css_variables(&tok_map);
                        blocks.push(emit_important_rule(tone, selector, &vars));
                    } else if let Some(var_name) = &control.variable {
                        let mut vars = IndexMap::new();
                        vars.insert(var_name.clone(), effective);
                        blocks.push(emit_important_rule(tone, selector, &vars));
                    }
                }
            }
        }
    }

    if let Some(fonts) = &project.fonts {
        for (family, asset_id) in fonts {
            if let Some(asset) = project.assets.as_ref().and_then(|list| {
                list.iter()
                    .find(|a| a.id == *asset_id && a.r#type == ThemeAssetType::Font)
            }) {
                blocks.push(format!(
                    "@font-face{{font-family:'workshop-{family}';src:url('{}') format('woff2');font-display:swap}}html:root[data-theme]{{--te-font-{family}:'workshop-{family}',sans-serif!important}}",
                    asset.data_url
                ));
            }
        }
    }

    blocks.push(compile_workshop_layers(project));
    blocks.push(project.css.clone());

    Ok(WorkshopCompiledTheme {
        css: blocks.join("\n"),
        structured,
        variables: IndexMap::new(),
    })
}

/// Returns only the compiled stylesheet string (`compileWorkshopProject`).
pub fn compile_workshop_project(project: &WorkshopProject) -> ThemeResult<String> {
    compile_workshop_theme(project).map(|compiled| compiled.css)
}

/// Emits runtime `data-te-*` attributes derived from `project` (`workshopRuntimeAttributes`).
pub fn workshop_runtime_attributes(project: &WorkshopProject) -> IndexMap<String, String> {
    let modes = project
        .modes
        .as_ref()
        .or_else(|| project.base.structured.as_ref().and_then(|s| s.modes()));
    let layout = match &project.layout {
        Some(None) => None,
        Some(Some(l)) => Some(l),
        None => project.base.structured.as_ref().and_then(|s| s.layout()),
    };
    let mut attrs = theme_modes_to_data_attributes(&resolve_theme_modes(modes, None));
    for (k, v) in theme_shell_layout_to_data_attributes(layout) {
        attrs.insert(k, v);
    }
    attrs
}

/// Flattens unlinked controls and freezes user edits into exported `defaults` (`exportWorkshopEditor`).
pub fn export_workshop_editor(project: &WorkshopProject) -> Option<ThemeEditorDescriptor> {
    let editor = project.active_editor()?;
    let mut controls = Vec::new();
    for control in &editor.controls {
        let is_unlinked = project
            .unlinked
            .as_ref()
            .and_then(|u| u.get(&control.id))
            .copied()
            .unwrap_or(false);
        let targets: Vec<(&str, Option<String>)> = match (&control.targets, is_unlinked) {
            (Some(t), true) => vec![
                ("local", Some(t.local.clone())),
                ("streaming", Some(t.streaming.clone())),
            ],
            _ => vec![("", control.selector.clone())],
        };
        for (target, selector) in targets {
            let id = if target.is_empty() {
                control.id.clone()
            } else {
                format!("{}.{target}", control.id)
            };
            let mut next = control.clone();
            next.id = id.clone();
            next.selector = selector;
            if !target.is_empty() {
                next.targets = None;
            }
            next.defaults = ToneDefaultValues {
                pure_white: project
                    .values
                    .pure_white
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| control.defaults.pure_white.clone()),
                dark: project
                    .values
                    .dark
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| control.defaults.dark.clone()),
            };
            controls.push(next);
        }
    }
    Some(ThemeEditorDescriptor {
        schema_version: 1,
        controls,
    })
}

/// Parses and validates a `.teworkshop` JSON payload (`<= 64 MiB`).
pub fn parse_teworkshop_bytes(bytes: &[u8]) -> ThemeResult<WorkshopProject> {
    if bytes.len() > MAX_TEWORKSHOP_BYTES {
        return Err(ThemeError::InvalidWorkshopProject(
            "project exceeds 64 MiB limit".into(),
        ));
    }
    let raw: serde_json::Value = serde_json::from_slice(bytes)?;
    if !is_workshop_project_json(&raw) {
        return Err(ThemeError::InvalidWorkshopProject(
            "invalid .teworkshop project schema".into(),
        ));
    }
    Ok(serde_json::from_value(raw)?)
}

/// Validates an untrusted JSON value against `isWorkshopProject` (`themeWorkshopValidation.ts`).
pub fn is_workshop_project_json(value: &serde_json::Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    if obj.get("schemaVersion").and_then(|v| v.as_u64()) != Some(1) {
        return false;
    }
    let Some(id) = obj.get("id").and_then(|v| v.as_str()) else {
        return false;
    };
    if id.len() != 36
        || !id
            .bytes()
            .all(|b| matches!(b, b'a'..=b'f' | b'0'..=b'9' | b'-'))
    {
        return false;
    }
    if obj.get("revision").and_then(|v| v.as_u64()).is_none() {
        return false;
    }
    for key in [
        "name",
        "author",
        "description",
        "version",
        "updatedAt",
        "css",
    ] {
        if obj.get(key).and_then(|v| v.as_str()).is_none() {
            return false;
        }
    }
    let name = obj.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let version = obj.get("version").and_then(|v| v.as_str()).unwrap_or("");
    if name.trim().is_empty() || name.chars().count() > 160 || !is_workshop_semver(version) {
        return false;
    }
    let Some(base) = obj.get("base").and_then(|v| v.as_object()) else {
        return false;
    };
    if base.get("author").and_then(|v| v.as_str()).is_none()
        || base.get("license").and_then(|v| v.as_str()).is_none()
        || base.get("css").and_then(|v| v.as_str()).is_none()
        || !is_safe_string_map(base.get("variables"))
    {
        return false;
    }
    if let Some(structured) = base.get("structured") {
        if !structured.is_null() && normalize_structured_plugin_theme_json(structured).is_none() {
            return false;
        }
    }
    if let Some(ed) = base.get("editor").filter(|v| !v.is_null()) {
        let raw_len = ed
            .get("controls")
            .and_then(|c| c.as_array())
            .map(|a| a.len());
        let norm_len = normalize_theme_editor_json(ed).map(|d| d.controls.len());
        if raw_len != norm_len {
            return false;
        }
    }
    if let Some(ed) = obj.get("editor").filter(|v| !v.is_null()) {
        let raw_len = ed
            .get("controls")
            .and_then(|c| c.as_array())
            .map(|a| a.len());
        let norm_len = normalize_theme_editor_json(ed).map(|d| d.controls.len());
        if raw_len != norm_len {
            return false;
        }
    }
    for container_key in ["values", "tokens"] {
        let Some(c) = obj.get(container_key).and_then(|v| v.as_object()) else {
            return false;
        };
        if !is_safe_string_map(c.get("pureWhite")) || !is_safe_string_map(c.get("dark")) {
            return false;
        }
    }
    if let Some(unlinked) = obj.get("unlinked").filter(|v| !v.is_null()) {
        let Some(uobj) = unlinked.as_object() else {
            return false;
        };
        if !uobj.values().all(|v| v.is_boolean()) {
            return false;
        }
    }
    if let Some(modes) = obj.get("modes").filter(|v| !v.is_null()) {
        if !modes.is_object() || !find_unsupported_theme_mode_ids(modes).is_empty() {
            return false;
        }
    }
    if let Some(fonts) = obj.get("fonts").filter(|v| !v.is_null()) {
        if !is_safe_string_map(Some(fonts)) {
            return false;
        }
        let Some(fobj) = fonts.as_object() else {
            return false;
        };
        if fobj
            .keys()
            .any(|k| !matches!(k.as_str(), "sans" | "display" | "rounded"))
        {
            return false;
        }
    }
    if let Some(layout) = obj.get("layout").filter(|v| !v.is_null()) {
        if normalize_theme_shell_layout_json(layout).is_none() {
            return false;
        }
    }
    if let Some(assets) = obj.get("assets").filter(|v| !v.is_null()) {
        let Some(arr) = assets.as_array() else {
            return false;
        };
        if arr.len() > MAX_WORKSHOP_ASSETS {
            return false;
        }
        for item in arr {
            let Some(aobj) = item.as_object() else {
                return false;
            };
            let asset_type = aobj.get("type").and_then(|v| v.as_str());
            if !matches!(asset_type, Some("image" | "font")) {
                return false;
            }
            for k in ["id", "name", "license", "source", "dataUrl"] {
                if aobj.get(k).and_then(|v| v.as_str()).is_none() {
                    return false;
                }
            }
            let data_url = aobj.get("dataUrl").and_then(|v| v.as_str()).unwrap_or("");
            let valid_data = match asset_type {
                Some("image") => parse_image_data_url(data_url).is_some(),
                Some("font") => parse_font_data_url(data_url).is_some(),
                _ => false,
            };
            if !valid_data {
                return false;
            }
            if let Some(orig) = aobj.get("originalDataUrl") {
                let Some(os) = orig.as_str() else {
                    return false;
                };
                if parse_image_data_url(os).is_none() && parse_font_data_url(os).is_none() {
                    return false;
                }
            }
        }
    }
    if let Some(layers) = obj.get("layers").filter(|v| !v.is_null()) {
        let Some(lobj) = layers.as_object() else {
            return false;
        };
        for tone_key in ["pureWhite", "dark"] {
            let Some(tobj) = lobj.get(tone_key).and_then(|v| v.as_object()) else {
                return false;
            };
            for (surface_key, entries) in tobj {
                if !WORKSHOP_SURFACES.iter().any(|s| s.as_str() == surface_key) {
                    return false;
                }
                let Some(arr) = entries.as_array() else {
                    return false;
                };
                if arr.len() > WORKSHOP_LAYER_LIMIT {
                    return false;
                }
                for raw_layer in arr {
                    let Ok(parsed_layer) =
                        serde_json::from_value::<WorkshopLayer>(raw_layer.clone())
                    else {
                        return false;
                    };
                    if !parsed_layer.is_valid() {
                        return false;
                    }
                }
            }
        }
    }

    true
}

// ---------------------------------------------------------------------------
// Workshop Diagnostics & Asset Validation (`themeWorkshopDiagnostics.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkshopDiagnosticKind {
    Project,
    Control,
    Token,
    Css,
    Asset,
    Layer,
    Layout,
    Mode,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkshopRepairAction {
    ResetControl,
    ResetToken,
    ClearReference,
    FixContrast,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopDiagnosticLocation {
    pub kind: WorkshopDiagnosticKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<ThemeTone>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<CssDiagnosticSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopDiagnostic {
    pub id: String,
    pub severity: CssDiagnosticSeverity,
    pub code: String,
    pub message: String,
    pub location: WorkshopDiagnosticLocation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair: Option<WorkshopRepairAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopDiagnosticReport {
    pub diagnostics: Vec<WorkshopDiagnostic>,
    pub errors: usize,
    pub warnings: usize,
}

/// Summarizes error/warning counts for a list of `WorkshopDiagnostic` items.
pub fn workshop_diagnostic_report(
    diagnostics: Vec<WorkshopDiagnostic>,
) -> WorkshopDiagnosticReport {
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == CssDiagnosticSeverity::Error)
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == CssDiagnosticSeverity::Warning)
        .count();
    WorkshopDiagnosticReport {
        diagnostics,
        errors,
        warnings,
    }
}

/// Runs full preflight diagnostics across metadata, editor controls, tokens, contrast pairs,
/// layers, modes, 4x4 layout, assets (size/license/magic bytes/unused), and `lightningcss` CSS.
pub fn diagnose_workshop_project(project: &WorkshopProject) -> WorkshopDiagnosticReport {
    let mut diagnostics = Vec::new();
    let mut add = |code: &str,
                   message: String,
                   location: WorkshopDiagnosticLocation,
                   severity: CssDiagnosticSeverity,
                   repair: Option<WorkshopRepairAction>| {
        let loc_json = serde_json::to_string(&location).unwrap_or_default();
        diagnostics.push(WorkshopDiagnostic {
            id: format!("{code}:{loc_json}"),
            severity,
            code: code.to_string(),
            message,
            location,
            repair,
        });
    };

    if project.name.trim().is_empty() || project.name.chars().count() > 160 {
        add(
            "project.name",
            "主题名称不能为空，且不能超过 160 个字符".into(),
            WorkshopDiagnosticLocation {
                kind: WorkshopDiagnosticKind::Project,
                id: Some("name".into()),
                tone: None,
                surface: None,
                line: None,
                column: None,
                source: None,
            },
            CssDiagnosticSeverity::Error,
            None,
        );
    }
    if !is_workshop_semver(&project.version) {
        add(
            "project.version",
            "版本请使用 1.0.0 或 1.0.0-beta 等格式".into(),
            WorkshopDiagnosticLocation {
                kind: WorkshopDiagnosticKind::Project,
                id: Some("version".into()),
                tone: None,
                surface: None,
                line: None,
                column: None,
                source: None,
            },
            CssDiagnosticSeverity::Error,
            None,
        );
    }

    let editor = project.active_editor();
    if let Some(ed) = editor {
        if let Ok(val) = serde_json::to_value(ed) {
            if normalize_theme_editor_json(&val).map(|n| n.controls.len())
                != Some(ed.controls.len())
            {
                add(
                    "editor.descriptor",
                    "参数声明包含重复 ID、无效绑定或不支持的配置".into(),
                    WorkshopDiagnosticLocation {
                        kind: WorkshopDiagnosticKind::Control,
                        id: None,
                        tone: None,
                        surface: None,
                        line: None,
                        column: None,
                        source: None,
                    },
                    CssDiagnosticSeverity::Error,
                    None,
                );
            }
        }
    }

    let control_ids: BTreeSet<&str> = editor
        .map(|e| e.controls.iter().map(|c| c.id.as_str()).collect())
        .unwrap_or_default();

    for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
        if let Some(ed) = editor {
            for control in &ed.controls {
                let is_unlinked = project
                    .unlinked
                    .as_ref()
                    .and_then(|u| u.get(&control.id))
                    .copied()
                    .unwrap_or(false);
                let keys = if control.targets.is_some() && is_unlinked {
                    vec![
                        format!("{}.local", control.id),
                        format!("{}.streaming", control.id),
                    ]
                } else {
                    vec![control.id.clone()]
                };
                for key in keys {
                    let val = project
                        .values
                        .for_tone(tone)
                        .get(&key)
                        .map(String::as_str)
                        .unwrap_or_else(|| control.defaults.for_tone(tone));
                    if let Err(err) = validate_workshop_value(control, val) {
                        add(
                            "control.value",
                            err.to_string(),
                            WorkshopDiagnosticLocation {
                                kind: WorkshopDiagnosticKind::Control,
                                id: Some(key),
                                tone: Some(tone),
                                surface: None,
                                line: None,
                                column: None,
                                source: None,
                            },
                            CssDiagnosticSeverity::Error,
                            Some(WorkshopRepairAction::ResetControl),
                        );
                    }
                }
            }
        }
        for id in project.values.for_tone(tone).keys() {
            let base_id = id
                .strip_suffix(".local")
                .or_else(|| id.strip_suffix(".streaming"))
                .unwrap_or(id);
            if !control_ids.contains(id.as_str()) && !control_ids.contains(base_id) {
                add(
                    "control.orphan",
                    format!("参数 {id} 已失效，可以清理"),
                    WorkshopDiagnosticLocation {
                        kind: WorkshopDiagnosticKind::Control,
                        id: Some(id.clone()),
                        tone: Some(tone),
                        surface: None,
                        line: None,
                        column: None,
                        source: None,
                    },
                    CssDiagnosticSeverity::Warning,
                    Some(WorkshopRepairAction::ResetControl),
                );
            }
        }
        for (id, value) in project.tokens.for_tone(tone) {
            if normalize_theme_token_value(id, value).is_none() {
                add(
                    "token.value",
                    format!("标准外观 {id} 的值无效"),
                    WorkshopDiagnosticLocation {
                        kind: WorkshopDiagnosticKind::Token,
                        id: Some(id.clone()),
                        tone: Some(tone),
                        surface: None,
                        line: None,
                        column: None,
                        source: None,
                    },
                    CssDiagnosticSeverity::Error,
                    Some(WorkshopRepairAction::ResetToken),
                );
            }
        }

        let mut tokens = twilight_default_tokens(tone);
        if let Some(variant) = project
            .base
            .structured
            .as_ref()
            .and_then(|s| s.variants().for_tone(tone))
        {
            for (k, v) in &variant.tokens {
                tokens.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in project.tokens.for_tone(tone) {
            tokens.insert(k.clone(), v.clone());
        }
        if let Some(ed) = editor {
            for control in &ed.controls {
                if let (Some(tok_id), None, Some(val)) = (
                    &control.token,
                    &control.selector,
                    project.values.for_tone(tone).get(&control.id),
                ) {
                    tokens.insert(tok_id.clone(), val.clone());
                }
            }
        }
        for (fg_id, bg_id) in [
            ("color.neutral.900", "surface.app"),
            ("settings.text.primary", "surface.settings"),
            ("navigation.text", "navigation.surface"),
        ] {
            if let (Some(fg), Some(bg), Some(canvas)) = (
                tokens.get(fg_id),
                tokens.get(bg_id),
                tokens.get("surface.app"),
            ) {
                if let Some(ratio) = theme_contrast_ratio(fg, bg, canvas) {
                    if ratio < 4.5 {
                        let label = get_theme_token_definition(fg_id)
                            .map(|d| d.label)
                            .unwrap_or(fg_id);
                        add(
                            "contrast.tokens",
                            format!("{label} 对比度为 {ratio:.2}:1，建议至少 4.5:1"),
                            WorkshopDiagnosticLocation {
                                kind: WorkshopDiagnosticKind::Token,
                                id: Some(fg_id.into()),
                                tone: Some(tone),
                                surface: None,
                                line: None,
                                column: None,
                                source: None,
                            },
                            CssDiagnosticSeverity::Warning,
                            Some(WorkshopRepairAction::FixContrast),
                        );
                    }
                }
            }
        }

        if let Some(layers_by_tone) = &project.layers {
            for (surface, layers) in layers_by_tone.for_tone(tone) {
                for layer in layers {
                    if layer.kind == WorkshopLayerKind::Image {
                        let has_asset = layer.asset_id.as_ref().is_some_and(|aid| {
                            project.assets.as_ref().is_some_and(|list| {
                                list.iter()
                                    .any(|a| a.id == *aid && a.r#type == ThemeAssetType::Image)
                            })
                        });
                        if !has_asset {
                            add(
                                "layer.asset",
                                format!("{} 尚未选择有效图片", layer.name),
                                WorkshopDiagnosticLocation {
                                    kind: WorkshopDiagnosticKind::Layer,
                                    id: Some(layer.id.clone()),
                                    tone: Some(tone),
                                    surface: Some(surface.as_str().into()),
                                    line: None,
                                    column: None,
                                    source: None,
                                },
                                if layer.visible {
                                    CssDiagnosticSeverity::Error
                                } else {
                                    CssDiagnosticSeverity::Warning
                                },
                                Some(WorkshopRepairAction::ClearReference),
                            );
                        }
                    }
                    if layer.visible && layer.blur > 20.0 {
                        add(
                            "layer.blur",
                            format!("{} 使用较强模糊，请检查预览性能", layer.name),
                            WorkshopDiagnosticLocation {
                                kind: WorkshopDiagnosticKind::Layer,
                                id: Some(layer.id.clone()),
                                tone: Some(tone),
                                surface: Some(surface.as_str().into()),
                                line: None,
                                column: None,
                                source: None,
                            },
                            CssDiagnosticSeverity::Info,
                            None,
                        );
                    }
                }
            }
        }
    }

    if let Some(modes) = &project.modes {
        if let Ok(val) = serde_json::to_value(modes) {
            for id in find_unsupported_theme_mode_ids(&val) {
                add(
                    "mode.invalid",
                    format!("不支持的组件模式：{id}"),
                    WorkshopDiagnosticLocation {
                        kind: WorkshopDiagnosticKind::Mode,
                        id: Some(id),
                        tone: None,
                        surface: None,
                        line: None,
                        column: None,
                        source: None,
                    },
                    CssDiagnosticSeverity::Error,
                    None,
                );
            }
        }
    }
    if let Some(Some(layout)) = &project.layout {
        if let Ok(val) = serde_json::to_value(layout) {
            for id in find_invalid_theme_shell_layout_fields(&val) {
                add(
                    "layout.invalid",
                    format!("无效窗口布局：{id}"),
                    WorkshopDiagnosticLocation {
                        kind: WorkshopDiagnosticKind::Layout,
                        id: Some(id),
                        tone: None,
                        surface: None,
                        line: None,
                        column: None,
                        source: None,
                    },
                    CssDiagnosticSeverity::Error,
                    None,
                );
            }
        }
    }
    if let Some(fonts) = &project.fonts {
        for (family, id) in fonts {
            let exists = project.assets.as_ref().is_some_and(|list| {
                list.iter()
                    .any(|a| a.id == *id && a.r#type == ThemeAssetType::Font)
            });
            if !exists {
                add(
                    "font.asset",
                    format!("字体 {family} 引用了不存在的素材"),
                    WorkshopDiagnosticLocation {
                        kind: WorkshopDiagnosticKind::Asset,
                        id: Some(family.clone()),
                        tone: None,
                        surface: None,
                        line: None,
                        column: None,
                        source: None,
                    },
                    CssDiagnosticSeverity::Error,
                    Some(WorkshopRepairAction::ClearReference),
                );
            }
        }
    }

    let mut asset_ids = BTreeSet::new();
    for asset in project.assets.as_deref().unwrap_or(&[]) {
        if !asset_ids.insert(asset.id.clone()) {
            add(
                "asset.duplicate",
                format!("素材 ID 重复：{}", asset.name),
                WorkshopDiagnosticLocation {
                    kind: WorkshopDiagnosticKind::Asset,
                    id: Some(asset.id.clone()),
                    tone: None,
                    surface: None,
                    line: None,
                    column: None,
                    source: None,
                },
                CssDiagnosticSeverity::Error,
                None,
            );
        }
        if asset.decoded_byte_len() > MAX_WORKSHOP_ASSET_BYTES {
            add(
                "asset.size",
                format!("{} 超过单个素材 16 MB 上限", asset.name),
                WorkshopDiagnosticLocation {
                    kind: WorkshopDiagnosticKind::Asset,
                    id: Some(asset.id.clone()),
                    tone: None,
                    surface: None,
                    line: None,
                    column: None,
                    source: None,
                },
                CssDiagnosticSeverity::Error,
                None,
            );
        }
        if !validate_workshop_asset_encoding(asset) {
            add(
                "asset.decode",
                format!("{} 素材编码无效，请替换素材", asset.name),
                WorkshopDiagnosticLocation {
                    kind: WorkshopDiagnosticKind::Asset,
                    id: Some(asset.id.clone()),
                    tone: None,
                    surface: None,
                    line: None,
                    column: None,
                    source: None,
                },
                CssDiagnosticSeverity::Error,
                None,
            );
        }
        if asset.license.trim().is_empty() {
            add(
                "asset.license",
                format!("{} 尚未填写许可或署名", asset.name),
                WorkshopDiagnosticLocation {
                    kind: WorkshopDiagnosticKind::Asset,
                    id: Some(asset.id.clone()),
                    tone: None,
                    surface: None,
                    line: None,
                    column: None,
                    source: None,
                },
                CssDiagnosticSeverity::Warning,
                None,
            );
        }
        if workshop_asset_references(project, asset).is_empty() {
            add(
                "asset.unused",
                format!("{} 尚未使用", asset.name),
                WorkshopDiagnosticLocation {
                    kind: WorkshopDiagnosticKind::Asset,
                    id: Some(asset.id.clone()),
                    tone: None,
                    surface: None,
                    line: None,
                    column: None,
                    source: None,
                },
                CssDiagnosticSeverity::Info,
                None,
            );
        }
    }

    for css_diag in diagnose_workshop_css(&project.base.css, CssDiagnosticSource::Base)
        .into_iter()
        .chain(diagnose_workshop_css(
            &project.css,
            CssDiagnosticSource::Draft,
        ))
    {
        diagnostics.push(WorkshopDiagnostic {
            id: css_diag.id,
            code: css_diag.code,
            message: css_diag.message,
            severity: css_diag.severity,
            location: WorkshopDiagnosticLocation {
                kind: WorkshopDiagnosticKind::Css,
                id: None,
                tone: None,
                surface: None,
                line: Some(css_diag.line),
                column: Some(css_diag.column),
                source: Some(css_diag.source),
            },
            repair: None,
        });
    }

    workshop_diagnostic_report(diagnostics)
}

/// Returns all UI locations where `asset` is referenced (`workshopAssetReferences`).
pub fn workshop_asset_references(project: &WorkshopProject, asset: &WorkshopAsset) -> Vec<String> {
    let mut refs = Vec::new();
    if let Some(fonts) = &project.fonts {
        for (family, id) in fonts {
            if id == &asset.id {
                refs.push(format!("字体 · {family}"));
            }
        }
    }
    for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
        let tone_label = if tone == ThemeTone::Dark {
            "深色"
        } else {
            "浅色"
        };
        if let Some(layers) = &project.layers {
            for (surface, entries) in layers.for_tone(tone) {
                for layer in entries {
                    if layer.asset_id.as_deref() == Some(asset.id.as_str()) {
                        refs.push(format!(
                            "{tone_label} · {} · {}",
                            surface.as_str(),
                            layer.name
                        ));
                    }
                }
            }
        }
        for (id, value) in project.values.for_tone(tone) {
            if value.contains(&asset.data_url) {
                refs.push(format!("{tone_label} · {id}"));
            }
        }
    }
    if let Some(editor) = project.active_editor() {
        for control in &editor.controls {
            if control.defaults.pure_white.contains(&asset.data_url)
                || control.defaults.dark.contains(&asset.data_url)
            {
                refs.push(format!("参数默认值 · {}", control.label));
            }
        }
    }
    if project.css.contains(&asset.data_url) {
        refs.push("高级 CSS".into());
    }
    let original = asset
        .original_data_url
        .as_deref()
        .unwrap_or(&asset.data_url);
    if project.base.css.contains(original)
        || project
            .base
            .variables
            .values()
            .any(|v| v.contains(original))
    {
        refs.push("来源样式".into());
    }
    refs
}

/// Applies automatic repair (`reset-control`, `reset-token`, `fix-contrast`, `clear-reference`)
/// matching `repairWorkshopDiagnostic` in `themeWorkshopEditing.ts`.
pub fn repair_workshop_diagnostic(
    project: &WorkshopProject,
    diagnostic: &WorkshopDiagnostic,
) -> WorkshopProject {
    let mut next = project.clone();
    let Some(id) = diagnostic.location.id.as_deref() else {
        return next;
    };
    let tone = diagnostic.location.tone.unwrap_or(ThemeTone::PureWhite);
    match diagnostic.repair {
        Some(WorkshopRepairAction::ResetControl) => {
            next.values.for_tone_mut(tone).shift_remove(id);
        }
        Some(WorkshopRepairAction::ResetToken) => {
            next.tokens.for_tone_mut(tone).shift_remove(id);
        }
        Some(WorkshopRepairAction::FixContrast) => {
            let mut merged = twilight_default_tokens(tone);
            if let Some(variant) = next
                .base
                .structured
                .as_ref()
                .and_then(|s| s.variants().for_tone(tone))
            {
                for (k, v) in &variant.tokens {
                    merged.insert(k.clone(), v.clone());
                }
            }
            for (k, v) in next.tokens.for_tone(tone) {
                merged.insert(k.clone(), v.clone());
            }
            let bg_id = match id {
                "navigation.text" => "navigation.surface",
                "settings.text.primary" => "surface.settings",
                _ => "surface.app",
            };
            if let (Some(fg), Some(bg)) = (merged.get(id), merged.get(bg_id)) {
                let fixed = ensure_theme_text_contrast(fg, bg, 4.5, "#ffffff");
                next.tokens
                    .for_tone_mut(tone)
                    .insert(id.to_string(), fixed.clone());
                if let Some(ed) = project.active_editor() {
                    for control in &ed.controls {
                        if control.token.as_deref() == Some(id) && control.selector.is_none() {
                            next.values
                                .for_tone_mut(tone)
                                .insert(control.id.clone(), fixed.clone());
                        }
                    }
                }
            }
        }
        Some(WorkshopRepairAction::ClearReference) => {
            if diagnostic.location.kind == WorkshopDiagnosticKind::Asset {
                if let Some(fonts) = &mut next.fonts {
                    fonts.shift_remove(id);
                }
            } else if diagnostic.location.kind == WorkshopDiagnosticKind::Layer {
                if let (Some(surf_str), Some(layers_by_tone)) =
                    (&diagnostic.location.surface, &mut next.layers)
                {
                    for (surface, list) in layers_by_tone.for_tone_mut(tone) {
                        if surface.as_str() == surf_str {
                            for layer in list.iter_mut() {
                                if layer.id == id {
                                    layer.asset_id = None;
                                    layer.visible = false;
                                }
                            }
                        }
                    }
                }
            }
        }
        None => {}
    }
    next
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn validate_workshop_asset_encoding(asset: &WorkshopAsset) -> bool {
    match asset.r#type {
        ThemeAssetType::Font => {
            let Some(b64) = parse_font_data_url(&asset.data_url) else {
                return false;
            };
            BASE64_STANDARD
                .decode(b64)
                .map(|bytes| is_valid_woff2_container(&bytes))
                .unwrap_or(false)
        }
        ThemeAssetType::Image => {
            let Some((ext, b64)) = parse_image_data_url(&asset.data_url) else {
                return false;
            };
            BASE64_STANDARD
                .decode(b64)
                .map(|bytes| is_valid_asset_magic_bytes(&bytes, ext))
                .unwrap_or(false)
        }
    }
}

fn emit_important_rule(
    tone: ThemeTone,
    selector: Option<&str>,
    declarations: &IndexMap<String, String>,
) -> String {
    let root = format!("html[data-theme='{}']", tone.as_str());
    let target = match selector {
        None | Some("") | Some("html") | Some(":root") => root,
        Some(sel) => format!("{root} {sel}"),
    };
    let body = declarations
        .iter()
        .map(|(k, v)| format!("{k}:{v} !important"))
        .collect::<Vec<_>>()
        .join(";");
    format!("{target} {{{body}}}")
}

fn extract_trailing_unit(value: &str) -> &str {
    let idx = value
        .rfind(|c: char| !c.is_ascii_alphabetic() && c != '%')
        .map(|i| i + 1)
        .unwrap_or(0);
    &value[idx..]
}

fn extract_css_url_data_image(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    let rest = trimmed.strip_prefix("url(")?.strip_suffix(')')?.trim();
    let inner = rest
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
        .unwrap_or(rest);
    if inner.starts_with("data:image/") {
        Some(inner)
    } else {
        None
    }
}

fn is_bounded_str(s: &str, max_chars: usize) -> bool {
    !s.is_empty() && s.chars().count() <= max_chars
}

fn is_valid_css_var_name(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("--") else {
        return false;
    };
    !rest.is_empty()
        && rest.len() <= 128
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_safe_selector(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    is_bounded_str(s, 1024)
        && !s.contains(['{', '}', ';'])
        && !lower.contains("<style")
        && !lower.contains("</style")
}

fn is_workshop_semver(version: &str) -> bool {
    let (core, pre) = match version.split_once('-') {
        Some((c, p)) => {
            if p.is_empty()
                || !p
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
            {
                return false;
            }
            (c, Some(p))
        }
        None => (version, None),
    };
    let _ = pre;
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn is_safe_string_map(value: Option<&serde_json::Value>) -> bool {
    let Some(obj) = value.and_then(|v| v.as_object()) else {
        return false;
    };
    obj.iter().all(|(k, v)| {
        !matches!(k.as_str(), "__proto__" | "constructor" | "prototype") && v.is_string()
    })
}

fn format_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}
