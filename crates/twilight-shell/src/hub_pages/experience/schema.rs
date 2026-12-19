use super::*;

pub const EXPERIENCE_MAX_TREE_DEPTH: usize = 16;
pub const EXPERIENCE_MAX_TREE_NODES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExperienceWidgetTone {
    Default,
    Muted,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExperienceAxisAlign {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExperienceAxisJustify {
    Start,
    Center,
    End,
    SpaceBetween,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceSelectOption {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceTabPane {
    pub id: String,
    pub label: String,
    pub content: Box<ExperienceUiWidget>,
}

/// Complete declarative widget tree matching `twilight_plugins::experience::ExperienceUiSchema` v1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceUiDocument {
    pub version: u32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub state: BTreeMap<String, Value>,
    pub root: ExperienceUiWidget,
}

impl ExperienceUiDocument {
    /// Parses & validates a JSON `ExperienceUiSchema` v1 document with depth/node limits.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let doc: Self = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid ExperienceUiSchema JSON: {e}"))?;
        doc.validate()?;
        Ok(doc)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "unsupported ExperienceUiSchema version {}",
                self.version
            ));
        }
        let mut count = 0usize;
        validate_experience_widget(&self.root, 1, &mut count)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExperienceUiWidget {
    Column {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        gap: Option<u16>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        align: Option<ExperienceAxisAlign>,
        #[serde(default)]
        justify: Option<ExperienceAxisJustify>,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    Row {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        gap: Option<u16>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        align: Option<ExperienceAxisAlign>,
        #[serde(default)]
        justify: Option<ExperienceAxisJustify>,
        #[serde(default)]
        wrap: bool,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    Grid {
        #[serde(default)]
        id: Option<String>,
        columns: u16,
        #[serde(default)]
        gap: Option<u16>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    Stack {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    Card {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        subtitle: Option<String>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    ScrollView {
        #[serde(default)]
        id: Option<String>,
        #[serde(default, alias = "maxHeight")]
        max_height: Option<u16>,
        child: Box<ExperienceUiWidget>,
    },
    VirtualList {
        #[serde(default)]
        id: Option<String>,
        #[serde(alias = "bindItems")]
        bind_items: String,
        #[serde(default, alias = "itemHeight")]
        item_height: Option<u16>,
        #[serde(default, alias = "maxItems")]
        max_items: Option<u32>,
        #[serde(default, alias = "emptyText")]
        empty_text: Option<String>,
        #[serde(alias = "itemTemplate")]
        item_template: Box<ExperienceUiWidget>,
    },
    Text {
        #[serde(default)]
        id: Option<String>,
        value: String,
        #[serde(default, alias = "bindKey")]
        bind_key: Option<String>,
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        bold: bool,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
        #[serde(default)]
        truncate: bool,
    },
    Icon {
        #[serde(default)]
        id: Option<String>,
        name: String,
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
    },
    Badge {
        #[serde(default)]
        id: Option<String>,
        label: String,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
    },
    CoverImage {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        src: Option<String>,
        #[serde(default, alias = "bindKey")]
        bind_key: Option<String>,
        #[serde(default)]
        width: Option<u16>,
        #[serde(default)]
        height: Option<u16>,
        #[serde(default)]
        radius: Option<u16>,
    },
    Button {
        #[serde(default)]
        id: Option<String>,
        label: String,
        #[serde(alias = "actionId")]
        action_id: String,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        payload: Option<Value>,
    },
    Toggle {
        #[serde(default)]
        id: Option<String>,
        label: String,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId")]
        action_id: Option<String>,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        disabled: bool,
    },
    Slider {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId")]
        action_id: Option<String>,
        min: f64,
        max: f64,
        #[serde(default)]
        step: Option<f64>,
        value: f64,
        #[serde(default)]
        disabled: bool,
    },
    TextInput {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "submitActionId")]
        submit_action_id: Option<String>,
        #[serde(default)]
        secret: bool,
        #[serde(default)]
        disabled: bool,
    },
    Select {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId")]
        action_id: Option<String>,
        options: Vec<ExperienceSelectOption>,
        #[serde(default)]
        disabled: bool,
    },
    Tabs {
        #[serde(default)]
        id: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId")]
        action_id: Option<String>,
        tabs: Vec<ExperienceTabPane>,
    },
    Progress {
        #[serde(default)]
        id: Option<String>,
        value: f64,
        #[serde(default)]
        max: Option<f64>,
        #[serde(default, alias = "bindKey")]
        bind_key: Option<String>,
        #[serde(default)]
        label: Option<String>,
    },
    Spacer {
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        flex: bool,
    },
    Divider {
        #[serde(default)]
        vertical: bool,
    },
    ShaderSlot {
        #[serde(default)]
        id: Option<String>,
        #[serde(alias = "effectId")]
        effect_id: String,
        #[serde(default)]
        width: Option<u16>,
        #[serde(default)]
        height: Option<u16>,
        #[serde(default)]
        uniforms: BTreeMap<String, f32>,
    },
}

fn validate_experience_widget(
    w: &ExperienceUiWidget,
    depth: usize,
    total_nodes: &mut usize,
) -> Result<(), String> {
    if depth > EXPERIENCE_MAX_TREE_DEPTH {
        return Err(format!(
            "ExperienceUiSchema depth > {EXPERIENCE_MAX_TREE_DEPTH}"
        ));
    }
    *total_nodes += 1;
    if *total_nodes > EXPERIENCE_MAX_TREE_NODES {
        return Err(format!(
            "ExperienceUiSchema nodes > {EXPERIENCE_MAX_TREE_NODES}"
        ));
    }
    match w {
        ExperienceUiWidget::Column { children, .. }
        | ExperienceUiWidget::Row { children, .. }
        | ExperienceUiWidget::Grid { children, .. }
        | ExperienceUiWidget::Stack { children, .. }
        | ExperienceUiWidget::Card { children, .. } => {
            for c in children {
                validate_experience_widget(c, depth + 1, total_nodes)?;
            }
        }
        ExperienceUiWidget::ScrollView { child, .. } => {
            validate_experience_widget(child, depth + 1, total_nodes)?;
        }
        ExperienceUiWidget::VirtualList {
            bind_items,
            item_template,
            ..
        } => {
            if bind_items.trim().is_empty() {
                return Err("VirtualList bindItems cannot be empty".to_string());
            }
            validate_experience_widget(item_template, depth + 1, total_nodes)?;
        }
        ExperienceUiWidget::Tabs { tabs, .. } => {
            for pane in tabs {
                validate_experience_widget(&pane.content, depth + 1, total_nodes)?;
            }
        }
        ExperienceUiWidget::Button { action_id, .. } if action_id.trim().is_empty() => {
            return Err("Button actionId cannot be empty".to_string());
        }
        _ => {}
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExperienceUiEvent {
    Action {
        action_id: String,
        payload: Option<Value>,
    },
    StateChange {
        bind_key: String,
        value: Value,
        action_id: Option<String>,
    },
}

pub type ExperienceUiActions = ActionBus<ExperienceUiEvent>;
