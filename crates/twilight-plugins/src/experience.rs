//! Declarative GPUI plugin experience trees (`ExperienceUiSchema`), legacy experience
//! manifest normalization, IPC request rate/permission guards, and plugin settings schemas.

use crate::error::{PluginError, Result};
use crate::types::{TwilightPluginPermission, TwilightPluginType};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_EXPERIENCES_PER_PLUGIN: usize = 8;
pub const MAX_UI_TREE_DEPTH: usize = 16;
pub const MAX_UI_TREE_NODES: usize = 512;

fn is_valid_experience_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && id.len() <= 64
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn is_valid_experience_html_entry(entry: &str) -> bool {
    !entry.is_empty()
        && entry.ends_with(".html")
        && entry
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '/' | '-' | '.'))
        && !entry.contains("..")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExperienceLaunch {
    Page,
    Panel,
    Sidebar,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceSidebarOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// Declarative GPUI widget tree replacing WebView2 HTML bundles in the Rust rewrite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceUiSchema {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub state: BTreeMap<String, Value>,
    pub root: ExperienceWidget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetTone {
    Default,
    Muted,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AxisAlign {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AxisJustify {
    Start,
    Center,
    End,
    SpaceBetween,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectWidgetOption {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabPaneNode {
    pub id: String,
    pub label: String,
    pub content: Box<ExperienceWidget>,
}

/// Complete declarative widget set rendered natively by GPUI (`twilight-ui`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExperienceWidget {
    Column {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        padding: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<AxisAlign>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        justify: Option<AxisJustify>,
        #[serde(default)]
        children: Vec<ExperienceWidget>,
    },
    Row {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        padding: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<AxisAlign>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        justify: Option<AxisJustify>,
        #[serde(default)]
        wrap: bool,
        #[serde(default)]
        children: Vec<ExperienceWidget>,
    },
    Grid {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        columns: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        padding: Option<u16>,
        #[serde(default)]
        children: Vec<ExperienceWidget>,
    },
    Stack {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        padding: Option<u16>,
        #[serde(default)]
        children: Vec<ExperienceWidget>,
    },
    Card {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subtitle: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        padding: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<WidgetTone>,
        #[serde(default)]
        children: Vec<ExperienceWidget>,
    },
    ScrollView {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, alias = "maxHeight", skip_serializing_if = "Option::is_none")]
        max_height: Option<u16>,
        child: Box<ExperienceWidget>,
    },
    VirtualList {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(alias = "bindItems")]
        bind_items: String,
        #[serde(default, alias = "itemHeight", skip_serializing_if = "Option::is_none")]
        item_height: Option<u16>,
        #[serde(default, alias = "maxItems", skip_serializing_if = "Option::is_none")]
        max_items: Option<u32>,
        #[serde(default, alias = "emptyText", skip_serializing_if = "Option::is_none")]
        empty_text: Option<String>,
        #[serde(alias = "itemTemplate")]
        item_template: Box<ExperienceWidget>,
    },
    Text {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        value: String,
        #[serde(default, alias = "bindKey", skip_serializing_if = "Option::is_none")]
        bind_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<u16>,
        #[serde(default)]
        bold: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<WidgetTone>,
        #[serde(default)]
        truncate: bool,
    },
    Icon {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<WidgetTone>,
    },
    Badge {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<WidgetTone>,
    },
    CoverImage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        src: Option<String>,
        #[serde(default, alias = "bindKey", skip_serializing_if = "Option::is_none")]
        bind_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<u16>,
    },
    Button {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        label: String,
        #[serde(alias = "actionId")]
        action_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<WidgetTone>,
        #[serde(default)]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload: Option<Value>,
    },
    Toggle {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        label: String,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId", skip_serializing_if = "Option::is_none")]
        action_id: Option<String>,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        disabled: bool,
    },
    Slider {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId", skip_serializing_if = "Option::is_none")]
        action_id: Option<String>,
        min: f64,
        max: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<f64>,
        value: f64,
        #[serde(default)]
        disabled: bool,
    },
    TextInput {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "submitActionId", skip_serializing_if = "Option::is_none")]
        submit_action_id: Option<String>,
        #[serde(default)]
        secret: bool,
        #[serde(default)]
        disabled: bool,
    },
    Select {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId", skip_serializing_if = "Option::is_none")]
        action_id: Option<String>,
        options: Vec<SelectWidgetOption>,
        #[serde(default)]
        disabled: bool,
    },
    Tabs {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId", skip_serializing_if = "Option::is_none")]
        action_id: Option<String>,
        tabs: Vec<TabPaneNode>,
    },
    Progress {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        value: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
        #[serde(default, alias = "bindKey", skip_serializing_if = "Option::is_none")]
        bind_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Spacer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<u16>,
        #[serde(default)]
        flex: bool,
    },
    Divider {
        #[serde(default)]
        vertical: bool,
    },
    ShaderSlot {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(alias = "effectId")]
        effect_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u16>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        uniforms: BTreeMap<String, f32>,
    },
}

impl ExperienceUiSchema {
    /// Validates depth, node count, and non-empty interactive identifiers so UI trees render safely.
    pub fn validate(&self) -> Result<()> {
        if self.version != 1 {
            return Err(PluginError::InvalidInput(format!(
                "unsupported ExperienceUiSchema version {} (expected 1)",
                self.version
            )));
        }
        let mut total_nodes = 0usize;
        validate_widget(&self.root, 1, &mut total_nodes)
    }
}

fn validate_widget(widget: &ExperienceWidget, depth: usize, total_nodes: &mut usize) -> Result<()> {
    if depth > MAX_UI_TREE_DEPTH {
        return Err(PluginError::InvalidInput(format!(
            "ExperienceUiSchema depth exceeds max {MAX_UI_TREE_DEPTH}"
        )));
    }
    *total_nodes += 1;
    if *total_nodes > MAX_UI_TREE_NODES {
        return Err(PluginError::InvalidInput(format!(
            "ExperienceUiSchema node count exceeds max {MAX_UI_TREE_NODES}"
        )));
    }

    match widget {
        ExperienceWidget::Column { children, .. }
        | ExperienceWidget::Row { children, .. }
        | ExperienceWidget::Stack { children, .. }
        | ExperienceWidget::Card { children, .. } => {
            for child in children {
                validate_widget(child, depth + 1, total_nodes)?;
            }
        }
        ExperienceWidget::Grid {
            columns, children, ..
        } => {
            if *columns == 0 || *columns > 24 {
                return Err(PluginError::InvalidInput(
                    "ExperienceWidget::Grid columns must be within 1..=24".into(),
                ));
            }
            for child in children {
                validate_widget(child, depth + 1, total_nodes)?;
            }
        }
        ExperienceWidget::ScrollView { child, .. } => {
            validate_widget(child, depth + 1, total_nodes)?;
        }
        ExperienceWidget::VirtualList {
            bind_items,
            item_template,
            ..
        } => {
            if bind_items.trim().is_empty() {
                return Err(PluginError::InvalidInput(
                    "ExperienceWidget::VirtualList requires non-empty bindItems".into(),
                ));
            }
            validate_widget(item_template, depth + 1, total_nodes)?;
        }
        ExperienceWidget::Button { action_id, .. } => {
            if action_id.trim().is_empty() {
                return Err(PluginError::InvalidInput(
                    "ExperienceWidget::Button requires non-empty actionId".into(),
                ));
            }
        }
        ExperienceWidget::Slider {
            min,
            max,
            bind_key,
            step,
            ..
        } => {
            if bind_key.trim().is_empty() {
                return Err(PluginError::InvalidInput(
                    "ExperienceWidget::Slider requires non-empty bindKey".into(),
                ));
            }
            if !min.is_finite() || !max.is_finite() || min >= max {
                return Err(PluginError::InvalidInput(
                    "ExperienceWidget::Slider requires finite min < max".into(),
                ));
            }
            if let Some(s) = step
                && (!s.is_finite() || *s <= 0.0)
            {
                return Err(PluginError::InvalidInput(
                    "ExperienceWidget::Slider step must be > 0".into(),
                ));
            }
        }
        ExperienceWidget::Toggle { bind_key, .. }
        | ExperienceWidget::TextInput { bind_key, .. }
        | ExperienceWidget::Select { bind_key, .. } => {
            if bind_key.trim().is_empty() {
                return Err(PluginError::InvalidInput(
                    "Experience interactive widget requires non-empty bindKey".into(),
                ));
            }
        }
        ExperienceWidget::Tabs { bind_key, tabs, .. } => {
            if bind_key.trim().is_empty() || tabs.is_empty() {
                return Err(PluginError::InvalidInput(
                    "ExperienceWidget::Tabs requires non-empty bindKey and tabs".into(),
                ));
            }
            let mut ids = BTreeSet::new();
            for tab in tabs {
                if tab.id.trim().is_empty() || !ids.insert(tab.id.as_str()) {
                    return Err(PluginError::InvalidInput(
                        "ExperienceWidget::Tabs contains empty or duplicate tab id".into(),
                    ));
                }
                validate_widget(&tab.content, depth + 1, total_nodes)?;
            }
        }
        ExperienceWidget::ShaderSlot { effect_id, .. } => {
            if effect_id.trim().is_empty() {
                return Err(PluginError::InvalidInput(
                    "ExperienceWidget::ShaderSlot requires non-empty effectId".into(),
                ));
            }
        }
        ExperienceWidget::Text { .. }
        | ExperienceWidget::Icon { .. }
        | ExperienceWidget::Badge { .. }
        | ExperienceWidget::CoverImage { .. }
        | ExperienceWidget::Progress { .. }
        | ExperienceWidget::Spacer { .. }
        | ExperienceWidget::Divider { .. } => {}
    }

    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginExperience {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_schema: Option<ExperienceUiSchema>,
    pub bridge_version: u32,
    pub launch: ExperienceLaunch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<ExperienceSidebarOptions>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceActionEvent {
    pub experience_id: String,
    pub action_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

/// Validates and normalizes `contributes.experiences` from a `plugin.json` manifest.
/// Supports both legacy HTML `entry` (sandbox-stripped relative path) and native declarative GPUI `uiSchema`.
pub fn normalize_experiences(
    api_version: u32,
    plugin_type: &[TwilightPluginType],
    permissions: &[TwilightPluginPermission],
    contributes: Option<&Value>,
) -> Result<Vec<PluginExperience>> {
    let Some(raw_experiences) = contributes
        .and_then(Value::as_object)
        .and_then(|c| c.get("experiences"))
    else {
        return Ok(Vec::new());
    };
    let Some(arr) = raw_experiences.as_array() else {
        return Err(PluginError::InvalidInput(
            "plugin.json contributes.experiences 必须是数组".into(),
        ));
    };
    if arr.is_empty() {
        return Ok(Vec::new());
    }
    if api_version < 4 {
        return Err(PluginError::InvalidInput(
            "声明 contributes.experiences 要求 apiVersion >= 4".into(),
        ));
    }
    if !plugin_type.contains(&TwilightPluginType::Ui) {
        return Err(PluginError::InvalidInput(
            "声明 contributes.experiences 要求 plugin.type 包含 \"ui\"".into(),
        ));
    }
    if !permissions.contains(&TwilightPluginPermission::UiInject) {
        return Err(PluginError::InvalidInput(
            "声明 contributes.experiences 要求申请 \"ui:inject\" 权限".into(),
        ));
    }
    if arr.len() > MAX_EXPERIENCES_PER_PLUGIN {
        return Err(PluginError::InvalidInput(format!(
            "contributes.experiences 最多允许 {MAX_EXPERIENCES_PER_PLUGIN} 个体验"
        )));
    }

    let mut seen_ids = BTreeSet::new();
    let mut normalized = Vec::with_capacity(arr.len());

    for item in arr {
        let Some(obj) = item.as_object() else {
            return Err(PluginError::InvalidInput(
                "contributes.experiences 每一项必须是对象".into(),
            ));
        };
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                PluginError::InvalidInput("contributes.experiences[].id 必须是非空字符串".into())
            })?;
        if !is_valid_experience_id(id) {
            return Err(PluginError::InvalidInput(format!(
                "非法 experience id: {id}"
            )));
        }
        if !seen_ids.insert(id.to_string()) {
            return Err(PluginError::InvalidInput(format!(
                "重复的 experience id: {id}"
            )));
        }

        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                PluginError::InvalidInput(format!(
                    "contributes.experiences[{id}].name 必须是非空字符串"
                ))
            })?;

        let entry = match obj.get("entry").and_then(Value::as_str) {
            Some(raw) => {
                let norm = raw.trim().replace('\\', "/");
                if norm.is_empty()
                    || norm.starts_with('/')
                    || norm.contains("..")
                    || !is_valid_experience_html_entry(&norm)
                {
                    return Err(PluginError::Security(format!(
                        "contributes.experiences[{id}].entry 必须是插件内 .html 相对路径"
                    )));
                }
                Some(norm)
            }
            None => None,
        };

        let ui_schema = match obj.get("uiSchema") {
            None | Some(Value::Null) => None,
            Some(val) => {
                let parsed: ExperienceUiSchema = serde_json::from_value(val.clone())?;
                parsed.validate()?;
                Some(parsed)
            }
        };

        if entry.is_none() && ui_schema.is_none() {
            return Err(PluginError::InvalidInput(format!(
                "contributes.experiences[{id}] 必须提供 entry 或 uiSchema"
            )));
        }

        let bridge_version = match obj.get("bridgeVersion") {
            None | Some(Value::Null) => 1,
            Some(v) => {
                let n = v.as_u64().ok_or_else(|| {
                    PluginError::InvalidInput(format!(
                        "contributes.experiences[{id}].bridgeVersion 必须是正整数"
                    ))
                })?;
                if !matches!(n, 1 | 2) {
                    return Err(PluginError::InvalidInput(format!(
                        "不支持的 experience bridgeVersion: {n}"
                    )));
                }
                n as u32
            }
        };

        let launch = match obj.get("launch").and_then(Value::as_str) {
            None | Some("page") => ExperienceLaunch::Page,
            Some("panel") => ExperienceLaunch::Panel,
            Some("sidebar") => ExperienceLaunch::Sidebar,
            Some(other) => {
                return Err(PluginError::InvalidInput(format!(
                    "contributes.experiences[{id}].launch 不支持：{other}"
                )));
            }
        };

        let sidebar = if let Some(sb) = obj.get("sidebar").and_then(Value::as_object) {
            let height = match sb.get("height") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let h = v.as_u64().ok_or_else(|| {
                        PluginError::InvalidInput(format!(
                            "contributes.experiences[{id}].sidebar.height 必须是整数"
                        ))
                    })?;
                    if !(64..=960).contains(&h) {
                        return Err(PluginError::InvalidInput(format!(
                            "contributes.experiences[{id}].sidebar.height 必须在 64..=960 像素内"
                        )));
                    }
                    Some(h as u32)
                }
            };
            Some(ExperienceSidebarOptions { height })
        } else {
            None
        };

        normalized.push(PluginExperience {
            id: id.to_string(),
            name: name.to_string(),
            entry,
            ui_schema,
            bridge_version,
            launch,
            sidebar,
        });
    }

    Ok(normalized)
}

/// Required permissions for a given `TwilightExperienceBridge` method (mirrors `EXPERIENCE_METHOD_PERMISSIONS`).
pub fn experience_method_permissions(method: &str) -> Option<&'static [TwilightPluginPermission]> {
    match method {
        "player.getState" | "player.onStateChange" => {
            const P: &[TwilightPluginPermission] = &[TwilightPluginPermission::PlayerObserve];
            Some(P)
        }
        "player.play" | "player.pause" | "player.seek" | "player.next" | "player.previous"
        | "player.setVolume" | "player.setQueue" => {
            const P: &[TwilightPluginPermission] = &[TwilightPluginPermission::PlayerControl];
            Some(P)
        }
        "library.search" | "library.getTracks" | "library.getPlaylists" => {
            const P: &[TwilightPluginPermission] = &[TwilightPluginPermission::LibraryRead];
            Some(P)
        }
        "settings.get" | "settings.getAll" | "settings.set" => {
            const P: &[TwilightPluginPermission] = &[TwilightPluginPermission::Settings];
            Some(P)
        }
        "commands.execute" => {
            const P: &[TwilightPluginPermission] = &[];
            Some(P)
        }
        "host.emit" => {
            const P: &[TwilightPluginPermission] = &[TwilightPluginPermission::UiInject];
            Some(P)
        }
        "experience.dispatchAction" | "experience.getUiSchema" => {
            const P: &[TwilightPluginPermission] = &[TwilightPluginPermission::UiInject];
            Some(P)
        }
        _ => None,
    }
}

/// Per-method experience rate-limit window (mirrors `experienceRequestLimit`).
pub fn experience_request_limit(method: &str) -> (u32, u64) {
    match method {
        "player.setVolume" | "player.seek" => (60, 1_000),
        "player.getState" => (30, 1_000),
        "library.search" => (10, 5_000),
        _ => (20, 5_000),
    }
}

/// Verifies an experience method is known and all required permissions are granted.
pub fn assert_experience_method(method: &str, granted: &[TwilightPluginPermission]) -> Result<()> {
    let required = experience_method_permissions(method).ok_or_else(|| {
        PluginError::InvalidInput(format!("unsupported experience method: {method}"))
    })?;
    for perm in required {
        if !granted.contains(perm) {
            return Err(PluginError::PermissionDenied(perm.as_str().into()));
        }
    }
    Ok(())
}

/// Sliding-window rate limiter keyed by `(plugin_id, method)` for experience bridge calls.
#[derive(Debug, Default)]
pub struct ExperienceRateLimiter {
    windows: BTreeMap<(String, String), Vec<u64>>,
}

impl ExperienceRateLimiter {
    pub fn check_and_record(&mut self, plugin_id: &str, method: &str, now_ms: u64) -> Result<()> {
        let (max_calls, window_ms) = experience_request_limit(method);
        let key = (plugin_id.to_string(), method.to_string());
        let stamps = self.windows.entry(key).or_default();
        let cutoff = now_ms.saturating_sub(window_ms);
        stamps.retain(|&ts| ts > cutoff);
        if stamps.len() >= max_calls as usize {
            return Err(PluginError::InvalidInput(format!(
                "experience method {method} rate limit exceeded ({max_calls} per {window_ms}ms)"
            )));
        }
        stamps.push(now_ms);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginSettingFieldType {
    Boolean,
    Number,
    String,
    Select,
    Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingSelectOption {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingField {
    pub key: String,
    pub field_type: PluginSettingFieldType,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<PluginSettingSelectOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
}

/// Extracts and normalizes `contributes.settings` schema definitions into typed `PluginSettingField`s.
pub fn extract_settings_schema(contributes: Option<&Value>) -> Result<Vec<PluginSettingField>> {
    let Some(raw_settings) = contributes
        .and_then(Value::as_object)
        .and_then(|c| c.get("settings"))
    else {
        return Ok(Vec::new());
    };
    let Some(obj) = raw_settings.as_object() else {
        return Err(PluginError::InvalidInput(
            "plugin.json contributes.settings 必须是对象".into(),
        ));
    };

    let props = if let Some(p) = obj.get("properties").and_then(Value::as_object) {
        p
    } else {
        obj
    };

    let mut fields = Vec::with_capacity(props.len());
    for (key, raw_def) in props {
        let Some(def) = raw_def.as_object() else {
            return Err(PluginError::InvalidInput(format!(
                "settings schema field {key} must be an object"
            )));
        };
        let raw_type = def
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("string")
            .trim()
            .to_ascii_lowercase();
        let format_hint = def
            .get("format")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let has_enum = def.get("enum").and_then(Value::as_array).is_some()
            || def.get("options").and_then(Value::as_array).is_some();

        let field_type =
            if raw_type == "secret" || format_hint == "password" || format_hint == "secret" {
                PluginSettingFieldType::Secret
            } else if raw_type == "select" || (raw_type == "string" && has_enum) {
                PluginSettingFieldType::Select
            } else {
                match raw_type.as_str() {
                    "boolean" => PluginSettingFieldType::Boolean,
                    "number" | "integer" => PluginSettingFieldType::Number,
                    "string" => PluginSettingFieldType::String,
                    other => {
                        return Err(PluginError::InvalidInput(format!(
                            "unsupported settings field type {other} for key {key}"
                        )));
                    }
                }
            };

        let title = def
            .get("title")
            .or_else(|| def.get("label"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(key.as_str())
            .to_string();

        let description = def
            .get("description")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut options = Vec::new();
        if let Some(opts) = def.get("options").and_then(Value::as_array) {
            for item in opts {
                if let Some(opt_obj) = item.as_object() {
                    let val = opt_obj
                        .get("value")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let label = opt_obj
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or(&val)
                        .to_string();
                    if !val.is_empty() {
                        options.push(PluginSettingSelectOption { label, value: val });
                    }
                } else if let Some(s) = item.as_str() {
                    options.push(PluginSettingSelectOption {
                        label: s.to_string(),
                        value: s.to_string(),
                    });
                }
            }
        } else if let Some(enums) = def.get("enum").and_then(Value::as_array) {
            let labels = def.get("enumLabels").and_then(Value::as_array);
            for (idx, item) in enums.iter().enumerate() {
                if let Some(s) = item.as_str() {
                    let label = labels
                        .and_then(|l| l.get(idx))
                        .and_then(Value::as_str)
                        .unwrap_or(s);
                    options.push(PluginSettingSelectOption {
                        label: label.to_string(),
                        value: s.to_string(),
                    });
                }
            }
        }

        fields.push(PluginSettingField {
            key: key.clone(),
            field_type,
            title,
            description,
            default_value: def.get("default").cloned(),
            options,
            min: def
                .get("minimum")
                .or_else(|| def.get("min"))
                .and_then(Value::as_f64),
            max: def
                .get("maximum")
                .or_else(|| def.get("max"))
                .and_then(Value::as_f64),
            step: def
                .get("multipleOf")
                .or_else(|| def.get("step"))
                .and_then(Value::as_f64),
            placeholder: def
                .get("placeholder")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        });
    }

    Ok(fields)
}

/// Validates and coerces user-supplied plugin settings against the plugin's declared schema,
/// populating defaults for missing keys and rejecting non-string values for secret fields.
pub fn normalize_plugin_settings_values(
    schema: &[PluginSettingField],
    input: &Map<String, Value>,
) -> Result<Map<String, Value>> {
    let mut out = input.clone();
    for field in schema {
        let raw_opt = input.get(&field.key);
        let value = match raw_opt {
            None | Some(Value::Null) => match &field.default_value {
                Some(def) => def.clone(),
                None => continue,
            },
            Some(v) => v.clone(),
        };

        let normalized = match field.field_type {
            PluginSettingFieldType::Boolean => {
                let b = value.as_bool().ok_or_else(|| {
                    PluginError::InvalidInput(format!("setting `{}` must be boolean", field.key))
                })?;
                Value::Bool(b)
            }
            PluginSettingFieldType::Number => {
                let num = value.as_f64().ok_or_else(|| {
                    PluginError::InvalidInput(format!("setting `{}` must be number", field.key))
                })?;
                if !num.is_finite() {
                    return Err(PluginError::InvalidInput(format!(
                        "setting `{}` must be finite",
                        field.key
                    )));
                }
                if let Some(min) = field.min
                    && num < min
                {
                    return Err(PluginError::InvalidInput(format!(
                        "setting `{}` must be >= {min}",
                        field.key
                    )));
                }
                if let Some(max) = field.max
                    && num > max
                {
                    return Err(PluginError::InvalidInput(format!(
                        "setting `{}` must be <= {max}",
                        field.key
                    )));
                }
                value
            }
            PluginSettingFieldType::String | PluginSettingFieldType::Secret => {
                let s = value.as_str().ok_or_else(|| {
                    PluginError::InvalidInput(format!("setting `{}` must be string", field.key))
                })?;
                Value::String(s.to_string())
            }
            PluginSettingFieldType::Select => {
                let s = value.as_str().ok_or_else(|| {
                    PluginError::InvalidInput(format!("setting `{}` must be string", field.key))
                })?;
                if !field.options.is_empty() && !field.options.iter().any(|opt| opt.value == s) {
                    return Err(PluginError::InvalidInput(format!(
                        "setting `{}` has invalid option `{s}`",
                        field.key
                    )));
                }
                Value::String(s.to_string())
            }
        };

        out.insert(field.key.clone(), normalized);
    }
    Ok(out)
}
